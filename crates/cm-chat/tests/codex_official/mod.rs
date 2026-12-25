#![allow(dead_code)]
//! The official server's side of reading one conversation's history, as it was seen to answer: the
//! newest turn first, cursors that only it reads, and no line longer than the relay passes on.

pub mod reading;
pub mod turns;

use cm_chat::codex::hand_down_cuts;
use serde_json::{Value, json};

pub const THREAD: &str = "01a00000-0000-7000-8000-00000000000a";
/// The most turns or items it lists at once.
const LISTED: usize = 100;
/// The longest line the relay passes on, and what it leaves of a long text at first: its start
/// and its end.
const LINE: usize = 1024 * 1024;
const KEPT: (usize, usize) = (128 * 1024, 64 * 1024);
const LEAST_KEPT_START: usize = 256;

pub struct Server {
    /// Oldest first, each with its items.
    pub turns: Vec<Value>,
    /// It has no index of the conversation, which nobody has opened yet: its pages are empty.
    pub is_unknown: bool,
    /// An older one, which gives the items of a turn only with the turn.
    pub is_old: bool,
    /// What was asked of it, in order.
    pub asked: Vec<(String, Value)>,
}

impl Server {
    pub fn new(turns: Vec<Value>) -> Self {
        Self {
            turns,
            is_unknown: false,
            is_old: false,
            asked: Vec::new(),
        }
    }

    pub fn answer(&mut self, method: &str, params: Value) -> Result<Value, String> {
        assert_eq!(params["threadId"], THREAD, "{method}");
        self.asked.push((method.to_owned(), params.clone()));
        let result = match method {
            "thread/turns/list" => self.turns_of(&params)?,
            "thread/items/list" if !self.is_old => self.items_of(&params)?,
            "thread/resume" => {
                assert_eq!(params["approvalsReviewer"], "user");
                self.is_unknown = false;
                json!({ "thread": { "id": THREAD } })
            }
            "thread/unsubscribe" => json!({ "status": "unsubscribed" }),
            _ => return Err(format!("Invalid request: unknown variant `{method}`")),
        };
        let mut line = shorten(json!({ "id": "a1", "result": result }));
        hand_down_cuts(&mut line);
        Ok(line["result"].take())
    }

    /// How often it was asked for `method`.
    pub fn count(&self, method: &str) -> usize {
        self.asked
            .iter()
            .filter(|(asked, _)| asked == method)
            .count()
    }

    fn turns_of(&self, params: &Value) -> Result<Value, String> {
        let end = match params.get("cursor") {
            None => self.turns.len(),
            Some(cursor) => place_in(cursor, "turnsBefore")?,
        };
        let end = if self.is_unknown { 0 } else { end };
        let start = end.saturating_sub(limit_of(params));
        let has_items = params["itemsView"] == "full";
        let page = self.turns[start..end].iter().rev().map(|turn| {
            let mut turn = turn.clone();
            if !has_items {
                turn["items"] = json!([]);
                turn["itemsView"] = json!("notLoaded");
            }
            turn
        });
        Ok(json!({
            "data": page.collect::<Vec<_>>(),
            "nextCursor": (start > 0).then(|| json!({ "turnsBefore": start }).to_string()),
            "backwardsCursor": null,
        }))
    }

    fn items_of(&self, params: &Value) -> Result<Value, String> {
        let turn = self
            .turns
            .iter()
            .find(|turn| turn["id"] == params["turnId"]);
        let items = turn.and_then(|turn| turn["items"].as_array());
        let items = items.map_or(&[][..], Vec::as_slice);
        let start = match params.get("cursor") {
            None | Some(Value::Null) => 0,
            Some(cursor) => place_in(cursor, "itemsFrom")?,
        };
        let end = items.len().min(start + limit_of(params));
        let entry = |item: &Value| json!({ "turnId": params["turnId"], "item": item });
        Ok(json!({
            "data": items[start..end].iter().map(entry).collect::<Vec<_>>(),
            "nextCursor": (end < items.len()).then(|| json!({ "itemsFrom": end }).to_string()),
        }))
    }
}

fn limit_of(params: &Value) -> usize {
    let limit = params["limit"].as_u64().expect("a limit");
    assert!(limit > 0, "a page of nothing");
    LISTED.min(usize::try_from(limit).expect("a small number"))
}

fn place_in(cursor: &Value, kind: &str) -> Result<usize, String> {
    let inside = cursor
        .as_str()
        .and_then(|cursor| serde_json::from_str::<Value>(cursor).ok());
    let place = inside.as_ref().and_then(|inside| inside[kind].as_u64());
    let place = place.and_then(|place| usize::try_from(place).ok());
    place.ok_or_else(|| format!("invalid cursor: {cursor}"))
}

/// As the relay passes it on (`outbox.py`): cut to a line, which says where.
fn shorten(line: Value) -> Value {
    if line.to_string().len() <= LINE {
        return line;
    }
    let (mut start, mut end) = KEPT;
    while start >= LEAST_KEPT_START {
        let kept = cut(&line, start, end, None);
        if kept.to_string().len() <= LINE {
            return kept;
        }
        (start, end) = (start / 2, end / 2);
    }
    let lists = [2000, 500, 100, 20, 4].into_iter();
    let mut kept = lists.map(|most| cut(&line, LEAST_KEPT_START, LEAST_KEPT_START / 2, Some(most)));
    kept.find(|kept| kept.to_string().len() <= LINE)
        .expect("a line that fits")
}

fn cut(line: &Value, start: usize, end: usize, most: Option<usize>) -> Value {
    let mut cuts = Vec::new();
    let mut kept = shorter(line, "", (start, end, most), &mut cuts);
    kept["_cut"] = json!(cuts);
    kept
}

fn shorter(
    value: &Value,
    at: &str,
    kept: (usize, usize, Option<usize>),
    cuts: &mut Vec<Value>,
) -> Value {
    let (start, end, most) = kept;
    match value {
        Value::String(text) => {
            let chars: Vec<char> = text.chars().collect();
            if chars.len() <= start + end {
                return value.clone();
            }
            cuts.push(json!({ "at": at, "total": chars.len() }));
            let parts = chars[..start].iter().chain(&chars[chars.len() - end..]);
            json!(parts.collect::<String>())
        }
        Value::Array(entries) => {
            let mut entries: Vec<&Value> = entries.iter().collect();
            if let Some(most) = most.filter(|most| entries.len() > *most) {
                cuts.push(json!({ "at": at, "total": entries.len() }));
                entries.drain(most / 4..entries.len() - (most - most / 4));
            }
            let entries = entries.into_iter().enumerate();
            let entries =
                entries.map(|(n, entry)| shorter(entry, &format!("{at}/{n}"), kept, cuts));
            Value::Array(entries.collect())
        }
        Value::Object(fields) => {
            let fields = fields.iter().map(|(name, field)| {
                (
                    name.clone(),
                    shorter(field, &format!("{at}/{name}"), kept, cuts),
                )
            });
            Value::Object(fields.collect())
        }
        _ => value.clone(),
    }
}
