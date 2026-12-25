//! The order in which the server of a real account was seen to tell things, and what it tells
//! besides: nothing of it is missed, stands there twice or is taken for something new.

mod codex_bed;

use cm_chat_proto::{ConversationState, ItemBody};
use codex_bed::{Bed, MAIN, asks_to_run, person, words};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const TURN: &str = "turn-0000000000000001";
const REPLY: &str = "msg_0000000000000001";

fn status(bed: &mut Bed, status: &Value) {
    let told = json!({ "threadId": MAIN, "status": status });
    bed.note("thread/status/changed", told);
}

fn active(flags: &Value) -> Value {
    json!({ "type": "active", "activeFlags": flags })
}

fn server_starts(bed: &mut Bed, status: &str) {
    let told = json!({
        "threadId": MAIN,
        "name": "notes",
        "environmentId": null,
        "status": status,
        "durationMs": null,
        "error": null,
        "failureReason": null,
    });
    bed.note("mcpServer/startupStatus/updated", told);
}

fn moderated(bed: &mut Bed) {
    let told = json!({ "threadId": MAIN, "turnId": TURN, "metadata": { "kind": "made up" } });
    bed.note("turn/moderationMetadata", told);
}

fn read(bed: &mut Bed) {
    let state = json!({ "lastReadTurnId": TURN, "isUnread": false });
    let told = json!({ "threadId": MAIN, "readState": state });
    bed.note("thread/readState/changed", told);
}

/// What a step took, and what is left of the account's limits: told after every one.
fn step_took(bed: &mut Bed, tokens: u32, percent: u32) {
    let took = json!({
        "totalTokens": tokens, "inputTokens": tokens, "cachedInputTokens": 0,
        "cacheWriteInputTokens": 0, "outputTokens": 0, "reasoningOutputTokens": 0,
    });
    let usage = json!({ "total": took, "last": took, "modelContextWindow": 258_400 });
    bed.note(
        "thread/tokenUsage/updated",
        json!({ "threadId": MAIN, "turnId": TURN, "tokenUsage": usage }),
    );
    let window =
        json!({ "usedPercent": percent, "windowDurationMins": 300, "resetsAt": 1_800_010_000 });
    let limits = json!({
        "limitId": "codex", "limitName": null, "primary": window, "secondary": null,
        "credits": null, "planType": "plus", "rateLimitReachedType": null,
    });
    bed.note(
        "account/rateLimits/updated",
        json!({ "rateLimits": limits }),
    );
}

#[test]
fn what_is_told_beside_a_turn_neither_shows_nor_says_whether_it_runs() {
    let mut bed = Bed::open();
    bed.send("hello");
    let turn = json!({ "id": TURN, "status": "inProgress", "items": [] });
    let asked = bed.answer("turn/start", json!({ "turn": turn }));
    status(&mut bed, &active(&json!([])));
    bed.turn_started(MAIN, TURN);
    bed.whole(MAIN, TURN, &person("item-0000000000000001", &asked));

    // Before the first word of the reply.
    let told = bed.viewer().next;
    for state in ["starting", "ready"] {
        server_starts(&mut bed, state);
    }
    moderated(&mut bed);
    read(&mut bed);
    assert_eq!(bed.viewer().next, told);
    assert_eq!(bed.state(), ConversationState::Replying);

    bed.begins(MAIN, TURN, words(REPLY, ""));
    let piece = json!({ "threadId": MAIN, "turnId": TURN, "itemId": REPLY, "delta": "Hi" });
    bed.note("item/agentMessage/delta", piece);
    moderated(&mut bed);
    bed.ends(MAIN, TURN, words(REPLY, "Hi there"));

    let before = bed.conversation.desktop_revision();
    step_took(&mut bed, 900, 12);
    let once = bed.conversation.desktop_revision();
    assert!(once > before);
    let told = bed.viewer().next;
    for _ in 0..20 {
        step_took(&mut bed, 900, 12);
    }
    assert_eq!(bed.conversation.desktop_revision(), once);
    read(&mut bed);
    status(&mut bed, &json!({ "type": "idle" }));
    assert_eq!(bed.viewer().next, told);
    // Idle is told a moment before the turn's end is.
    assert_eq!(bed.state(), ConversationState::Replying);
    bed.turn_ended(MAIN, TURN, "completed");
    assert_eq!(bed.state(), ConversationState::Idle);

    let told = bed.viewer().next;
    server_starts(&mut bed, "starting");
    moderated(&mut bed);
    read(&mut bed);
    step_took(&mut bed, 900, 13);
    assert_eq!(bed.viewer().next, told);
    assert_eq!(bed.state(), ConversationState::Idle);
    assert_eq!(bed.kinds(), ["user hello", "says Hi there", "end done"]);
    assert!(bed.has_nothing_to_send());
}

#[test]
fn a_command_that_ends_after_its_stopped_turn_is_the_one_that_stands_there() {
    let command = "call_0000000000000001";
    let mut item = json!({
        "type": "commandExecution",
        "id": command,
        "command": "/bin/bash -lc 'sleep 300'",
        "cwd": "/work",
        "processId": "7001",
        "source": "unifiedExecStartup",
        "status": "inProgress",
        "aggregatedOutput": null,
        "exitCode": null,
    });
    let mut bed = Bed::open();
    bed.runs("count", TURN);
    let thought = json!({
        "type": "reasoning", "id": "rs_0000000000000001", "summary": ["Counting"], "content": [],
    });
    bed.whole(MAIN, TURN, &thought);
    bed.begins(MAIN, TURN, item.clone());
    status(&mut bed, &active(&json!(["waitingOnApproval"])));
    bed.hear(asks_to_run(0, MAIN, TURN, command));
    assert_eq!(bed.state(), ConversationState::NeedsApproval);
    let (card, _) = bed.cards().remove(0);
    let yes = json!({ "kind": "permission", "decision": "allow" });
    let outcome = bed.act(json!({ "kind": "answer", "card": card, "answer": yes }));
    assert!(outcome.is_ok(), "{outcome:?}");
    let resolved = json!({ "threadId": MAIN, "requestId": 0 });
    bed.note("serverRequest/resolved", resolved);
    status(&mut bed, &active(&json!([])));
    moderated(&mut bed);
    step_took(&mut bed, 900, 12);
    step_took(&mut bed, 1_100, 12);
    assert_eq!(bed.state(), ConversationState::Replying);

    bed.stop();
    bed.answer("turn/interrupt", json!({}));
    status(&mut bed, &json!({ "type": "idle" }));
    bed.turn_ended(MAIN, TURN, "interrupted");
    let kinds = [
        "user count",
        "thinks",
        "bash stopped",
        "card answered",
        "notice turn_stopped",
        "end stopped",
    ];
    assert_eq!(bed.kinds(), kinds);
    assert_eq!(bed.state(), ConversationState::Idle);

    item["status"] = json!("failed");
    item["exitCode"] = json!(-1);
    item["aggregatedOutput"] = json!("one\ntwo\n");
    bed.ends(MAIN, TURN, item);
    assert_eq!(bed.kinds(), kinds);
    assert_eq!(bed.state(), ConversationState::Idle);
    let last_words = bed.items().into_iter().find_map(|item| match item.body {
        ItemBody::Tool(call) => call.output,
        _ => None,
    });
    assert_eq!(last_words.as_deref(), Some("one\ntwo\n"));
    if bed.is_asked("thread/backgroundTerminals/list") {
        bed.answer(
            "thread/backgroundTerminals/list",
            json!({ "data": [], "nextCursor": null }),
        );
    }
    assert!(bed.conversation.running_tasks().is_empty());
    bed.wait(60_000);
    assert_eq!(bed.kinds(), kinds);

    bed.send("go on");
    assert!(bed.is_asked("turn/start"));
}
