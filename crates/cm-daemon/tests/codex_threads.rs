//! An account's conversations with Codex in its lists, against an in-process daemon with the
//! simulated runtime: beside Claude's, as Codex changes them, while Linux is off and after the
//! daemon started again, each account's its own; and what looking at a list has Codex do.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use cm_daemon::testing;
use cm_model::{InstanceId, Provider};
use cm_proto::chat::ChatListQuery;
use cm_proto::{
    ConversationIndex, ConversationIndexSource, Event, IndexedConversation, InstancePatch,
    InstanceState, UpdateInstance, method,
};
use common::codex::{
    Talks, Work, at_home_in, create, minutes_until, pass, start, status, stop, target, times_asked,
    window,
};
use common::{eventually, next_event, share};
use serde_json::json;

const FIRST: &str = "01a2a27a-e147-7863-b5d1-9c1962e8cee8";
const SECOND: &str = "01a2a27a-e2d7-7c91-8af3-68f05c719ae6";
const THIRD: &str = "01a2a27a-e66e-7281-9b57-fb69d0b40274";
const FOURTH: &str = "01a2a349-c3c7-78f2-82f0-ce4f381b2391";
const LIST: &str = "thread/list";

fn is_told(event: &Event, id: InstanceId) -> bool {
    matches!(event, Event::ConversationIndexChanged(changed) if changed.instance == id)
}

fn conversation<'a>(index: &'a ConversationIndex, session: &str) -> &'a IndexedConversation {
    let mut listed = index.conversations.iter();
    listed.find(|listed| listed.session == session).unwrap()
}

#[tokio::test]
async fn they_are_in_the_list_while_linux_is_off_too() {
    let given = Talks::new().await;
    let (work, project) = (&given.work, given.project.as_str());
    let guest = work.guest();
    guest.put_thread(json!({
        "id": FIRST, "cwd": format!("{project}/.claude/worktrees/login"),
        "preview": "Fix the login page\nand its tests", "createdAt": 1_798_000_000,
        "recencyAt": 1_798_000_900,
    }));
    guest.put_thread(json!({
        "id": SECOND, "cwd": "/home/user/notes", "preview": "Plan the week", "name": "Notes",
        "createdAt": 1_798_000_100, "recencyAt": 1_798_000_500, "source": "exec",
    }));
    guest.put_thread(json!({ "id": THIRD, "cwd": project, "isArchived": true }));
    guest.put_thread(json!({
        "id": FOURTH, "cwd": project, "parentThreadId": FIRST, "source": { "subAgent": "review" },
    }));
    assert!(given.listed().await.is_empty(), "nobody has asked it yet");
    let now = status(&work.window, work.id).await;
    assert_eq!(now.state, InstanceState::Stopped, "looking starts nothing");

    let hears = window(&work.daemon).await;
    let mut events = hears.subscribe(None).await.unwrap();
    given.start().await;
    next_event(&mut events, |event| is_told(event, work.id)).await;
    drop((events, hears));
    given.until_listed(&[FIRST, SECOND]).await;
    let running = given.index().await;
    let first = conversation(&running, FIRST);
    assert_eq!(first.provider, Provider::Codex);
    assert_eq!(first.project, project);
    assert_eq!(first.worktree.as_deref(), Some("login"));
    assert_eq!(first.title, None);
    assert_eq!(first.prompt.as_deref(), Some("Fix the login page"));
    assert_eq!(first.created_at.unwrap().as_second(), 1_798_000_000);
    assert_eq!(first.updated_at.as_second(), 1_798_000_900);
    assert!(!first.is_headless && !first.is_open);
    let second = conversation(&running, SECOND);
    assert_eq!(second.title.as_deref(), Some("Notes"));
    assert!(second.is_title_custom && second.is_headless);
    let elsewhere = running.projects.iter().find(|one| one.path != project);
    assert!(elsewhere.unwrap().is_linux_only);

    stop(&work.window, work.id).await;
    assert_eq!(given.index().await.conversations, running.conversations);

    let Talks { work, folder, .. } = given;
    let (id, Work { daemon: before, .. }) = (work.id, work);
    let after = at_home_in(before.stop().await).await;
    let client = window(&after).await;
    let again = client.call::<method::ConversationsIndex>(target(id)).await;
    assert_eq!(again.unwrap().conversations, running.conversations);
    assert_eq!(status(&client, id).await.state, InstanceState::Stopped);
    after.stop().await;
    drop(folder);
}

/// Where Claude's stay in Linux too, the list is its last one, and says so.
#[tokio::test]
async fn without_conversation_sync_the_list_is_the_last_one_while_linux_is_off() {
    let given = Talks::new().await;
    let work = &given.work;
    let unsynced = InstancePatch {
        sync_host_sessions: Some(false),
        ..InstancePatch::default()
    };
    let update = UpdateInstance {
        id: work.id,
        patch: unsynced,
    };
    let updated = work.window.call::<method::InstanceUpdate>(update).await;
    updated.unwrap();
    given.has(FIRST, 0);
    let before = given.index().await;
    assert_eq!(before.source, ConversationIndexSource::Unknown);

    given.start().await;
    given.until_listed(&[FIRST]).await;
    let is_live = || async { given.index().await.source == ConversationIndexSource::Live };
    eventually(is_live).await;
    let running = given.index().await;
    stop(&work.window, work.id).await;
    let stopped = given.index().await;
    assert_eq!(stopped.source, ConversationIndexSource::Saved);
    assert_eq!(stopped.conversations, running.conversations);
}

#[tokio::test]
async fn what_codex_tells_of_one_shows_at_once() {
    let given = Talks::new().await;
    let (work, guest) = (&given.work, given.work.guest());
    given.has(FIRST, 0);
    given.start().await;
    given.until_listed(&[FIRST]).await;
    // Somebody looks at the account's Codex, so its line stays open.
    work.ask::<method::CodexRefresh>().await.unwrap();
    let hears = window(&work.daemon).await;
    let mut events = hears.subscribe(None).await.unwrap();

    guest.put_thread(json!({ "id": FIRST, "name": "Login" }));
    guest.tell(
        "thread/name/updated",
        json!({ "threadId": FIRST, "threadName": "Login" }),
    );
    next_event(&mut events, |event| is_told(event, work.id)).await;
    let named = given.index().await;
    let title = conversation(&named, FIRST).title.clone();
    assert_eq!(title.as_deref(), Some("Login"));

    given.has(SECOND, 60);
    let active = json!({ "threadId": SECOND, "status": { "type": "active", "activeFlags": [] } });
    guest.tell("thread/status/changed", active);
    next_event(&mut events, |event| is_told(event, work.id)).await;
    assert_eq!(given.listed().await, [SECOND, FIRST]);

    guest.put_thread(json!({ "id": SECOND, "isArchived": true }));
    guest.tell("thread/archived", json!({ "threadId": SECOND }));
    next_event(&mut events, |event| is_told(event, work.id)).await;
    assert_eq!(given.listed().await, [FIRST]);

    guest.lose_thread(FIRST);
    guest.tell("thread/deleted", json!({ "threadId": FIRST }));
    next_event(&mut events, |event| is_told(event, work.id)).await;
    assert!(given.listed().await.is_empty());
    given.work.daemon.stop().await;
}

/// `codex exec` in a terminal tells nobody.
#[tokio::test]
async fn whoever_looks_later_sees_what_nobody_told_of() {
    let given = Talks::new().await;
    let guest = given.work.guest();
    given.has(FIRST, 0);
    given.start().await;
    given.until_listed(&[FIRST]).await;
    given.has(SECOND, 60);
    times_asked(&guest, LIST);
    for _ in 0..5 {
        given.index().await;
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(times_asked(&guest, LIST), 0, "it was read a moment ago");
    pass(11).await;
    assert!(!guest.is_up(), "nobody looked meanwhile");
    given.index().await;
    given.until_listed(&[SECOND, FIRST]).await;
    let minutes = minutes_until(|| !guest.is_up()).await;
    assert!(minutes <= 5, "{minutes}");
    given.work.daemon.stop().await;
}

/// No window of the app is open.
#[tokio::test]
async fn a_phone_that_looks_sees_it_too_while_codex_runs() {
    let given = Talks::new().await;
    let (work, guest) = (&given.work, given.work.guest());
    let look = || async {
        let data = work.daemon.paths.data_dir();
        testing::read_list_on_a_phone(data, work.id).await.unwrap();
    };
    given.has(FIRST, 0);
    given.start().await;
    given.until_listed(&[FIRST]).await;
    // Somebody uses the account's Codex.
    work.ask::<method::CodexRefresh>().await.unwrap();
    pass(1).await;
    given.has(SECOND, 60);
    times_asked(&guest, LIST);
    look().await;
    eventually(|| async { times_asked(&guest, LIST) > 0 }).await;
    given.until_listed(&[SECOND, FIRST]).await;

    pass(11).await;
    given.has(THIRD, 120);
    assert!(!guest.is_up(), "nobody uses it any more");
    times_asked(&guest, LIST);
    look().await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!guest.is_up(), "a phone does not start it");
    assert_eq!(times_asked(&guest, LIST), 0);
    // A window does, however lately a phone looked.
    given.until_listed(&[THIRD, SECOND, FIRST]).await;
    given.work.daemon.stop().await;
}

/// A `codex` in a terminal joins the service, and what it says there nobody hears.
#[tokio::test]
async fn while_a_terminal_talks_to_codex_its_conversations_come_in_too() {
    let given = Talks::new().await;
    let (work, guest) = (&given.work, given.work.guest());
    given.has(FIRST, 0);
    given.start().await;
    given.until_listed(&[FIRST]).await;
    let _terminal = guest.join().await;
    given.has(SECOND, 60);
    let hears = window(&work.daemon).await;
    let mut events = hears.subscribe(None).await.unwrap();
    pass(14).await;
    next_event(&mut events, |event| is_told(event, work.id)).await;
    assert_eq!(given.listed().await, [SECOND, FIRST]);
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn each_account_has_its_own() {
    let given = Talks::new().await;
    let window = &given.work.window;
    let home = create(window, "Home", true).await;
    share(window, given.folder.path(), home).await;
    given.has(FIRST, 0);
    start(window, home).await;
    given.start().await;
    given.until_listed(&[FIRST]).await;
    let homes = window
        .call::<method::ConversationsIndex>(target(home))
        .await;
    assert!(homes.unwrap().conversations.is_empty());
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn they_are_among_the_recent_ones() {
    let given = Talks::new().await;
    given.has(FIRST, 0);
    given.has(SECOND, 60);
    given.start().await;
    given.until_listed(&[SECOND, FIRST]).await;
    stop(&given.work.window, given.work.id).await;
    let page = given
        .work
        .window
        .call::<method::ChatList>(ChatListQuery::default())
        .await
        .unwrap();
    let recent: Vec<_> = page
        .recent
        .iter()
        .map(|entry| (entry.chat.session.as_str(), entry.provider))
        .collect();
    let codex = cm_proto::chat::Provider::Codex;
    assert_eq!(recent, [(SECOND, codex), (FIRST, codex)]);
    let first = &page.recent[1];
    assert_eq!(first.title, "Fix the login page");
    assert_eq!(first.project, given.project);
    assert!(!first.is_linux_only, "what was said is kept here too");
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn they_go_with_the_accounts_codex_and_come_back_with_it() {
    let given = Talks::new().await;
    given.has(FIRST, 0);
    given.start().await;
    given.until_listed(&[FIRST]).await;
    let hears = window(&given.work.daemon).await;
    let mut events = hears.subscribe(None).await.unwrap();
    given.work.remove_codex(false).await.unwrap();
    next_event(&mut events, |event| is_told(event, given.work.id)).await;
    assert!(given.listed().await.is_empty());
    given.work.add_codex().await.unwrap();
    given.until_listed(&[FIRST]).await;
    given.work.daemon.stop().await;
}
