//! The account's 「同時進行的任務」 (`docs/delegation.md`): the crew's tasks at work in it hold places
//! beside the sub-sessions that Claude starts there, with its Claude and with its Codex alike.

use std::time::Duration;

use cm_proto::chat::ChatRef;
use cm_proto::{
    ChatRecord, CrewTaskState, InstancePatch, NewChatHost, TaskLimitChange, UpdateInstance, method,
};
use serde_json::{Value, json};

use crate::account_codex::{led, page};
use crate::common::{codex as accounts, share};
use crate::crew_chat::{hello, took, turn_end};
use crate::interruptions::{CONTINUE, working};
use crate::support::{PATIENCE, Whole, report};

async fn set_limit(whole: &Whole, limit: TaskLimitChange) {
    let patch = InstancePatch {
        task_limit: Some(limit),
        ..InstancePatch::default()
    };
    let id = whole.lucky;
    let update = UpdateInstance { id, patch };
    whole
        .cli
        .call::<method::InstanceUpdate>(update)
        .await
        .unwrap();
}

/// The person has the Claude of a new conversation of their own on Lucky start a sub-session;
/// what its plugin is answered.
async fn asks_for_a_sub_session(whole: &Whole) -> Value {
    let window = accounts::window(&whole.daemon).await;
    let tab = NewChatHost {
        instance: whole.lucky.to_string(),
        cwd: whole.repo.to_str().unwrap().into(),
        record: ChatRecord(json!({"v": 2, "tab": "t1"})),
        provider: None,
    };
    let host = window.call::<method::ChatHostCreate>(tab).await.unwrap().id;
    let start = json!({
        "instance": whole.lucky, "folder": whole.repo, "key": host, "text": "", "host": host,
    });
    let start = serde_json::from_value(start).unwrap();
    window.call::<method::ChatStart>(start).await.unwrap();
    let chat = whole.runners.conversation(&host).unwrap();
    chat.lines(hello());
    chat.lines(took("own", "Have a sub-session fix CI."));
    chat.start_request(
        "s-1",
        json!({"title": "Fix CI", "prompt": "Make CI green", "context": "", "worktree": false,
            "folder": null, "isAsked": true}),
    );
    let mut has_notes = false;
    tokio::time::timeout(PATIENCE, async {
        loop {
            if let Some(answer) = chat.sent("answer").pop() {
                return answer;
            }
            // Its plugin makes the notes folder that the two share.
            if !has_notes && let Some(asked) = chat.sent("notes_folder").pop() {
                let notes = json!({"type": "notes_folder", "path": "/home/claude1/notes"});
                chat.answer(asked["requestId"].as_str().unwrap(), notes);
                has_notes = true;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("it is answered")
}

/// The sub-session an answer says was started.
fn started(whole: &Whole, answer: &Value) -> ChatRef {
    assert_eq!(answer["answers"]["outcome"], "started", "{answer}");
    ChatRef {
        instance: cm_proto::chat::InstanceId::from(whole.lucky.as_uuid()),
        session: answer["answers"]["id"].as_str().unwrap().into(),
    }
}

fn is_refused(answer: &Value, numbers: &str) {
    assert_eq!(answer["answers"]["outcome"], "refused", "{answer}");
    let words = answer["message"].as_str().unwrap();
    assert!(words.contains(numbers), "{words}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_holds_a_place_whichever_agent_does_it_and_gives_it_back_once_it_is_done() {
    let whole = Whole::start_with_codex().await;
    share(&whole.cli, &whole.repo, whole.lucky).await;
    let (_, mut lead) = led(&whole).await;
    let tasks =
        json!([{"title": "The server", "spec": "Write the server half.", "member": "後端"}]);
    let server = lead.start(tasks).await.remove(0);
    let claude = working(&whole, &server, "Write the server half.").await;
    let (_, _turn) = page(&whole, &mut lead).await;

    // On automatic nothing holds a sub-session back.
    let first = started(&whole, &asks_for_a_sub_session(&whole).await);
    whole.conversation(&first).await.ended();

    set_limit(&whole, TaskLimitChange::Set(2)).await;
    let refused = asks_for_a_sub_session(&whole).await;
    is_refused(
        &refused,
        "at most 2 of Claude's own sub-sessions and crew tasks at once, as the person set it, \
         and 2 are running now",
    );
    let mut tools = whole.member_tools(whole.lucky, &claude).await;
    report(&mut tools, "The server answers").await;
    claude.line(turn_end("m1"));
    whole.until_state(&server, CrewTaskState::Done).await;
    started(&whole, &asks_for_a_sub_session(&whole).await);
    whole.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_that_starts_again_counts_what_goes_on_once() {
    let whole = Whole::start().await;
    share(&whole.cli, &whole.repo, whole.lucky).await;
    let project = whole.project().await.id;
    let lucky = json!({ "account": whole.lucky });
    whole.add_member(&project, "後端", lucky).await;
    let mut lead = whole.goal(&project, "Fix the login page").await;
    let tasks =
        json!([{"title": "The server", "spec": "Write the server half.", "member": "後端"}]);
    let server = lead.start(tasks).await.remove(0);
    working(&whole, &server, "Write the server half.").await;
    set_limit(&whole, TaskLimitChange::Set(1)).await;
    let one = "at most 1 of Claude's own sub-sessions and crew tasks at once, as the person set \
               it, and 1 is running now";
    is_refused(&asks_for_a_sub_session(&whole).await, one);
    drop(lead);

    let whole = whole.restarted(|_| {}).await;
    let claude = whole.member(&server, CONTINUE).await;
    claude.lines(took("m2", CONTINUE));
    whole.until_state(&server, CrewTaskState::Working).await;
    is_refused(&asks_for_a_sub_session(&whole).await, one);
    let mut tools = whole.member_tools(whole.lucky, &claude).await;
    report(&mut tools, "The server answers").await;
    claude.line(turn_end("m2"));
    whole.until_state(&server, CrewTaskState::Done).await;
    started(&whole, &asks_for_a_sub_session(&whole).await);
    whole.stop().await;
}
