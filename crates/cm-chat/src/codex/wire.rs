//! The relay's lines as the engine reads them: the official server's messages, one JSON object a
//! line, and the relay's own, which have a top-level `type`.

use cm_chat_proto::Timestamp;
use serde_json::{Map, Value, json};

/// The relay's note of what it cut out of a line that was too long: `[{at, total}]`, `at` a JSON
/// Pointer from the line, `total` the characters of a text or the entries of a list.
const CUT: &str = "_cut";

/// What one line of the relay says.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Message<'a> {
    /// What became of a request of a client's.
    Answer {
        id: &'a Value,
        outcome: Result<&'a Value, &'a Value>,
    },
    Request {
        id: &'a Value,
        method: &'a str,
        params: &'a Value,
    },
    Note {
        method: &'a str,
        params: &'a Value,
    },
    /// The relay's own.
    Relay {
        kind: &'a str,
        line: &'a Value,
    },
}

/// What `line` says; none for one that is no message.
pub(crate) fn read(line: &Value) -> Option<Message<'_>> {
    if let Some(kind) = text(line, "type") {
        return Some(Message::Relay { kind, line });
    }
    let id = line.get("id").filter(|id| !id.is_null());
    let params = line.get("params").unwrap_or(&Value::Null);
    match (text(line, "method"), id) {
        (Some(method), Some(id)) => Some(Message::Request { id, method, params }),
        (Some(method), None) => Some(Message::Note { method, params }),
        (None, Some(id)) => {
            let error = line.get("error").filter(|error| !error.is_null());
            let result = line.get("result").unwrap_or(&Value::Null);
            Some(Message::Answer {
                id,
                outcome: error.map_or(Ok(result), Err),
            })
        }
        (None, None) => None,
    }
}

pub(crate) fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key)?.as_str()
}

/// The entries of a list; none of anything else.
pub(crate) fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// The words of a person's message that has nothing else in it.
pub(crate) fn only_words(message: &Value) -> Option<&str> {
    let [only] = list(message, "content") else {
        return None;
    };
    let is_typed =
        text(message, "type") == Some("userMessage") && text(only, "type") == Some("text");
    text(only, "text").filter(|_| is_typed)
}

/// A time in milliseconds, as items have them.
pub(crate) fn millis(value: &Value, key: &str) -> Option<Timestamp> {
    Timestamp::from_millisecond(value.get(key)?.as_i64()?).ok()
}

/// A time in seconds, as turns and limits have them.
pub(crate) fn seconds(value: &Value, key: &str) -> Option<Timestamp> {
    Timestamp::from_second(value.get(key)?.as_i64()?).ok()
}

/// Hands each note of what the relay cut down to the item it was cut from, one of a turn's items
/// themselves to the turn, and any other to the message's `params` or `result`; its `at` is a
/// pointer from there, as [`cut_total`] reads it.
pub fn hand_down_cuts(line: &mut Value) {
    let Some(Value::Array(cuts)) = line.as_object_mut().and_then(|line| line.remove(CUT)) else {
        return;
    };
    for cut in &cuts {
        let Some((at, total)) = text(cut, "at").zip(cut.get("total")) else {
            continue;
        };
        let holder = holder_of(at);
        let note = json!({ "at": &at[holder..], "total": total });
        if let Some(Value::Object(fields)) = line.pointer_mut(&at[..holder]) {
            note_cut(fields, note);
        }
    }
}

fn note_cut(fields: &mut Map<String, Value>, note: Value) {
    match fields.get_mut(CUT) {
        Some(Value::Array(notes)) => notes.push(note),
        _ => {
            fields.insert(CUT.to_owned(), Value::Array(vec![note]));
        }
    }
}

/// Puts `field` of `from` in the place of the one `to` has, with what the relay cut from it.
pub(crate) fn take_over(to: &mut Value, from: &Value, field: &str) {
    let Some((fields, value)) = to.as_object_mut().zip(from.get(field)) else {
        return;
    };
    fields.insert(field.to_owned(), value.clone());
    let is_of_it = |note: &&Value| {
        let way = text(note, "at").and_then(|at| at.strip_prefix('/'));
        way.and_then(|way| way.split('/').next()) == Some(field)
    };
    let before = fields.remove(CUT).unwrap_or_default();
    let before = before.as_array().map_or(&[][..], Vec::as_slice);
    let notes = before.iter().filter(|note| !is_of_it(note));
    for note in notes.chain(list(from, CUT).iter().filter(is_of_it)) {
        note_cut(fields, note.clone());
    }
}

/// How much of `at` leads to the item it goes through or the turn whose items it is, else to the
/// message's body. What a tool was given may look like an item, so only the places where the
/// server puts one count.
fn holder_of(at: &str) -> usize {
    let has_turns = !at.starts_with("/params/") || at.starts_with("/params/turn/");
    // A page of items has each beside its turn's id.
    let is_page = at.starts_with("/result/data/");
    let mut end = 0;
    let mut body = at.len();
    let mut is_after_items = false;
    for (depth, part) in at.split('/').enumerate().skip(1) {
        let turn = end;
        end += 1 + part.len();
        let is_item = part == "item" && (depth == 2 || (depth == 4 && is_page));
        if depth == 1 {
            body = end;
        } else if is_after_items || is_item {
            return end;
        }
        is_after_items = has_turns && part == "items";
        if is_after_items && end == at.len() {
            return turn;
        }
    }
    body
}

pub(crate) fn is_cut(value: &Value) -> bool {
    !list(value, CUT).is_empty()
}

/// How long the text at `at`, a pointer from `value`, was before the relay cut it.
pub(crate) fn cut_total(value: &Value, at: &str) -> Option<u64> {
    list(value, CUT)
        .iter()
        .find(|cut| text(cut, "at") == Some(at))?
        .get("total")?
        .as_u64()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_the_four_kinds_of_line_apart() {
        let answer = json!({ "id": "a1", "result": {} });
        assert!(matches!(
            read(&answer),
            Some(Message::Answer { outcome: Ok(_), .. })
        ));
        let refusal = json!({ "id": 3, "error": { "code": -32600, "message": "no" } });
        assert!(matches!(
            read(&refusal),
            Some(Message::Answer {
                outcome: Err(_),
                ..
            })
        ));
        let request = json!({ "id": 0, "method": "item/fileChange/requestApproval", "params": {} });
        assert!(matches!(read(&request), Some(Message::Request { .. })));
        let note = json!({ "method": "turn/started", "params": { "threadId": "t" } });
        assert!(matches!(
            read(&note),
            Some(Message::Note {
                method: "turn/started",
                ..
            })
        ));
        let ready = json!({ "type": "ready", "version": "0.180.0" });
        assert!(matches!(
            read(&ready),
            Some(Message::Relay { kind: "ready", .. })
        ));
        for odd in [json!({}), json!([1]), json!("text"), Value::Null] {
            assert!(read(&odd).is_none(), "{odd}");
        }
    }

    #[test]
    fn hands_what_was_cut_to_the_item_it_was_cut_from() {
        let mut line = json!({
            "method": "item/completed",
            "params": {
                "item": { "type": "commandExecution", "id": "c", "aggregatedOutput": "ab" },
                "threadId": "t",
            },
            "_cut": [{ "at": "/params/item/aggregatedOutput", "total": 900 }],
        });
        hand_down_cuts(&mut line);
        assert!(line.get("_cut").is_none());
        let item = &line["params"]["item"];
        assert_eq!(cut_total(item, "/aggregatedOutput"), Some(900));
        assert_eq!(cut_total(item, "/command"), None);
    }

    #[test]
    fn what_takes_the_place_of_a_field_brings_what_was_cut_from_it() {
        let cut = |at: &str, total: u32| json!({ "at": at, "total": total });
        let mut item = json!({
            "changes": "old",
            "note": "ab",
            "_cut": [cut("/changes/0/diff", 700), cut("/note", 80)],
        });
        let told = json!({
            "changes": "new",
            "changesBefore": "",
            "_cut": [cut("/changes/1/diff", 900), cut("/changesBefore", 5)],
        });
        take_over(&mut item, &told, "changes");
        assert_eq!(
            item,
            json!({
                "changes": "new",
                "note": "ab",
                "_cut": [cut("/note", 80), cut("/changes/1/diff", 900)],
            })
        );
        take_over(&mut item, &json!({ "changes": "whole" }), "changes");
        assert_eq!(cut_total(&item, "/changes/1/diff"), None);
        assert_eq!(cut_total(&item, "/note"), Some(80));
        let before = item.clone();
        take_over(&mut item, &json!({ "other": 1 }), "changes");
        assert_eq!(item, before);
    }

    #[test]
    fn hands_what_was_cut_from_no_item_to_the_messages_body() {
        let mut line = json!({
            "id": 7,
            "method": "item/commandExecution/requestApproval",
            "params": { "command": "ab", "itemId": "c" },
            "_cut": [
                { "at": "/params/command", "total": 900 },
                { "at": "/params/commandActions", "total": 5000 },
                { "at": "odd" },
                { "at": "odd", "total": 1 },
            ],
        });
        hand_down_cuts(&mut line);
        assert_eq!(cut_total(&line["params"], "/command"), Some(900));
        assert_eq!(cut_total(&line["params"], "/commandActions"), Some(5000));
    }

    #[test]
    fn what_a_tool_was_given_is_no_item() {
        let mut line = json!({
            "id": 8,
            "method": "mcpServer/elicitation/request",
            "params": { "_meta": { "tool_params": { "items": [{ "type": "note", "body": "ab" }] } } },
            "_cut": [{ "at": "/params/_meta/tool_params/items/0/body", "total": 900 }],
        });
        hand_down_cuts(&mut line);
        let total = cut_total(&line["params"], "/_meta/tool_params/items/0/body");
        assert_eq!(total, Some(900));
        let mut line = json!({
            "method": "item/completed",
            "params": { "item": {
                "type": "mcpToolCall",
                "id": "m",
                "arguments": { "items": [{ "type": "note", "id": "n", "body": "ab" }] },
            } },
            "_cut": [{ "at": "/params/item/arguments/items/0/body", "total": 900 }],
        });
        hand_down_cuts(&mut line);
        let total = cut_total(&line["params"]["item"], "/arguments/items/0/body");
        assert_eq!(total, Some(900));
    }

    #[test]
    fn finds_the_item_inside_a_page_of_turns() {
        let mut line = json!({
            "id": "a2",
            "result": { "initialTurnsPage": { "data": [{
                "id": "turn",
                "items": [{ "type": "fileChange", "id": "f", "changes": [{ "diff": "ab" }] }],
            }] } },
            "_cut": [{
                "at": "/result/initialTurnsPage/data/0/items/0/changes/0/diff",
                "total": 400,
            }],
        });
        hand_down_cuts(&mut line);
        let item = &line["result"]["initialTurnsPage"]["data"][0]["items"][0];
        assert_eq!(cut_total(item, "/changes/0/diff"), Some(400));
    }

    #[test]
    fn finds_the_item_inside_a_page_of_items() {
        let entry = json!({
            "turnId": "turn",
            "item": { "type": "mcpToolCall", "id": "m", "arguments": { "item": { "body": "ab" } } },
        });
        let mut line = json!({
            "id": "a2",
            "result": { "data": [entry, entry] },
            "_cut": [
                { "at": "/result/data/1/item/arguments/item/body", "total": 400 },
                { "at": "/result/data", "total": 4000 },
            ],
        });
        hand_down_cuts(&mut line);
        let result = &line["result"];
        let total = cut_total(&result["data"][1]["item"], "/arguments/item/body");
        assert_eq!(total, Some(400));
        assert!(!is_cut(&result["data"][0]["item"]));
        assert_eq!(cut_total(result, "/data"), Some(4000));
    }

    #[test]
    fn a_turn_knows_that_some_of_its_items_are_missing() {
        let turn = json!({ "id": "turn", "items": [] });
        let mut line = json!({
            "id": "a2",
            "result": { "data": [turn, turn] },
            "_cut": [{ "at": "/result/data/1/items", "total": 4000 }],
        });
        hand_down_cuts(&mut line);
        let turns = &line["result"]["data"];
        assert!(!is_cut(&line["result"]) && !is_cut(&turns[0]));
        assert_eq!(cut_total(&turns[1], "/items"), Some(4000));

        let mut line = json!({
            "method": "turn/completed",
            "params": { "threadId": "t", "turn": turn },
            "_cut": [{ "at": "/params/turn/items", "total": 4000 }],
        });
        hand_down_cuts(&mut line);
        assert!(is_cut(&line["params"]["turn"]));
    }
}
