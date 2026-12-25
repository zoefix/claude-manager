//! What OpenAI's own server answers about the history of a conversation, as release 0.180.0
//! does, for tests: its turns and their items, page by page.

use serde_json::{Value, json};

/// The most turns or items it lists at once, and how many where nobody says.
const MOST: usize = 100;
const SOME: usize = 25;

/// The turns of one conversation, oldest first, each with its items.
#[derive(Debug, Clone, Default)]
pub(crate) struct Turns(pub(crate) Vec<Value>);

impl Turns {
    /// `None` for a request about something else.
    pub(crate) fn answer(&self, method: &str, params: &Value) -> Option<Result<Value, Value>> {
        match method {
            "thread/turns/list" => Some(self.list(params)),
            "thread/items/list" => Some(self.items(params)),
            _ => None,
        }
    }

    /// The newest first.
    fn list(&self, params: &Value) -> Result<Value, Value> {
        let end = place(params, "turnsBefore")?.unwrap_or(self.0.len());
        let turns = self.0.get(..end).ok_or_else(|| bad_cursor(params))?;
        let start = end.saturating_sub(limit(params));
        let has_items = params["itemsView"] == "full";
        let page = turns[start..].iter().rev().cloned().map(|mut turn| {
            if !has_items {
                (turn["items"], turn["itemsView"]) = (json!([]), json!("notLoaded"));
            }
            turn
        });
        Ok(json!({
            "data": page.collect::<Vec<_>>(),
            "nextCursor": (start > 0).then(|| json!({ "turnsBefore": start }).to_string()),
            "backwardsCursor": null,
            "itemsRevision": 1,
        }))
    }

    /// Those of one turn, oldest first; none of a turn that is not there.
    fn items(&self, params: &Value) -> Result<Value, Value> {
        let mut turns = self.0.iter();
        let turn = turns.find(|turn| turn["id"] == params["turnId"]);
        let items = turn.and_then(|turn| turn["items"].as_array());
        let items = items.map_or(&[][..], Vec::as_slice);
        let start = place(params, "itemsFrom")?.unwrap_or(0);
        let rest = items.get(start..).ok_or_else(|| bad_cursor(params))?;
        let end = start + rest.len().min(limit(params));
        let page = items[start..end].iter().map(|item| {
            json!({
                "turnId": params["turnId"], "item": item,
                "startedAtMs": item["startedAtMs"], "completedAtMs": item["completedAtMs"],
            })
        });
        Ok(json!({
            "data": page.collect::<Vec<_>>(),
            "nextCursor": (end < items.len()).then(|| json!({ "itemsFrom": end }).to_string()),
        }))
    }
}

fn limit(params: &Value) -> usize {
    let limit = params["limit"]
        .as_u64()
        .and_then(|limit| limit.try_into().ok());
    limit.unwrap_or(SOME).clamp(1, MOST)
}

/// Where a page begins: a cursor is a text that only the server reads.
fn place(params: &Value, kind: &str) -> Result<Option<usize>, Value> {
    if params["cursor"].is_null() {
        return Ok(None);
    }
    let cursor = params["cursor"].as_str().unwrap_or_default();
    let place = serde_json::from_str::<Value>(cursor)
        .ok()
        .and_then(|cursor| cursor[kind].as_u64()?.try_into().ok());
    place.map(Some).ok_or_else(|| bad_cursor(params))
}

fn bad_cursor(params: &Value) -> Value {
    json!({ "code": -32600, "message": format!("invalid cursor: {}", params["cursor"]) })
}

/// Turn number `number` of a conversation, a minute after the one before: the person said `asked`
/// and `items` came of it.
pub(crate) fn turn(number: u32, asked: &str, items: &[Value]) -> Value {
    let id = turn_id(number);
    let began = 1_798_021_710 + 60 * i64::from(number);
    let said = json!({
        "type": "userMessage", "id": format!("msg-{id}"), "clientId": null,
        "content": [{ "type": "text", "text": asked, "text_elements": [] }],
        "startedAtMs": began * 1000, "completedAtMs": began * 1000,
    });
    let items: Vec<&Value> = std::iter::once(&said).chain(items).collect();
    json!({
        "id": id, "clientTurnId": null, "rootTurnId": id, "itemsView": "full",
        "status": "completed", "error": null, "startedAt": began, "completedAt": began + 30,
        "durationMs": 30_000, "metadata": null, "items": items,
    })
}

/// The id of turn number `number`, each later than the one before, as the server's own are.
pub(crate) fn turn_id(number: u32) -> String {
    format!("01a2a5b1-{number:04x}-7000-8000-{number:012}")
}

/// What Codex says in answer, as item `id`.
pub(crate) fn answered(id: &str, text: &str) -> Value {
    json!({ "type": "agentMessage", "id": id, "text": text, "phase": null })
}

/// A command that it ran, as item `id`, and what that printed.
#[cfg(test)]
pub(crate) fn ran(id: &str, command: &str, printed: &str) -> Value {
    json!({
        "type": "commandExecution", "id": id, "command": format!("/bin/bash -lc '{command}'"),
        "cwd": "/home/user", "processId": "30202", "source": "unifiedExecStartup",
        "status": "completed", "commandActions": [{ "type": "unknown", "command": command }],
        "aggregatedOutput": printed, "exitCode": 0, "durationMs": 4,
    })
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn ids(page: &Value, name: impl Fn(&Value) -> &Value) -> Vec<&str> {
        let entries = page["data"].as_array().unwrap().iter();
        entries.map(|entry| name(entry).as_str().unwrap()).collect()
    }

    #[test]
    fn it_goes_back_page_by_page_and_on_through_a_turn() {
        let said = |number| {
            turn(
                number,
                "go on",
                &[answered("a", "one"), answered("b", "two")],
            )
        };
        let turns = Turns((0..5).map(said).collect());
        let ask = |method, params: Value| turns.answer(method, &params).unwrap();

        let page = ask(
            "thread/turns/list",
            json!({ "limit": 2, "itemsView": "full" }),
        )
        .unwrap();
        assert_eq!(ids(&page, |turn| &turn["id"]), [turn_id(4), turn_id(3)]);
        assert_eq!(page["data"][0]["items"].as_array().unwrap().len(), 3);
        let on = json!({ "limit": 9, "cursor": page["nextCursor"], "itemsView": "notLoaded" });
        let page = ask("thread/turns/list", on).unwrap();
        assert_eq!(ids(&page, |turn| &turn["id"]), [2, 1, 0].map(turn_id));
        assert_eq!(
            (&page["data"][0]["items"], &page["nextCursor"]),
            (&json!([]), &Value::Null)
        );

        let of = |cursor: &Value| json!({ "turnId": turn_id(1), "limit": 2, "cursor": cursor });
        let page = ask("thread/items/list", of(&Value::Null)).unwrap();
        let page = ask("thread/items/list", of(&page["nextCursor"])).unwrap();
        assert_eq!(ids(&page, |entry| &entry["item"]["id"]), ["b"]);
        assert_eq!(page["nextCursor"], Value::Null);
        ask("thread/items/list", of(&json!("{}"))).unwrap_err();
        assert!(turns.answer("thread/list", &json!({})).is_none());
    }
}
