//! No conversation the crew opened is in an account's lists, however its run ended and whenever
//! the daemon starts again.

use std::time::{Duration, SystemTime};

use cm_proto::chat::ChatListQuery;
use cm_proto::{CrewTaskState, InstancePatch, InstanceTarget, UpdateInstance, method};
use serde_json::{Value, json};

use crate::crew_chat::{event, filled, took};
use crate::support::{Lead, Whole};

const OWN: &str = "3eaf9c51-b04d-4f6e-8182-4d5e6f708192";
const CLEARED: &str = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const LOST: &str = "2a5f3d2b-8c4e-4f60-9b0c-2d3e4f5a6b7c";
const LATER: &str = "4b6a4e3c-9d5f-4a71-8c1d-3e4f5a6b7c8d";

const HOUR: Duration = Duration::from_secs(3600);

/// Claude Code's record of one message in `folder`, in the shared library, last changed `at`.
fn record(whole: &Whole, folder: &str, session: &str, at: SystemTime) {
    let records = whole
        .daemon
        .home()
        .join(".claude/projects")
        .join(cm_conversations::project_key(folder));
    std::fs::create_dir_all(&records).unwrap();
    let path = records.join(format!("{session}.jsonl"));
    let line = json!({
        "type": "user", "cwd": folder, "sessionId": session, "entrypoint": "cli",
        "timestamp": "2026-11-27T08:00:00.000Z",
        "message": {"role": "user", "content": "Do it"}
    });
    std::fs::write(&path, format!("{line}\n")).unwrap();
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(at).unwrap();
}

/// The accounts see the library's conversations, as they do by default.
async fn sync(whole: &Whole) {
    for id in [whole.boss, whole.lucky] {
        let patch = InstancePatch {
            sync_host_sessions: Some(true),
            ..InstancePatch::default()
        };
        whole
            .cli
            .call::<method::InstanceUpdate>(UpdateInstance { id, patch })
            .await
            .unwrap();
    }
}

/// What the app's sidebar, the chats' list and where conversations come from show of `sessions`.
pub async fn shown(whole: &Whole, sessions: &[&str]) -> Vec<String> {
    let mut shown = Vec::new();
    for account in [whole.boss, whole.lucky] {
        let target = InstanceTarget {
            instance: account.to_string(),
        };
        let index = whole
            .cli
            .call::<method::ConversationsIndex>(target)
            .await
            .unwrap();
        shown.extend(index.conversations.into_iter().map(|found| found.session));
        let query = ChatListQuery {
            instance: Some(cm_proto::chat::InstanceId::from(account.as_uuid())),
            cursor: None,
            limit: None,
        };
        let page = whole.cli.call::<method::ChatList>(query).await.unwrap();
        let entries = page.live.into_iter().chain(page.recent);
        shown.extend(entries.map(|entry| entry.chat.session));
    }
    shown.retain(|session| sessions.contains(&session.as_str()));
    shown.sort();
    shown.dedup();
    shown
}

/// A task of Lucky's whose conversation runs: the task, its session and its worktree.
async fn opened(
    whole: &Whole,
    lead: &mut Lead,
    title: &str,
) -> (
    String,
    String,
    String,
    cm_daemon::testing::ScriptedConversation,
) {
    let spec = format!("{title} it.");
    let task = lead
        .start(json!([{"title": title, "spec": spec, "member": "後端"}]))
        .await
        .remove(0);
    let chat = whole.member(&task, &spec).await;
    let now = whole.task(&task).await;
    let session = now.chat.unwrap().session;
    (task, session, now.worktree.unwrap(), chat)
}

fn cleared(session: &str) -> Vec<Value> {
    vec![
        event(json!({ "kind": "command_output", "name": "clear", "args": "", "text": "" })),
        event(json!({ "kind": "turn_start", "turn": "t2", "session": session })),
    ]
}

#[tokio::test(flavor = "multi_thread")]
async fn no_conversation_of_the_crews_is_listed_however_it_ended() {
    // Too late for what is only hidden by where it began (the other test).
    let now = SystemTime::now() + HOUR;
    let whole = Whole::start().await;
    sync(&whole).await;
    let project = whole.project().await;
    whole.add_members(&project.id).await;
    let mut lead = whole.goal(&project.id, "Fix the login page").await;
    let goal = lead.goal.session.clone().unwrap();
    let repo = whole.repo.to_str().unwrap().to_owned();
    record(&whole, &repo, OWN, now);
    record(&whole, &repo, &goal, now);

    // Stopped as soon as it began: nothing said of its conversation that it took the task in.
    let (task, stopped, worktree, _) = opened(&whole, &mut lead, "Stop").await;
    whole
        .cli
        .call::<method::CrewStopTask>(cm_proto::CrewTaskTarget { task: task.clone() })
        .await
        .unwrap();
    whole.until_state(&task, CrewTaskState::Stopped).await;
    assert_eq!(whole.task(&task).await.session, None, "kept nowhere");
    record(&whole, &worktree, &stopped, now);

    // `/clear` leaves the conversation the task was in.
    let (task, before, worktree, chat) = opened(&whole, &mut lead, "Clear").await;
    chat.lines(took("m1", &filled(&chat).pop().unwrap()));
    whole
        .until(&task, "at work", |task| task.session.is_some())
        .await;
    chat.lines(cleared(CLEARED));
    whole
        .until(&task, "cleared", |task| {
            task.session.as_deref() == Some(CLEARED)
        })
        .await;
    record(&whole, &worktree, &before, now);
    record(&whole, &worktree, CLEARED, now);

    let crews = [goal.as_str(), &stopped, &before, CLEARED];
    let all: Vec<&str> = crews.iter().copied().chain([OWN]).collect();
    assert_eq!(shown(&whole, &all).await, [OWN]);
    drop((lead, chat));
    let whole = whole.restarted(|_| {}).await;
    assert_eq!(shown(&whole, &all).await, [OWN], "after a restart");
    let whole = whole.restarted(|_| {}).await;
    assert_eq!(shown(&whole, &all).await, [OWN], "after another");
    whole.stop().await;
}

/// What an earlier version forgot: opened in a task's worktree, kept nowhere, and shown.
#[tokio::test(flavor = "multi_thread")]
async fn what_an_earlier_version_let_show_is_hidden_again() {
    let before = SystemTime::now() - HOUR;
    let whole = Whole::start().await;
    sync(&whole).await;
    let project = whole.project().await;
    whole.add_members(&project.id).await;
    let mut lead = whole.goal(&project.id, "Fix the login page").await;
    let (_task, session, worktree, chat) = opened(&whole, &mut lead, "Work").await;
    chat.lines(took("m1", &filled(&chat).pop().unwrap()));
    let repo = whole.repo.to_str().unwrap().to_owned();
    record(&whole, &repo, OWN, before);
    record(&whole, &worktree, &session, before);
    record(&whole, &worktree, LOST, before);
    drop((lead, chat));
    // As the version before left it.
    let whole = whole
        .restarted(|state| {
            let store = rusqlite::Connection::open(state).unwrap();
            store
                .execute("DELETE FROM crew_meta WHERE key LIKE 'session%'", [])
                .unwrap();
        })
        .await;
    // Anyone's own one there afterwards is not the crew's.
    record(&whole, &worktree, LATER, SystemTime::now() + HOUR);
    let all = [OWN, session.as_str(), LOST, LATER];
    let mut expected = vec![OWN, LATER];
    expected.sort_unstable();
    assert_eq!(shown(&whole, &all).await, expected);
    whole.stop().await;
}
