//! One turn of a conversation as the server keeps it.

use serde_json::{Map, Value, json};

/// What a turn says of itself besides its items.
const TOLD: [&str; 6] = [
    "rootTurnId",
    "status",
    "error",
    "startedAt",
    "completedAt",
    "durationMs",
];

#[derive(Debug, Clone)]
pub struct Turn {
    pub id: String,
    /// The items that ended, in that order, and those that did not.
    pub over: Vec<Value>,
    pub open: Vec<Value>,
    /// Those it was heard to have, and the server's own history does not.
    pub(super) left_out: Vec<Value>,
    told: Map<String, Value>,
    /// The connection whose pieces of text count: every connection hears each of them.
    pub(super) teller: String,
    /// The recording knows nothing of it.
    pub(super) is_own: bool,
}

impl Turn {
    pub(super) fn new(id: &str, teller: &str) -> Self {
        let mut told = Map::new();
        for name in TOLD {
            told.insert(name.to_owned(), Value::Null);
        }
        told.insert("rootTurnId".to_owned(), json!(id));
        told.insert("status".to_owned(), json!("inProgress"));
        Self {
            id: id.to_owned(),
            over: Vec::new(),
            open: Vec::new(),
            left_out: Vec::new(),
            told,
            teller: teller.to_owned(),
            is_own: false,
        }
    }

    pub fn is_running(&self) -> bool {
        self.told["status"] == "inProgress"
    }

    pub fn has_item(&self, is_it: impl Fn(&Value) -> bool) -> bool {
        self.over.iter().chain(&self.open).any(is_it)
    }

    /// The turn it is a part of: a review runs inside another.
    pub fn root(&self) -> &str {
        self.told["rootTurnId"].as_str().unwrap_or(&self.id)
    }

    pub fn set_status(&mut self, status: &str) {
        self.told.insert("status".to_owned(), json!(status));
    }

    /// The turn as the server tells it. What has not ended is in it only while the turn runs,
    /// and only for whoever takes the conversation up; but what a person said it has at once.
    pub fn tell(&self, is_with_open: bool) -> Value {
        let is_with_open = is_with_open && self.is_running();
        let is_told = |item: &&Value| is_with_open || item["type"] == "userMessage";
        let open = self.open.iter().filter(is_told);
        let items: Vec<Value> = self.over.iter().chain(open).cloned().collect();
        let mut turn = json!({
            "id": self.id,
            "clientTurnId": null,
            "items": items,
            "itemsView": "full",
        });
        for (name, value) in &self.told {
            turn[name] = value.clone();
        }
        turn
    }

    pub(super) fn hear(&mut self, turn: &Value) {
        for (name, value) in &mut self.told {
            if let Some(told) = turn.get(name) {
                *value = told.clone();
            }
        }
    }

    /// One read at the very moment it ends may be called interrupted though it went through.
    pub(super) fn believe(&mut self, turn: &Value, link: &str, is_with_open: bool) {
        if self.told["status"] != "completed" || turn["status"] != "interrupted" {
            self.hear(turn);
        }
        let items = turn["items"].as_array().into_iter().flatten().cloned();
        let (over, open): (Vec<Value>, Vec<Value>) =
            items.partition(|item| !item["completedAtMs"].is_null());
        let mut heard = std::mem::replace(&mut self.over, over);
        heard.append(&mut self.left_out);
        heard.retain(|item| self.over.iter().all(|other| other["id"] != item["id"]));
        self.left_out = heard;
        if is_with_open && self.is_running() {
            self.open = open;
            self.teller = link.to_owned();
        } else {
            let over = &self.over;
            self.open
                .retain(|item| over.iter().all(|other| other["id"] != item["id"]));
        }
    }

    pub(super) fn hear_item(&mut self, item: &Value, is_over: bool, is_told_here: bool) {
        let time = if is_over {
            "completedAtMs"
        } else {
            "startedAtMs"
        };
        let is_same = |other: &Value| other["id"] == item["id"] && other[time] == item[time];
        if !is_over && self.over.iter().any(is_same) {
            return;
        }
        let known = if is_over {
            &mut self.over
        } else {
            &mut self.open
        };
        if let Some(known) = known.iter_mut().find(|other| is_same(other)) {
            // The relay cuts what another connection was told whole.
            if is_told_here {
                known.clone_from(item);
            }
            return;
        }
        self.open.retain(|other| other["id"] != item["id"]);
        let place = if is_over {
            &mut self.over
        } else {
            &mut self.open
        };
        place.push(item.clone());
    }

    pub(super) fn hear_piece(&mut self, params: &Value) {
        let Some(piece) = params["delta"].as_str() else {
            return;
        };
        let mut open = self.open.iter_mut();
        let Some(item) = open.find(|item| item["id"] == params["itemId"]) else {
            return;
        };
        let place = match item.get_mut("summary").and_then(Value::as_array_mut) {
            Some(summary) => {
                let at = params["summaryIndex"].as_u64().unwrap_or(0) as usize;
                if summary.len() <= at {
                    summary.resize(at + 1, json!(""));
                }
                &mut summary[at]
            }
            None => &mut item["text"],
        };
        let text = place.as_str().unwrap_or_default();
        *place = json!(format!("{text}{piece}"));
    }
}
