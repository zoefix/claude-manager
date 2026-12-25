//! The idle rule of a host nobody watches: its conversation ends once its time is up, but never
//! while something of it works or waits for the person.

use std::time::Duration;

use cm_proto::ChatHostEndedBy;
use cm_proto::chat::{CardAnswer, PlanDecision};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use tokio::time::sleep;

use super::replay::{BREAK, Recording, STOP, TALK, play_out};
use super::rig::{FakeRelay, LetGo, Rig, Talk, new};

const LIMIT: Duration = Duration::from_secs(30 * 60);
const AGENT: &str = "01a2a347-0000-7000-8000-00000000000a";

/// A conversation whose relay plays `recording` out and is the test's from then on; `messages`
/// are the person's.
async fn talked(recording: Recording, messages: &[(&str, &str)]) -> (Rig, Talk, FakeRelay) {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let playing = tokio::spawn(play_out(rig.relay().await, recording));
    talk.is_open().await;
    for (turn, (key, text)) in messages.iter().enumerate() {
        talk.after(turn).await;
        talk.say(key, text).await;
    }
    (rig, talk, playing.await.unwrap())
}

/// Whether its time goes by without the rule ending it.
async fn outlasts_its_time(rig: &Rig) -> bool {
    sleep(LIMIT * 2).await;
    rig.host().end_idle(LIMIT);
    rig.host().is_steady()
}

async fn is_ended_for_idling(rig: &Rig, mut relay: FakeRelay) {
    assert!(!outlasts_its_time(rig).await);
    let let_go = loop {
        if let Err(let_go) = relay.next().await {
            break let_go;
        }
    };
    assert_eq!(let_go, LetGo::Stopped);
    relay.end();
    rig.host().until_ended().await;
    assert_eq!(rig.host().lock().ended, Some(ChatHostEndedBy::Idle));
}

fn is_message(key: &'static str) -> impl Fn(&Value) -> bool {
    move |asked| asked["params"]["clientUserMessageId"] == key
}

#[tokio::test(start_paused = true)]
async fn one_at_rest_ends_once_its_time_is_up() {
    let recording = Recording::of(TALK).up_to(is_message("k1"));
    let (rig, talk, relay) = talked(recording, &[("k1", "hello")]).await;
    talk.after(1).await;
    is_ended_for_idling(&rig, relay).await;
    talk.until(|status| status.ended.is_some()).await;
}

#[tokio::test(start_paused = true)]
async fn one_in_a_turn_stays() {
    let recording = Recording::of(BREAK);
    let (rig, _talk, _relay) = talked(recording, &[("k1", "a long answer")]).await;
    assert!(outlasts_its_time(&rig).await);
}

#[tokio::test(start_paused = true)]
async fn one_that_waits_for_the_person_stays() {
    let recording = Recording::of(TALK).up_to(is_message("k2"));
    let messages = [("k1", "hello"), ("k2", "write first.txt")];
    let (rig, talk, _relay) = talked(recording, &messages).await;
    talk.has("asks").await;
    assert!(outlasts_its_time(&rig).await);
}

/// The turn that came to the plan is over, and Codex waits for nothing.
#[tokio::test(start_paused = true)]
async fn one_whose_plan_waits_for_the_person_stays_until_they_put_it_away() {
    let recording = Recording::of(BREAK);
    let (thread, turn) = (recording.thread(), recording.turn());
    let (rig, talk, relay) = talked(recording, &[("k1", "a long answer")]).await;
    let plan = json!({ "type": "plan", "id": "plan-1", "text": "1. Look\n2. Write" });
    let over = json!({ "id": turn, "items": [], "status": "completed", "error": null });
    relay.say(&[
        json!({
            "method": "item/completed",
            "params": { "threadId": thread, "turnId": turn, "item": plan },
        }),
        json!({ "method": "turn/completed", "params": { "threadId": thread, "turn": over } }),
    ]);
    talk.has("asks").await;
    assert!(rig.host().lock().turns.is_waiting());
    assert!(outlasts_its_time(&rig).await);

    let note = String::new();
    let decision = PlanDecision::KeepPlanning { note };
    talk.answer("k2", CardAnswer::Plan { decision }).await;
    talk.has("codex: 1. Look\n2. Write").await;
    is_ended_for_idling(&rig, relay).await;
}

#[tokio::test(start_paused = true)]
async fn one_whose_command_runs_on_stays_until_that_ends() {
    let recording = Recording::of(STOP);
    let ended = recording.news("thread/backgroundTerminals/terminate");
    let recording = recording.up_to(|asked| asked["method"] == "turn/start");
    let interrupted = Recording::of(STOP).news("turn/interrupt");
    let (rig, talk, relay) = talked(recording, &[("k1", "take your time")]).await;
    talk.has("Bash: Running").await;
    // The turn alone is over.
    relay.say(&interrupted);
    assert!(outlasts_its_time(&rig).await);
    relay.say(&ended);
    is_ended_for_idling(&rig, relay).await;
}

#[tokio::test(start_paused = true)]
async fn one_whose_agent_works_on_stays_until_that_is_done() {
    let recording = Recording::of(BREAK);
    let thread = recording.thread();
    let turn = |method: &str, thread: &str, id: &str, status: &str| {
        let turn = json!({ "id": id, "items": [], "status": status, "error": null });
        json!({ "method": method, "params": { "threadId": thread, "turn": turn } })
    };
    let own_turn = recording.turn();
    let (rig, _talk, relay) = talked(recording, &[("k1", "a long answer")]).await;
    let names = json!({
        "type": "subAgentActivity",
        "id": "call-9",
        "kind": "started",
        "agentThreadId": AGENT,
        "agentPath": "/root/counter",
    });
    relay.say(&[
        json!({
            "method": "item/started",
            "params": { "threadId": thread, "turnId": own_turn, "item": names },
        }),
        turn("turn/started", AGENT, "turn-9", "inProgress"),
        turn("turn/completed", &thread, &own_turn, "completed"),
    ]);
    assert!(outlasts_its_time(&rig).await);
    relay.say(&[turn("turn/completed", AGENT, "turn-9", "completed")]);
    is_ended_for_idling(&rig, relay).await;
}
