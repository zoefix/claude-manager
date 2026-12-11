//! What cuts a call short: a lead's turn that is stopped, a connection that closes, a daemon
//! that starts again in the middle. Nothing is left half done.

use std::time::Duration;

use cm_proto::{CrewClosedHow, CrewLandingState, CrewSpeaker, CrewTaskState};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{Fixture, fixture};
use crate::crew::engine::{End, Output, Start};
use crate::crew::git::Landed;
use crate::mcp::{GuestPipe, ToGuest};

/// A connection to the goal's `crew` server, as its lead's Claude Code has.
struct Connection {
    to_tools: tokio::sync::mpsc::Sender<bytes::Bytes>,
    from_tools: tokio::sync::mpsc::Receiver<ToGuest>,
    cancel: CancellationToken,
    _grant: crate::crew::lead_port::LeadGrant,
}

fn connect(fixture: &Fixture) -> Connection {
    let grant = fixture
        .crew
        .grants
        .grant_lead(&fixture.goal, fixture.account, "s");
    let admission = fixture
        .crew
        .admits_lead_server(fixture.account, &grant.server)
        .unwrap();
    let (to_tools, output) = tokio::sync::mpsc::channel(16);
    let (input, from_tools) = tokio::sync::mpsc::channel(16);
    let cancel = CancellationToken::new();
    tokio::spawn(crate::crew::serve_lead(
        std::sync::Arc::clone(&fixture.crew),
        admission,
        GuestPipe { input, output },
        cancel.clone(),
    ));
    Connection {
        to_tools,
        from_tools,
        cancel,
        _grant: grant,
    }
}

impl Connection {
    async fn send(&self, line: &Value) {
        let line = bytes::Bytes::from(format!("{line}\n"));
        self.to_tools.send(line).await.unwrap();
    }

    async fn answer(&mut self) -> String {
        match self.from_tools.recv().await.unwrap() {
            ToGuest::Data(bytes) => String::from_utf8(bytes.to_vec()).unwrap(),
            _ => String::new(),
        }
    }

    async fn call(&self, id: u32, name: &str, arguments: Value) {
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": name, "arguments": arguments}}))
            .await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_cancelled_call_keeps_its_slot_until_its_work_is_done() {
    let fixture = fixture().await;
    let store = fixture.hold_store();
    let first = connect(&fixture);
    for id in 1..=8 {
        first.call(id, "notes", json!({"text": "mine"})).await;
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
        first
            .send(
                &json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
                "params": {"requestId": id}}),
            )
            .await;
    }
    for _ in 0..200 {
        tokio::task::yield_now().await;
    }
    // Another connection of the same goal's waits its turn.
    let mut second = connect(&fixture);
    second.call(1, "members", json!({})).await;
    for _ in 0..200 {
        tokio::task::yield_now().await;
    }
    assert!(second.from_tools.try_recv().is_err(), "it waits");
    drop(store);
    let answered: Value = serde_json::from_str(&second.answer().await).unwrap();
    assert_eq!(answered["id"], 1);
    assert_eq!(answered["result"]["isError"], false, "{answered}");
    second.call(2, "notes", json!({})).await;
    let answered = second.answer().await;
    assert!(answered.contains("mine"), "{answered}");
}

/// The text of a tool's answer, and whether it is an error.
fn told(answer: &str) -> (String, bool) {
    let answer: Value = serde_json::from_str(answer).unwrap();
    let result = &answer["result"];
    let text = result["content"][0]["text"].as_str().unwrap_or_default();
    (text.to_owned(), result["isError"] == true)
}

/// 09JFB2J1.
#[tokio::test(start_paused = true)]
async fn twenty_reads_at_once_are_all_answered() {
    let fixture = fixture().await;
    let task = fixture.start("Front").await;
    let store = fixture.hold_store();
    let mut connection = connect(&fixture);
    for id in 1..=20 {
        connection.call(id, "read", json!({"task": task})).await;
    }
    for _ in 0..200 {
        tokio::task::yield_now().await;
    }
    assert!(connection.from_tools.try_recv().is_err());
    drop(store);
    let mut ids = Vec::new();
    for _ in 1..=20 {
        let answer = connection.answer().await;
        let (text, is_error) = told(&answer);
        assert!(!is_error && text.contains("All of it."), "{answer}");
        let answer: Value = serde_json::from_str(&answer).unwrap();
        ids.push(answer["id"].as_u64().unwrap());
    }
    ids.sort_unstable();
    assert_eq!(ids, (1..=20).collect::<Vec<u64>>());
}

/// 09JFB2J1.
#[tokio::test(start_paused = true)]
async fn calls_past_those_that_may_wait_are_told_they_did_not_run() {
    let fixture = fixture().await;
    let task = fixture.start("Front").await;
    let store = fixture.hold_store();
    let mut first = connect(&fixture);
    for id in 1..=32 {
        first.call(id, "read", json!({"task": task})).await;
    }
    for _ in 0..200 {
        tokio::task::yield_now().await;
    }
    first.call(33, "read", json!({"task": task})).await;
    let (text, is_error) = told(&first.answer().await);
    assert!(is_error, "{text}");
    assert!(
        text.contains("at most 32 crew calls at once on one connection: this one did not run"),
        "{text}"
    );
    let mut second = connect(&fixture);
    second.call(1, "read", json!({"task": task})).await;
    let (text, is_error) = told(&second.answer().await);
    assert!(is_error, "{text}");
    assert!(
        text.contains("at most 8 crew calls run at once for one goal and 24 more wait their turn: this one did not run"),
        "{text}"
    );
    assert!(
        text.contains("read takes up to 10 tasks in one call"),
        "{text}"
    );
    tokio::time::advance(Duration::from_secs(31)).await;
    for _ in 0..24 {
        let (text, is_error) = told(&first.answer().await);
        assert!(is_error && text.contains("waited 30 seconds"), "{text}");
    }
    drop(store);
    for _ in 0..8 {
        let (text, is_error) = told(&first.answer().await);
        assert!(!is_error && text.contains("All of it."), "{text}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_leads_calls_and_lineups_are_limited_by_the_minute() {
    let fixture = fixture().await;
    let mut connection = connect(&fixture);
    let lineup = json!({"intro": "x", "cards": [
        {"name": "QA", "worker": "agent:a0001", "reason": "y"},
    ]});
    for id in 1..=4 {
        connection.call(id, "propose_lineup", lineup.clone()).await;
        let answer = connection.answer().await;
        assert!(answer.contains("lineup"), "{answer}");
    }
    connection.call(5, "propose_lineup", lineup.clone()).await;
    let answer = connection.answer().await;
    assert!(answer.contains("at most 4 lineups a minute"), "{answer}");
    for id in 6..=120 {
        connection.call(id, "members", json!({})).await;
        connection.answer().await;
    }
    connection.call(121, "members", json!({})).await;
    let answer = connection.answer().await;
    assert!(answer.contains("at most 120 crew calls"), "{answer}");
    tokio::time::sleep(Duration::from_secs(61)).await;
    connection.call(122, "propose_lineup", lineup).await;
    let answer = connection.answer().await;
    assert!(!answer.contains("at most"), "{answer}");
}

#[tokio::test(start_paused = true)]
async fn a_merge_goes_on_when_its_turn_is_stopped() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Codex").await;
    fixture
        .member(
            &task,
            "report",
            json!({"outcome": "succeeded", "summary": "x"}),
        )
        .await
        .unwrap();
    run.turn_ended("x").await;
    fixture.until(&task, CrewTaskState::Done).await;
    run.end(crate::crew::engine::End::Stopped);
    let gate = fixture.places.close_gate();
    let connection = connect(&fixture);
    connection.call(1, "merge", json!({"tasks": [task]})).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    connection
        .send(
            &json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
            "params": {"requestId": 1}}),
        )
        .await;
    connection.cancel.cancel();
    tokio::time::sleep(Duration::from_millis(200)).await;
    gate.add_permits(1);
    let closed = fixture.until(&task, CrewTaskState::Closed).await;
    assert_eq!(closed.closed.unwrap().how, CrewClosedHow::Merged);
}

#[tokio::test(start_paused = true)]
async fn a_landing_goes_on_and_a_start_is_whole() {
    let fixture = fixture().await;
    let (_task, _run) = fixture.playing("Codex").await;
    fixture.until_branch().await;
    *fixture.places.landed.lock().unwrap() = Some(Landed::Done {
        into: "main".into(),
        commit: "d".repeat(40),
    });
    let gate = fixture.places.close_gate();
    let connection = connect(&fixture);
    connection.call(1, "land", json!({})).await;
    connection
        .call(
            2,
            "start",
            json!({"tasks": [{"title": "Do it", "spec": "x", "member": "Front"}]}),
        )
        .await;
    tokio::time::sleep(Duration::from_millis(1)).await;
    connection.cancel.cancel();
    drop(connection);
    let state = || {
        let landing = fixture.crew.goal_view(&fixture.goal).unwrap().landing;
        landing.map(|landing| landing.state)
    };
    gate.add_permits(1);
    for _ in 0..200 {
        if state() == Some(CrewLandingState::Landed) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(state(), Some(CrewLandingState::Landed));
    // Whatever was begun is begun whole: a working task has its run.
    let run = fixture.engines.next().await;
    let view = fixture.until(&run.spec.task, CrewTaskState::Working).await;
    assert_eq!(view.member_name, "Front");
}

#[tokio::test(start_paused = true)]
async fn a_landing_the_daemon_left_is_open_again() {
    let mut fixture = fixture().await;
    let (_task, _run) = fixture.playing("Codex").await;
    fixture.until_branch().await;
    let _gate = fixture.places.close_gate();
    let connection = connect(&fixture);
    connection.call(1, "land", json!({})).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let landing = fixture.crew.goal_view(&fixture.goal).unwrap().landing;
    assert_eq!(landing.unwrap().state, CrewLandingState::Landing);
    fixture.restart().await;
    let landing = fixture.crew.goal_view(&fixture.goal).unwrap().landing;
    assert_eq!(landing.unwrap().state, CrewLandingState::Open);
}

/// A task of Codex's that is done, its run ended.
async fn done(fixture: &Fixture) -> String {
    let (task, run) = fixture.playing("Codex").await;
    let report = json!({"outcome": "succeeded", "summary": "x"});
    fixture.member(&task, "report", report).await.unwrap();
    run.turn_ended("x").await;
    fixture.until(&task, CrewTaskState::Done).await;
    run.end(End::Stopped);
    task
}

/// Calls a lead's tool without waiting for it.
fn calls(
    fixture: &Fixture,
    tool: &'static str,
    arguments: Value,
) -> tokio::task::JoinHandle<Result<Value, String>> {
    let crew = std::sync::Arc::clone(&fixture.crew);
    let goal = fixture.goal.clone();
    tokio::spawn(async move { crew.call_lead_tool(&goal, tool, arguments).await })
}

#[tokio::test(start_paused = true)]
async fn a_message_that_comes_while_a_task_is_merged_is_not_lost_with_it() {
    let fixture = fixture().await;
    let task = done(&fixture).await;
    let gate = fixture.places.close_gate();
    let merging = calls(&fixture, "merge", json!({"tasks": [task]}));
    tokio::time::sleep(Duration::from_millis(200)).await;
    let twice = fixture
        .lead("merge", json!({"tasks": [task]}))
        .await
        .unwrap();
    assert_eq!(twice["results"][0]["result"], "refused", "{twice}");
    let sent = fixture
        .lead("send", json!({"task": task, "text": "One more thing."}))
        .await
        .unwrap();
    assert_eq!(sent["sent"], "with_start", "{sent}");
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Done);
    gate.add_permits(1);
    let merged = merging.await.unwrap().unwrap();
    let result = &merged["results"][0];
    assert_eq!(result["result"], "merged");
    assert!(
        result["reason"].as_str().unwrap().contains("it goes on"),
        "{merged}"
    );
    let run = fixture.engines.next().await;
    match &run.spec.start {
        Start::Resume { message, .. } => {
            assert_eq!(message.as_ref().unwrap().text, "One more thing.");
        }
        fresh @ Start::Fresh { .. } => panic!("{fresh:?}"),
    }
    fixture.until(&task, CrewTaskState::Working).await;
}

#[tokio::test(start_paused = true)]
async fn a_message_that_comes_while_a_task_is_closed_keeps_it_open() {
    let fixture = fixture().await;
    let task = done(&fixture).await;
    let gate = fixture.places.close_gate();
    let closing = calls(&fixture, "close", json!({"task": task, "how": "kept"}));
    tokio::time::sleep(Duration::from_millis(200)).await;
    fixture
        .crew
        .send(&task, CrewSpeaker::You, "Wait!", &[], false)
        .await
        .unwrap();
    let moved = fixture
        .lead("move", json!({"task": task, "member": "Front"}))
        .await
        .unwrap_err();
    assert!(moved.contains("being merged or closed"), "{moved}");
    gate.add_permits(1);
    closing.await.unwrap().unwrap();
    let run = fixture.engines.next().await;
    assert_eq!(run.spec.task, task);
    run.started("s-1").await;
    // Closed, it takes what it had not read with it; a done one that has not is asked first.
    fixture.lead("stop", json!({"task": task})).await.unwrap();
    run.end(End::Stopped);
    let gate = fixture.places.close_gate();
    gate.add_permits(1);
    fixture
        .lead("close", json!({"task": task, "how": "kept"}))
        .await
        .unwrap();
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Closed);
}

#[tokio::test(start_paused = true)]
async fn a_done_task_with_a_message_it_did_not_read_is_not_merged() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    fixture
        .lead("send", json!({"task": task, "text": "And this."}))
        .await
        .unwrap();
    let (message, ..) = run.message().await;
    run.say(Output::Undelivered {
        id: message,
        reason: "the turn ended".into(),
    })
    .await;
    let report = json!({"outcome": "succeeded", "summary": "x"});
    fixture.member(&task, "report", report).await.unwrap();
    run.turn_ended("x").await;
    fixture.until(&task, CrewTaskState::Done).await;
    run.end(End::Stopped);
    let merged = fixture
        .lead("merge", json!({"tasks": [task]}))
        .await
        .unwrap();
    let reason = merged["results"][0]["reason"].as_str().unwrap();
    assert!(reason.contains("has not read"), "{reason}");
    assert_eq!(fixture.view(&task).await.unread, 1);
}
