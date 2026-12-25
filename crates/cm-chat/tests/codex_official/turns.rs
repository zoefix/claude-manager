//! Turns and items as the history gives them, one turn a minute.

use serde_json::{Value, json};

/// When the conversation began, in seconds.
const START: i64 = 1_798_021_710;
pub const FINDINGS: &str = "It cannot run.\n\n- [P1] Divides by zero";

fn began(turn: usize) -> i64 {
    START + 60 * i64::try_from(turn).expect("a small number")
}

fn with(mut value: Value, fields: Value) -> Value {
    if let (Value::Object(known), Value::Object(fields)) = (&mut value, fields) {
        known.extend(fields);
    }
    value
}

/// Each later than the one before, as the server's own.
pub fn id(turn: usize) -> String {
    format!("01a1{turn:04x}-0000-7000-8000-{turn:012}")
}

/// Turn number `turn` of the conversation, over in half a minute.
pub fn turn(turn: usize, items: &[Value]) -> Value {
    json!({
        "id": id(turn),
        "clientTurnId": null,
        "rootTurnId": id(turn),
        "itemsView": "full",
        "status": "completed",
        "error": null,
        "startedAt": began(turn),
        "completedAt": began(turn) + 30,
        "durationMs": 30_000,
        "metadata": null,
        "items": items,
    })
}

/// One without an end: it runs, or the server died on it.
pub fn open(number: usize, items: &[Value]) -> Value {
    let fields = json!({ "status": "inProgress", "completedAt": null, "durationMs": null });
    with(turn(number, items), fields)
}

fn item(kind: &str, turn: usize, place: usize, fields: Value) -> Value {
    let at = began(turn) * 1000 + 10 * i64::try_from(place).expect("a small number");
    let common = json!({
        "type": kind,
        "id": format!("{kind}-{turn:06}-{place:06}"),
        "startedAtMs": at,
        "completedAtMs": at + 5,
    });
    with(common, fields)
}

pub fn said(turn: usize, place: usize, text: &str) -> Value {
    let content = json!([{ "type": "text", "text": text, "text_elements": [] }]);
    let fields = json!({ "clientId": null, "content": content });
    item("userMessage", turn, place, fields)
}

pub fn answered(turn: usize, place: usize, text: &str) -> Value {
    item(
        "agentMessage",
        turn,
        place,
        json!({ "text": text, "phase": null }),
    )
}

/// A command whose id is the model's own count of its calls, which begins anew every turn.
pub fn ran(turn: usize, place: usize, output: &str) -> Value {
    let fields = json!({
        "id": format!("call_{place}"),
        "command": "/bin/bash -lc 'just test'",
        "cwd": "/home/me/app",
        "processId": "30202",
        "source": "unifiedExecStartup",
        "status": "completed",
        "commandActions": [{ "type": "unknown", "command": "just test" }],
        "aggregatedOutput": output,
        "exitCode": 0,
        "durationMs": 4,
    });
    item("commandExecution", turn, place, fields)
}

/// A turn in which a tool of an MCP server gave back a picture.
pub fn looked(number: usize) -> Value {
    let content = json!([{ "type": "image", "data": "iVBORw==", "mimeType": "image/png" }]);
    let fields = json!({
        "server": "notes",
        "tool": "look",
        "status": "completed",
        "arguments": {},
        "result": { "content": content, "structuredContent": null },
        "error": null,
        "durationMs": 4,
    });
    let call = item("mcpToolCall", number, 1, fields);
    turn(
        number,
        &[said(number, 0, "look"), call, answered(number, 2, "a dot")],
    )
}

pub fn compacted(number: usize) -> Value {
    turn(number, &[item("contextCompaction", number, 0, json!({}))])
}

/// A turn with a question, `calls` commands and an answer.
pub fn worked(number: usize, calls: usize) -> Value {
    let mut items = vec![said(number, 0, &format!("question {number}"))];
    items.extend((1..=calls).map(|place| ran(number, place, &format!("line {place}\n"))));
    items.push(answered(number, calls + 1, &format!("answer {number}")));
    turn(number, &items)
}

/// A review as its two turns, numbers `first` and the one behind it: what its reviewer did, then
/// its own marks, findings and end. In some forks they stand the other way round.
pub fn review(first: usize, is_turned: bool) -> [Value; 2] {
    let (reviewers, own) = if is_turned {
        (first + 1, first)
    } else {
        (first, first + 1)
    };
    let told = said(reviewers, 1, "Review the current code changes.");
    let looked = ran(reviewers, 2, "?? new.py\n");
    let entered = item(
        "enteredReviewMode",
        own,
        0,
        json!({ "review": "current changes" }),
    );
    let left = item("exitedReviewMode", own, 3, json!({ "review": FINDINGS }));
    let found = answered(own, 4, FINDINGS);
    let half = json!({
        "rootTurnId": id(own),
        "status": "interrupted",
        "completedAt": null,
        "durationMs": null,
    });
    let reviewers = with(turn(reviewers, &[told, looked]), half);
    let own = turn(own, &[entered, left, found]);
    if is_turned {
        [own, reviewers]
    } else {
        [reviewers, own]
    }
}

/// A turn whose calls said a lot: some thirty of them are more than one line of the relay's.
pub fn heavy(number: usize, calls: usize) -> Value {
    let mut items = vec![said(number, 0, "go")];
    items.extend((1..=calls).map(|place| ran(number, place, &output())));
    items.push(answered(number, calls + 1, "done"));
    turn(number, &items)
}

/// More of it than an item shows.
pub fn output() -> String {
    "0123456789abcde\n".repeat(2048)
}

/// A conversation of every kind of turn, as many as `kinds` has.
pub fn conversation(kinds: &[u8]) -> Vec<Value> {
    let mut turns = vec![worked(0, 1)];
    for kind in kinds {
        let next = turns.len();
        match kind {
            0 => turns.push(compacted(next)),
            1 => turns.extend(review(next, false)),
            2 => turns.extend(review(next, true)),
            // One the server died on.
            3 => turns.push(open(next, &[said(next, 0, "go")])),
            calls => turns.push(worked(next, usize::from(*calls) - 4)),
        }
    }
    turns.push(worked(turns.len(), 0));
    turns
}
