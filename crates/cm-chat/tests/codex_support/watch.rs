//! What holds for every Codex conversation, whatever a test is about: looked at all along.

use std::collections::{BTreeMap, BTreeSet};

use cm_chat_proto::ChatEvent;
use serde_json::Value;

/// Each of them says who decides, or the server could let its own reviewer do it.
const DECIDED: [&str; 5] = [
    "thread/start",
    "thread/resume",
    "thread/fork",
    "thread/settings/update",
    "turn/start",
];

#[derive(Debug, Default)]
pub struct Watch {
    prefix: String,
    last_event: u64,
    asked: BTreeSet<String>,
    /// What the server asked on this connection, and how often it may still be answered.
    questions: BTreeMap<String, u32>,
}

impl Watch {
    pub fn new(prefix: &str) -> Self {
        Self {
            prefix: format!("{prefix}-"),
            ..Self::default()
        }
    }

    pub fn event(&mut self, event: &ChatEvent) {
        self.last_event += 1;
        assert_eq!(event.seq, self.last_event, "an event is missing: {event:?}");
    }

    /// A line the engine hears.
    pub fn heard(&mut self, line: &Value) {
        if line["method"].is_string() && !line["id"].is_null() {
            *self.questions.entry(line["id"].to_string()).or_default() += 1;
        }
    }

    /// A line the engine sends.
    pub fn sent(&mut self, line: &Value) {
        if line["type"].is_string() {
            return;
        }
        let Some(method) = line["method"].as_str() else {
            let left = self.questions.get_mut(&line["id"].to_string());
            let left = left.unwrap_or_else(|| panic!("nobody asked for this answer: {line}"));
            assert!(*left > 0, "answered once more: {line}");
            *left -= 1;
            return;
        };
        let id = line["id"].as_str().unwrap_or_default();
        assert!(id.starts_with(&self.prefix), "not an id of ours: {line}");
        assert!(self.asked.insert(id.to_owned()), "an id again: {line}");
        if DECIDED.contains(&method) {
            assert_eq!(line["params"]["approvalsReviewer"], "user", "{line}");
        }
    }

    /// Another connection: the server asks anew what is still open.
    pub fn reconnected(&mut self) {
        self.questions.clear();
    }
}
