//! What the person does to an account's conversations with Codex, against an in-process daemon
//! with the simulated runtime: they are renamed and deleted in Codex as well, also one that was
//! renamed while Linux was off; one that others were forked from leaves the list and goes with
//! them, or comes back; and what a terminal does to them meanwhile stands, or is waited for.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::{Path, PathBuf};

use cm_daemon::testing;
use cm_proto::{ContinueInDesktop, ConversationLabel, ErrorCode, Event, method};
use common::codex::{Talks, Work, at_home_in, stop, window};
use common::codex_chats::{delete, gone, labels, off_the_list, pin, rename};
use common::{eventually, next_event};
use serde_json::{Value, json};

const FIRST: &str = "01a2a27a-e147-7863-b5d1-9c1962e8cee8";
const FORK: &str = "01a2a27a-e2d7-7c91-8af3-68f05c719ae6";
const NAME: &str = "thread/name/set";

fn label(session: &str, title: &str) -> ConversationLabel {
    ConversationLabel {
        session: session.to_owned(),
        title: Some(title.to_owned()),
        pinned: false,
    }
}

/// What the list itself calls `session`, whatever the person's title here.
async fn listed_as(given: &Talks, session: &str) -> Option<String> {
    let index = given.index().await;
    let mut listed = index.conversations.into_iter();
    listed.find(|listed| listed.session == session)?.title
}

/// The titles its Codex was told since a test last wanted to know.
fn told(work: &Work) -> Vec<Value> {
    let asked = work.guest().take_asked().into_iter();
    asked
        .filter(|(method, _)| method == NAME)
        .map(|(_, params)| params)
        .collect()
}

fn named(session: &str, name: &str) -> Value {
    json!({ "threadId": session, "name": name })
}

/// Waits until its Codex calls `session` this.
async fn until_named(work: &Work, session: &str, name: &str) {
    let guest = work.guest();
    let is_named = || {
        guest
            .thread(session)
            .is_some_and(|thread| thread["name"] == name)
    };
    eventually(|| async { is_named() }).await;
}

fn copy_of(work: &Work, session: &str) -> PathBuf {
    let folder = work.daemon.paths.instance_dir(work.id);
    folder
        .join("codex-conversations")
        .join(format!("{session}.jsonl"))
}

/// An account whose Codex has a conversation and, last spoken in a minute later, a fork of it;
/// both are kept here, too.
async fn forked() -> Talks {
    let given = Talks::new().await;
    given.has(FIRST, 0);
    given.has(FORK, 60);
    let guest = given.work.guest();
    guest.put_thread(json!({ "id": FORK, "forkedFromId": FIRST }));
    for session in [FIRST, FORK] {
        guest.put_turns(
            session,
            &[("Fix the login page", "The form had no action.")],
        );
    }
    given.start().await;
    given.until_listed(&[FORK, FIRST]).await;
    let copies = [FIRST, FORK].map(|session| copy_of(&given.work, session));
    eventually(|| async { copies.iter().all(|copy| copy.is_file()) }).await;
    given
}

#[tokio::test]
async fn a_title_is_codexs_too_and_the_first_words_stand_for_none() {
    let given = Talks::new().await;
    let work = &given.work;
    given.has(FIRST, 0);
    given.start().await;
    given.until_listed(&[FIRST]).await;
    told(work);

    let renamed = rename(work, FIRST, "  The login   page ").await;
    assert_eq!(renamed, [label(FIRST, "The login page")]);
    until_named(work, FIRST, "The login page").await;
    eventually(|| async { listed_as(&given, FIRST).await.as_deref() == Some("The login page") })
        .await;
    assert_eq!(told(work), [named(FIRST, "The login page")], "once");

    // Codex gives up no name it has.
    assert_eq!(
        rename(work, FIRST, "").await,
        [label(FIRST, "Fix the login page")]
    );
    until_named(work, FIRST, "Fix the login page").await;
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn one_that_a_picture_alone_began_goes_by_its_folder() {
    let given = Talks::new().await;
    let work = &given.work;
    given.has(FIRST, 0);
    // As the official program lists it.
    work.guest()
        .put_thread(json!({ "id": FIRST, "preview": "[Image]" }));
    given.start().await;
    given.until_listed(&[FIRST]).await;
    let index = given.index().await;
    let listed = &index.conversations[0];
    let words = (listed.title.as_deref(), listed.prompt.as_deref());
    assert_eq!((words, listed.is_paste_only), ((None, None), false));

    rename(work, FIRST, "The login page").await;
    until_named(work, FIRST, "The login page").await;
    let folder = Path::new(&given.project).file_name().unwrap();
    let folder = folder.to_str().unwrap();
    assert_eq!(rename(work, FIRST, "").await, [label(FIRST, folder)]);
    until_named(work, FIRST, folder).await;
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn one_that_never_had_a_name_gets_none_for_an_empty_title() {
    let given = Talks::new().await;
    let work = &given.work;
    given.has(FIRST, 0);
    given.start().await;
    given.until_listed(&[FIRST]).await;
    assert_eq!(rename(work, FIRST, "").await, []);
    assert_eq!(listed_as(&given, FIRST).await, None);
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn one_named_while_linux_is_off_is_named_in_codex_once_it_runs() {
    let given = Talks::new().await;
    given.has(FIRST, 0);
    given.start().await;
    given.until_listed(&[FIRST]).await;
    stop(&given.work.window, given.work.id).await;
    told(&given.work);
    let renamed = rename(&given.work, FIRST, "Release").await;
    assert_eq!(renamed, [label(FIRST, "Release")]);
    assert_eq!(told(&given.work), [] as [Value; 0]);

    // The daemon may start anew before Linux does.
    let Talks {
        work,
        folder,
        project,
    } = given;
    let id = work.id;
    let daemon = at_home_in(work.daemon.stop().await).await;
    let window = window(&daemon).await;
    let given = Talks {
        work: Work { daemon, window, id },
        folder,
        project,
    };
    // What the simulated Codex has is not kept with the daemon's own.
    given.has(FIRST, 0);
    given.start().await;
    until_named(&given.work, FIRST, "Release").await;
    assert_eq!(labels(&given.work).await, [label(FIRST, "Release")]);
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn a_name_from_a_terminal_takes_the_place_of_the_one_from_here() {
    let given = Talks::new().await;
    let (work, guest) = (&given.work, given.work.guest());
    given.has(FIRST, 0);
    given.start().await;
    given.until_listed(&[FIRST]).await;
    // Somebody looks at the account's Codex, so its line stays open.
    work.ask::<method::CodexRefresh>().await.unwrap();
    rename(work, FIRST, "Release").await;
    until_named(work, FIRST, "Release").await;
    eventually(|| async { listed_as(&given, FIRST).await.as_deref() == Some("Release") }).await;

    let hears = window(&work.daemon).await;
    let mut events = hears.subscribe(None).await.unwrap();
    guest.put_thread(json!({ "id": FIRST, "name": "Version 2" }));
    guest.tell(
        "thread/name/updated",
        json!({ "threadId": FIRST, "threadName": "Version 2" }),
    );
    let is_told = |event: &Event| matches!(event, Event::ConversationLabelsChanged(_));
    let Event::ConversationLabelsChanged(changed) = next_event(&mut events, is_told).await else {
        unreachable!();
    };
    assert_eq!(changed.labels, []);
    assert_eq!(listed_as(&given, FIRST).await.as_deref(), Some("Version 2"));
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn a_deleted_one_is_gone_there_and_here() {
    let given = forked().await;
    let work = &given.work;
    rename(work, FORK, "Another way").await;
    pin(work, FORK).await;
    assert_eq!(delete(work, FORK, false).await, Ok(gone()));
    assert_eq!(work.guest().thread(FORK), None);
    assert_eq!(given.listed().await, [FIRST]);
    assert_eq!(labels(work).await, []);
    assert!(!copy_of(work, FORK).exists());
    assert!(copy_of(work, FIRST).exists());

    let again = delete(work, FORK, false).await.unwrap_err();
    assert_eq!(again.code, ErrorCode::NotFound);
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn one_its_forks_need_leaves_the_list_and_goes_with_them() {
    let given = forked().await;
    let (work, guest) = (&given.work, given.work.guest());
    rename(work, FIRST, "Release").await;
    until_named(work, FIRST, "Release").await;
    assert_eq!(delete(work, FIRST, false).await, Ok(off_the_list()));
    assert_eq!(given.listed().await, [FORK]);
    assert_eq!(guest.thread(FIRST).unwrap()["isArchived"], true);
    assert!(copy_of(work, FIRST).exists(), "it can come back yet");
    assert_eq!(labels(work).await, [label(FIRST, "Release")]);
    // Deleting it again changes nothing.
    assert_eq!(delete(work, FIRST, false).await, Ok(off_the_list()));

    assert_eq!(delete(work, FORK, false).await, Ok(gone()));
    assert!(given.listed().await.is_empty());
    assert_eq!(guest.thread(FIRST), None);
    assert!(!copy_of(work, FIRST).exists());
    assert_eq!(labels(work).await, []);
    given.work.daemon.stop().await;
}

/// `codex delete` in a terminal tells nobody.
#[tokio::test]
async fn it_goes_too_once_a_terminal_deleted_the_last_that_needed_it() {
    let given = forked().await;
    let (work, guest) = (&given.work, given.work.guest());
    assert_eq!(delete(work, FIRST, false).await, Ok(off_the_list()));
    guest.lose_thread(FORK);
    stop(&work.window, work.id).await;
    given.start().await;
    eventually(|| async { guest.thread(FIRST).is_none() }).await;
    eventually(|| async { !copy_of(work, FIRST).exists() }).await;
    given.until_listed(&[]).await;
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn one_that_came_back_is_not_deleted_later() {
    let given = forked().await;
    let (work, guest) = (&given.work, given.work.guest());
    let bring_back = || async {
        let data = work.daemon.paths.data_dir();
        testing::bring_codex_thread_back(data, work.id, FIRST).await
    };
    assert_eq!(delete(work, FIRST, false).await, Ok(off_the_list()));
    assert_eq!(bring_back().await, Some(true));
    assert_eq!(given.listed().await, [FORK, FIRST]);
    assert_eq!(bring_back().await, Some(true), "it is there already");

    // As after `codex unarchive` in a terminal, which nobody is told of.
    assert_eq!(delete(work, FIRST, false).await, Ok(off_the_list()));
    guest.put_thread(json!({ "id": FIRST, "isArchived": false }));
    assert_eq!(delete(work, FORK, false).await, Ok(gone()));
    assert_eq!(guest.thread(FIRST).unwrap()["isArchived"], false);
    assert_eq!(given.listed().await, [FIRST]);
    assert!(copy_of(work, FIRST).exists());
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn one_at_work_is_only_deleted_where_the_person_agrees() {
    let given = forked().await;
    let (work, guest) = (&given.work, given.work.guest());
    let active = json!({ "type": "active", "activeFlags": [] });
    guest.put_thread(json!({ "id": FORK, "status": active }));
    let refused = delete(work, FORK, false).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ConversationInUse);
    assert_eq!(refused.param("place"), Some("linux"));
    assert!(guest.thread(FORK).is_some());
    assert_eq!(delete(work, FORK, true).await, Ok(gone()));
    assert_eq!(guest.thread(FORK), None);
    given.work.daemon.stop().await;
}

/// `codex exec` in a terminal goes on with it, of which Codex's own service knows nothing.
#[tokio::test]
async fn one_at_work_in_a_terminal_is_not_deleted_whatever_the_person_agrees_to() {
    let given = forked().await;
    let (work, guest) = (&given.work, given.work.guest());
    guest.put_thread(json!({ "id": FORK, "isBusyElsewhere": true }));
    for stop in [false, true] {
        let refused = delete(work, FORK, stop).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::ConversationInUse);
        assert_eq!(refused.param("place"), Some("terminal"));
    }
    assert_eq!(given.listed().await, [FORK, FIRST]);
    assert!(copy_of(work, FORK).exists());

    guest.put_thread(json!({ "id": FORK, "isBusyElsewhere": false }));
    assert_eq!(delete(work, FORK, false).await, Ok(gone()));
    given.work.daemon.stop().await;
}

/// Claude Desktop has only what Claude Code said: one handed to it would end here, for nothing.
#[tokio::test]
async fn none_is_handed_to_claude_desktop() {
    let given = Talks::ready().await;
    let (_tab, session) = given.begin("Look at the tests").await;
    let work = &given.work;
    let handed = ContinueInDesktop {
        instance: work.id.to_string(),
        session: session.clone(),
        stop: true,
    };
    let handed = work
        .window
        .call::<method::ConversationsContinueInDesktop>(handed);
    let refused = handed.await.unwrap_err();
    assert_eq!(refused.param("reason"), Some("unsupported"));

    // It goes on where it was.
    given.say(&session, "again", "And now?").await;
    given.answer("And now?").await;
    given
        .until_said(&session, &["Look at the tests", "And now?"])
        .await;
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn while_linux_is_off_none_is_deleted() {
    let given = forked().await;
    let work = &given.work;
    stop(&work.window, work.id).await;
    let refused = delete(work, FORK, true).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::InstanceNotRunning);
    assert!(copy_of(work, FORK).exists());
    assert_eq!(given.listed().await, [FORK, FIRST]);
    given.work.daemon.stop().await;
}
