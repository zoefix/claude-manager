//! Turns and items as the server's own history has them.

use serde_json::{Value, json};

use super::START_MS;

/// A turn of the history, begun a minute before the test does.
pub fn turn(id: &str, status: &str, ended_at: Option<i64>, items: Value) -> Value {
    json!({
        "id": id,
        "status": status,
        "items": items,
        "itemsView": "full",
        "error": null,
        "startedAt": START_MS / 1000 - 60,
        "completedAt": ended_at,
        "durationMs": 1000,
    })
}

/// An item of the history that is over.
pub fn over(mut item: Value) -> Value {
    item["startedAtMs"] = json!(START_MS - 50_000);
    item["completedAtMs"] = json!(START_MS - 49_000);
    item
}

pub fn open(mut item: Value) -> Value {
    item["startedAtMs"] = json!(START_MS - 50_000);
    item["completedAtMs"] = Value::Null;
    item
}

/// A person's message, by the key it was sent with.
pub fn said(id: &str, key: &str, text: &str) -> Value {
    over(json!({
        "type": "userMessage",
        "id": id,
        "clientId": key,
        "content": [{ "type": "text", "text": text }],
    }))
}
