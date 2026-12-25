//! The official Codex server's history as a viewer gets it, through the public function alone:
//! a conversation read back whole, and whatever else the server might answer.

use cm_chat::codex::past::items;
use cm_chat_proto::{ItemBody, TurnEndReason};
use pretty_assertions::assert_eq;
use proptest::prelude::*;
use serde_json::{Value, json};

const FINDINGS: &str = "It cannot run.\n\nReview comment:\n\n- [P1] Divides by zero";

/// An official turn that began `seconds` after the conversation, over in half a second.
fn turn(id: &str, seconds: i64, items: &Value) -> Value {
    json!({
        "id": id,
        "clientTurnId": null,
        "rootTurnId": id,
        "itemsView": "full",
        "status": "completed",
        "error": null,
        "startedAt": 1_798_021_710 + seconds,
        "completedAt": 1_798_021_711 + seconds,
        "durationMs": 500,
        "metadata": null,
        "items": items,
    })
}

fn but(mut turn: Value, fields: Value) -> Value {
    if let (Value::Object(known), Value::Object(fields)) = (&mut turn, fields) {
        known.extend(fields);
    }
    turn
}

fn said(id: &str, text: &str, at: i64) -> Value {
    json!({
        "type": "userMessage",
        "id": id,
        "clientId": null,
        "content": [{ "type": "text", "text": text, "text_elements": [] }],
        "startedAtMs": 1_798_021_710_000_i64 + at,
        "completedAtMs": 1_798_021_710_000_i64 + at,
    })
}

fn answered(id: &str, text: &str, at: i64) -> Value {
    json!({
        "type": "agentMessage",
        "id": id,
        "moderation": null,
        "text": text,
        "phase": null,
        "memoryCitation": null,
        "delivery": null,
        "questions": null,
        "fileEnvironment": null,
        "startedAtMs": 1_798_021_710_000_i64 + at,
        "completedAtMs": 1_798_021_710_010_i64 + at,
    })
}

/// The items of a turn that thought, ran a command and changed two files.
fn worked() -> Value {
    json!([
        said("u1", "work", 100),
        {
            "type": "reasoning",
            "id": "rs1",
            "summary": ["thinking"],
            "content": [],
            "startedAtMs": 1_798_021_710_120_i64,
            "completedAtMs": 1_798_021_710_131_i64,
        },
        {
            "type": "commandExecution",
            "id": "call-1",
            "pluginId": null,
            "scriptPath": null,
            "command": "/bin/bash -lc 'echo hi'",
            "cwd": "/home/lab/work",
            "processId": "51152",
            "source": "unifiedExecStartup",
            "status": "completed",
            "commandActions": [{ "type": "unknown", "command": "echo hi" }],
            "aggregatedOutput": "hi\n",
            "exitCode": 0,
            "durationMs": 0,
            "startedAtMs": 1_798_021_710_173_i64,
            "completedAtMs": 1_798_021_710_180_i64,
        },
        {
            "type": "fileChange",
            "id": "call-2",
            "changes": [
                {
                    "path": "/home/lab/work/one.txt",
                    "kind": { "type": "update", "move_path": null },
                    "diff": "@@ -1,3 +1,3 @@\n a\n-b\n+B\n c\n",
                },
                {
                    "path": "/home/lab/work/two.txt",
                    "kind": { "type": "add" },
                    "diff": "first\nsecond\n",
                },
            ],
            "status": "completed",
            "startedAtMs": 1_798_021_710_268_i64,
            "completedAtMs": 1_798_021_710_270_i64,
        },
        answered("m1", "done", 279),
    ])
}

/// What only some turns have.
fn asked_around() -> Value {
    json!([
        said("u2", "look around", 1_100),
        {
            "type": "webSearch",
            "id": "ws1",
            "query": "codex app-server",
            "action": {
                "type": "search",
                "query": "codex app-server",
                "queries": ["codex app-server"],
            },
            "results": null,
            "startedAtMs": 1_798_021_711_178_i64,
            "completedAtMs": 1_798_021_711_259_i64,
        },
        {
            "type": "mcpToolCall",
            "id": "t1",
            "server": "notes",
            "environmentId": null,
            "tool": "save",
            "status": "completed",
            "arguments": { "name": "never", "text": "x" },
            "appContext": null,
            "mcpAppUi": null,
            "pluginId": null,
            "readOnlyHint": null,
            "result": {
                "content": [{ "type": "text", "text": "saved" }],
                "structuredContent": null,
                "_meta": null,
            },
            "error": null,
            "durationMs": 39,
            "startedAtMs": 1_798_021_711_292_i64,
            "completedAtMs": 1_798_021_711_337_i64,
        },
        {
            "type": "collabAgentToolCall",
            "id": "s2",
            "tool": "wait",
            "status": "completed",
            "senderThreadId": "parent",
            "receiverThreadIds": [],
            "prompt": null,
            "model": null,
            "reasoningEffort": null,
            "agentsStates": {},
            "startedAtMs": 1_798_021_711_340_i64,
            "completedAtMs": 1_798_021_711_341_i64,
        },
        {
            "type": "plan",
            "id": "p1",
            "text": "# Add a greeting\n\n- Write hello.txt\n",
            "startedAtMs": 1_798_021_711_400_i64,
            "completedAtMs": 1_798_021_711_410_i64,
        },
    ])
}

/// A conversation as `thread/turns/list` holds it, the oldest turn first.
fn conversation() -> Vec<Value> {
    let compacted = json!([{
        "type": "contextCompaction",
        "id": "cc1",
        "startedAtMs": 1_798_021_712_010_i64,
        "completedAtMs": 1_798_021_712_425_i64,
    }]);
    let reviewers = but(
        turn(
            "reviewers",
            3,
            &json!([said("u3", "Review the changes.", 3_060)]),
        ),
        json!({
            "rootTurnId": "review",
            "status": "interrupted",
            "completedAt": null,
            "durationMs": null,
        }),
    );
    let review = turn(
        "review",
        3,
        &json!([
            {
                "type": "enteredReviewMode",
                "id": "entered",
                "review": "current changes",
                "startedAtMs": 1_798_021_713_001_i64,
                "completedAtMs": 1_798_021_713_001_i64,
            },
            {
                "type": "exitedReviewMode",
                "id": "left",
                "review": FINDINGS,
                "startedAtMs": 1_798_021_713_700_i64,
                "completedAtMs": 1_798_021_713_700_i64,
            },
            answered("m3", FINDINGS, 3_706),
        ]),
    );
    let failed = but(
        turn("failed", 4, &json!([said("u4", "this one fails", 4_010)])),
        json!({
            "status": "failed",
            "error": {
                "message": "{\"error\": {\"message\": \"made up by the test bed\"}}",
                "codexErrorInfo": "other",
                "additionalDetails": null,
                "misalignment": null,
            },
        }),
    );
    let running = but(
        turn("running", 5, &json!([said("u5", "a long answer", 5_010)])),
        json!({ "status": "inProgress", "completedAt": null, "durationMs": null }),
    );
    vec![
        turn("worked", 0, &worked()),
        turn("asked", 1, &asked_around()),
        turn("compacted", 2, &compacted),
        reviewers,
        review,
        failed,
        running,
    ]
}

#[test]
fn reads_a_turn_back_as_it_went() {
    let shown = items(&[turn("worked", 0, &worked())]);
    let kinds: Vec<String> = shown
        .iter()
        .map(|item| match &item.body {
            ItemBody::User { text, .. } => format!("user: {text}"),
            ItemBody::Assistant { text, .. } => format!("assistant: {text}"),
            ItemBody::Thinking { text, .. } => format!("thinking: {text}"),
            ItemBody::Tool(call) => call.name.clone(),
            ItemBody::TurnEnd { reason, files, .. } => format!("{reason:?}, {} files", files.len()),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "user: work",
            "thinking: thinking",
            "Bash",
            "Edit",
            "Write",
            "assistant: done",
            "Done, 2 files"
        ]
    );
}

#[test]
fn ends_every_turn_that_is_over_once() {
    let ends: Vec<TurnEndReason> = items(&conversation())
        .iter()
        .filter_map(|item| match &item.body {
            ItemBody::TurnEnd { reason, .. } => Some(*reason),
            _ => None,
        })
        .collect();
    // The review's two turns are one, compacting only leaves its mark, and the last one still runs.
    assert_eq!(
        ends,
        [
            TurnEndReason::Done,
            TurnEndReason::Done,
            TurnEndReason::Done,
            TurnEndReason::Error
        ]
    );
}

#[test]
fn tells_the_viewer_which_turn_each_message_opened() {
    let named: Vec<String> = items(&conversation())
        .iter()
        .filter_map(|item| {
            let sent = serde_json::to_value(item).expect("serializes");
            sent["body"]["ref"].as_str().map(str::to_owned)
        })
        .collect();
    assert_eq!(named, ["worked", "asked", "reviewers", "failed", "running"]);
}

/// Where every value below `value` stands, as JSON pointers.
fn places(value: &Value, at: &str, found: &mut Vec<String>) {
    let mut visit = |key: &str, inner: &Value| {
        let place = format!("{at}/{key}");
        places(inner, &place, found);
        found.push(place);
    };
    match value {
        Value::Array(entries) => {
            for (index, entry) in entries.iter().enumerate() {
                visit(&index.to_string(), entry);
            }
        }
        Value::Object(fields) => {
            for (key, inner) in fields {
                visit(key, inner);
            }
        }
        _ => {}
    }
}

/// What becomes of one value of a history.
#[derive(Debug, Clone)]
enum Change {
    Gone,
    Odd(Value),
    /// An entry of a list comes a second time.
    Again,
    /// The list it stands in is the other way round.
    Turned,
}

fn change() -> impl Strategy<Value = Change> {
    let words = [
        "userMessage",
        "commandExecution",
        "fileChange",
        "enteredReviewMode",
        "contextCompaction",
        "inProgress",
        "interrupted",
        "declined",
        "review",
        "worked",
        "u1",
        "call-1",
    ];
    let odd = prop_oneof![
        Just(Value::Null),
        Just(json!([])),
        Just(json!({})),
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        any::<f64>().prop_map(Value::from),
        any::<String>().prop_map(Value::from),
        prop::sample::select(words.to_vec()).prop_map(Value::from),
    ];
    prop_oneof![
        4 => Just(Change::Gone),
        4 => odd.prop_map(Change::Odd),
        1 => Just(Change::Again),
        1 => Just(Change::Turned),
    ]
}

fn apply(history: &mut Value, place: &str, change: &Change) {
    let (holder, key) = place.rsplit_once('/').expect("a pointer");
    let index: usize = key.parse().unwrap_or(0);
    let holder = history.pointer_mut(holder).expect("a place in it");
    match (holder, change) {
        (Value::Object(fields), Change::Gone) => {
            fields.remove(key);
        }
        (Value::Object(fields), Change::Odd(odd)) => {
            fields.insert(key.to_owned(), odd.clone());
        }
        (Value::Array(entries), Change::Gone) => {
            entries.remove(index);
        }
        (Value::Array(entries), Change::Odd(odd)) => entries[index] = odd.clone(),
        (Value::Array(entries), Change::Again) => entries.push(entries[index].clone()),
        (Value::Array(entries), Change::Turned) => entries.reverse(),
        _ => {}
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    #[test]
    fn reads_whatever_became_of_a_history_the_same_twice(
        changes in prop::collection::vec((any::<prop::sample::Index>(), change()), 1..16),
    ) {
        let mut history = Value::Array(conversation());
        for (at, change) in &changes {
            let mut found = Vec::new();
            places(&history, "", &mut found);
            if !found.is_empty() {
                apply(&mut history, at.get(&found), change);
            }
        }
        let turns = history.as_array().expect("turns");
        let first = items(turns);
        let orders = first.iter().map(|item| item.order);
        prop_assert!(orders.eq(0..first.len() as u64));
        prop_assert_eq!(items(turns), first);
    }

    #[test]
    fn puts_shuffled_items_back_in_the_order_they_began(
        shuffled in Just(worked().as_array().cloned().expect("items")).prop_shuffle(),
    ) {
        let in_order = items(&[turn("worked", 0, &worked())]);
        prop_assert_eq!(items(&[turn("worked", 0, &json!(shuffled))]), in_order);
    }
}
