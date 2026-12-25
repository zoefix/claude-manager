//! A conversation with Codex from its first message to its last, as the app has it: closed and
//! found again, gone on with, copied from a message, gone back in, renamed and deleted. Against an
//! in-process daemon with the simulated runtime.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::PathBuf;

use cm_daemon::testing::CodexTroubles;
use cm_model::Provider;
use cm_proto::chat::CannotResume;
use cm_proto::{ConversationLabel, ErrorCode, InstanceState};
use common::codex::{Talks, status, stop};
use common::codex_chats::{
    answer_to, answered, delete, gone, labels, off_the_list, pin, rename, texts,
};
use common::eventually;
use serde_json::json;

const FIRST: &str = "Fix the login page";
const SECOND: &str = "And its tests?";
const THIRD: &str = "Thanks";

/// What is kept here of `session`.
fn copy_of(given: &Talks, session: &str) -> PathBuf {
    let folder = given.work.daemon.paths.instance_dir(given.work.id);
    let copies = folder.join("codex-conversations");
    copies.join(format!("{session}.jsonl"))
}

/// Waits until what was said last in `session` is kept here, too.
async fn until_kept(given: &Talks, session: &str, words: &str) {
    let (copy, last) = (copy_of(given, session), answer_to(words));
    let is_kept = || std::fs::read_to_string(&copy).is_ok_and(|kept| kept.contains(&last));
    eventually(|| async { is_kept() }).await;
}

/// Waits until its list has these, in whatever order.
async fn until_listed(given: &Talks, expected: &[&str]) {
    let mut expected = expected.to_vec();
    expected.sort_unstable();
    eventually(|| async {
        let mut listed = given.listed().await;
        listed.sort_unstable();
        listed == expected
    })
    .await;
}

#[tokio::test]
async fn a_closed_one_is_in_the_list_and_goes_on_where_it_was() {
    let given = Talks::ready().await;
    let work = &given.work;
    let (tab, session) = given.begin(FIRST).await;
    given.until_said(&session, &[FIRST]).await;
    given.close(tab).await;

    let index = given.index().await;
    let listed = &index.conversations[0];
    assert_eq!(listed.session, session);
    assert_eq!((listed.provider, listed.is_open), (Provider::Codex, false));
    assert_eq!(listed.prompt.as_deref(), Some(FIRST));
    assert_eq!(
        (&listed.project, &listed.cwd),
        (&given.project, &given.project)
    );
    let closed = given.open(&session).await.unwrap();
    assert_eq!(texts(&closed.items), answered(&[FIRST]));

    // Opened again, from the list or as the tab closed last: the app asks for the same.
    let tab = given.go_on(&session, SECOND).await;
    given.until_said(&session, &[FIRST, SECOND]).await;
    given.close(tab).await;
    until_listed(&given, &[&session]).await;
    until_kept(&given, &session, SECOND).await;

    stop(&work.window, work.id).await;
    let off = given.open(&session).await.unwrap();
    assert_eq!(texts(&off.items), answered(&[FIRST, SECOND]));
    assert!(off.kept.is_some(), "it says until when");
    assert_eq!(given.listed().await, [session.as_str()]);
    let now = status(&work.window, work.id).await;
    assert_eq!(now.state, InstanceState::Stopped, "reading starts nothing");

    // To go on with it does.
    let tab = given.go_on(&session, THIRD).await;
    given.until_said(&session, &[FIRST, SECOND, THIRD]).await;
    let now = status(&work.window, work.id).await;
    assert_eq!(now.state, InstanceState::Running);
    given.close(tab).await;
    given.work.daemon.stop().await;
}

/// The tab closed last is opened again at once: the list has a new one only a moment later.
#[tokio::test]
async fn one_that_no_list_has_yet_goes_on_too() {
    let given = Talks::ready().await;
    given.work.guest().trouble(CodexTroubles {
        cannot_list: true,
        ..CodexTroubles::default()
    });
    let begun = json!({ "text": FIRST });
    let tab = given.try_start(begun).await.unwrap();
    given.answer(FIRST).await;
    let session = given.named(&tab).await;
    given.until_said(&session, &[FIRST]).await;
    given.close(tab).await;
    assert!(given.listed().await.is_empty());

    let tab = given.go_on(&session, SECOND).await;
    given.until_said(&session, &[FIRST, SECOND]).await;
    given.close(tab).await;
    given.work.daemon.stop().await;
}

/// Codex gives a new one its id only once Linux runs. Whoever went by the other a moment ago
/// means the same.
#[tokio::test]
async fn what_the_person_does_to_one_before_codex_named_it_is_done_to_it() {
    let given = Talks::ready().await;
    let work = &given.work;
    stop(&work.window, work.id).await;
    let tab = given.try_start(json!({ "text": FIRST })).await.unwrap();
    let before = tab.started.chat.session.clone();
    rename(work, &before, "Login").await;
    given.answer(FIRST).await;
    let session = given.named(&tab).await;
    pin(work, &before).await;
    let label = ConversationLabel {
        session: session.clone(),
        title: Some("Login".to_owned()),
        pinned: true,
    };
    eventually(|| async { labels(work).await == [label.clone()] }).await;
    let name = || work.guest().thread(&session).unwrap()["name"].clone();
    eventually(|| async { name() == "Login" }).await;

    until_listed(&given, &[&session]).await;
    assert_eq!(delete(work, &before, true).await, Ok(gone()));
    assert!(work.guest().thread(&session).is_none());
    assert!(labels(work).await.is_empty());
    given.work.daemon.stop().await;
}

/// Somebody presses the button twice, or the list is a moment behind.
#[tokio::test]
async fn one_that_is_open_here_is_not_opened_twice() {
    let given = Talks::ready().await;
    let (tab, session) = given.begin(FIRST).await;
    given.until_said(&session, &[FIRST]).await;
    let resume = json!({ "resume": { "session": session } });
    let refused = given.try_start(resume).await.err().unwrap();
    assert_eq!(refused.code, ErrorCode::ConversationInUse);
    assert_eq!(refused.param("place"), Some("daemon"));
    given.until_said(&session, &[FIRST]).await;
    given.close(tab).await;
    given.work.daemon.stop().await;
}

/// `codex exec` in a terminal goes on with it, of which Codex's own service knows nothing.
#[tokio::test]
async fn one_at_work_in_a_terminal_is_opened_once_that_is_over() {
    let given = Talks::ready().await;
    let guest = given.work.guest();
    let (tab, session) = given.begin(FIRST).await;
    given.until_said(&session, &[FIRST]).await;
    given.close(tab).await;

    guest.put_thread(json!({ "id": session, "isBusyElsewhere": true }));
    let tab = given.take_up(&session, SECOND).await;
    let refused = given.refusal(&tab).await;
    assert_eq!(refused.code, ErrorCode::ConversationInUse);
    assert_eq!(refused.param("place"), Some("terminal"));
    given.close(tab).await;

    guest.put_thread(json!({ "id": session, "isBusyElsewhere": false }));
    let tab = given.go_on(&session, SECOND).await;
    given.until_said(&session, &[FIRST, SECOND]).await;
    given.close(tab).await;
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn copies_from_a_message_go_on_by_themselves_until_the_last_is_deleted() {
    let given = Talks::ready().await;
    let work = &given.work;
    let (tab, original) = given.begin(FIRST).await;
    given.until_said(&original, &[FIRST]).await;
    for (key, words) in [("second", SECOND), ("third", THIRD)] {
        given.say(&original, key, words).await;
        given.answer(words).await;
    }
    given.until_said(&original, &[FIRST, SECOND, THIRD]).await;

    // A new one from the middle, beside it: taken up at once, before any list has it.
    let (fork, words) = given.copy_before(&original, THIRD).await;
    let fork = fork.expect("something was said before");
    assert_eq!(words, THIRD);
    let fork_tab = given.go_on(&fork, "Another way").await;
    given
        .until_said(&fork, &[FIRST, SECOND, "Another way"])
        .await;
    given.until_said(&original, &[FIRST, SECOND, THIRD]).await;

    // Back to the first message: another one takes its place.
    let (back, words) = given.copy_before(&original, SECOND).await;
    let back = back.expect("something was said before");
    assert_eq!(words, SECOND);
    given.close(tab).await;
    let back_tab = given.go_on(&back, "Only its colours").await;
    given.until_said(&back, &[FIRST, "Only its colours"]).await;
    until_listed(&given, &[&original, &fork, &back]).await;
    // Nothing is left before the very first.
    let (nothing, words) = given.copy_before(&back, FIRST).await;
    assert_eq!((nothing, words.as_str()), (None, FIRST));
    until_listed(&given, &[&original, &fork, &back]).await;

    rename(work, &fork, "The other way").await;
    let guest = work.guest();
    let name_of = |session: &str| guest.thread(session).unwrap()["name"].clone();
    eventually(|| async { name_of(&fork) == "The other way" }).await;
    assert!(name_of(&original).is_null());

    // The copies need it: it leaves the list for now.
    until_kept(&given, &original, THIRD).await;
    assert_eq!(delete(work, &original, false).await, Ok(off_the_list()));
    let is_as_left = async |given: &Talks| {
        until_listed(given, &[&fork, &back]).await;
        let said = [FIRST, SECOND, "Another way"];
        given.until_said(&fork, &said).await;
        given.until_said(&back, &[FIRST, "Only its colours"]).await;
        let original = given.open(&original).await.unwrap();
        let blocked = original.status.cannot_resume;
        assert_eq!(blocked, Some(CannotResume::Archived));
        assert_eq!(texts(&original.items), answered(&[FIRST, SECOND, THIRD]));
        let named = ConversationLabel {
            session: fork.clone(),
            title: Some("The other way".to_owned()),
            pinned: false,
        };
        assert_eq!(labels(&given.work).await, [named]);
    };
    is_as_left(&given).await;

    // The same once the daemon has started again: from what is kept here, as Linux is off then and
    // nobody starts it, and from Codex once somebody did.
    given.close(fork_tab).await;
    given.close(back_tab).await;
    until_kept(&given, &fork, "Another way").await;
    until_kept(&given, &back, "Only its colours").await;
    let given = given.restart().await;
    let work = &given.work;
    is_as_left(&given).await;
    let now = status(&work.window, work.id).await;
    assert_eq!(now.state, InstanceState::Stopped, "reading starts nothing");
    given.start().await;
    is_as_left(&given).await;
    let tab = given.go_on(&fork, "Go on").await;
    let said = [FIRST, SECOND, "Another way", "Go on"];
    given.until_said(&fork, &said).await;
    given.close(tab).await;

    // The last of them takes it along.
    assert_eq!(delete(work, &fork, false).await, Ok(gone()));
    assert!(work.guest().thread(&original).is_some());
    assert_eq!(delete(work, &back, false).await, Ok(gone()));
    eventually(|| async { work.guest().thread(&original).is_none() }).await;
    until_listed(&given, &[]).await;
    let is_kept = |session: &String| copy_of(&given, session).exists();
    eventually(|| async { ![&original, &fork, &back].into_iter().any(is_kept) }).await;
    given.work.daemon.stop().await;
}

/// Also where Codex is at work on the very message, which goes on where it is.
#[tokio::test]
async fn copies_are_made_while_codex_is_at_work() {
    let given = Talks::ready().await;
    let (tab, original) = given.begin(FIRST).await;
    given.until_said(&original, &[FIRST]).await;
    given.say(&original, "second", SECOND).await;
    let turn = given.work.guest().turn(SECOND).await;
    let (before, words) = given.copy_before(&original, SECOND).await;
    let before = before.expect("something was said before");
    assert_eq!(words, SECOND);
    let whole = given.copy_all(&original).await;
    assert!(turn.is_running(), "nobody stopped it");
    turn.says(&answer_to(SECOND));
    turn.ends();
    given.until_said(&original, &[FIRST, SECOND]).await;

    let tabs = [
        tab,
        given.go_on(&before, "Another way").await,
        given.go_on(&whole, THIRD).await,
    ];
    given.until_said(&before, &[FIRST, "Another way"]).await;
    // What was not answered yet as the copy was made is not answered there.
    let mut expected = answered(&[FIRST, SECOND, THIRD]);
    expected.remove(3);
    eventually(|| async {
        let opened = given.open(&whole).await;
        opened.is_ok_and(|opened| texts(&opened.items) == expected)
    })
    .await;
    for tab in tabs {
        given.close(tab).await;
    }
    given.work.daemon.stop().await;
}
