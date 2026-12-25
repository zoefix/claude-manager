//! A command while it runs: where, and what a message of the server's says to tell it by.

use cm_chat_proto::Timestamp;
use cm_chat_proto::limits::{MAX_TOOL_STRING_BYTES, cut_bytes};
use serde_json::Value;

use crate::codex::wire::{millis, text};

/// Room for what a command holds beside its texts.
const RECORD_ROOM: usize = 64;

/// Where a command runs, as the server's `thread/backgroundTerminals/*` name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) thread: String,
    /// Empty for one found among those that run, whose turn the server does not tell.
    pub(crate) turn: String,
    /// The official item's id.
    pub(crate) item: String,
    /// The server's id for the process, once it told.
    pub(crate) process: Option<String>,
}

impl Place {
    pub(super) fn learn(&mut self, process: Option<&str>) {
        if self.process.is_none() {
            self.process = process.map(str::to_owned);
        }
    }

    /// Whether `process` is known to be another one: a model that counts its calls anew every
    /// turn gives several commands the same id.
    pub(super) fn is_not(&self, process: Option<&str>) -> bool {
        let both = self.process.as_deref().zip(process);
        both.is_some_and(|(own, other)| own != other)
    }
}

/// What a message says of a command beside its turn and its id.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Told<'a> {
    pub(super) thread: Option<&'a str>,
    pub(super) process: Option<&'a str>,
    pub(super) started_at: Option<Timestamp>,
}

impl<'a> Told<'a> {
    pub(super) fn by(item: &'a Value) -> Self {
        Self {
            thread: None,
            process: name(item, "processId"),
            started_at: millis(item, "startedAtMs"),
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Command {
    pub(super) place: Place,
    /// The id of its row in the conversation, and of its task.
    pub(super) id: String,
    /// What the model asked for.
    pub(super) line: String,
    /// When it was found, for one found among those that run.
    pub(super) started_at: Option<Timestamp>,
    /// The end of what it wrote, until its task has that.
    pub(super) tail: String,
    pub(super) is_task: bool,
    pub(super) is_stopping: bool,
}

impl Command {
    pub(super) fn new(place: Place, id: String, line: &str, started_at: Option<Timestamp>) -> Self {
        Self {
            place,
            id,
            line: cut_bytes(line, MAX_TOOL_STRING_BYTES).to_owned(),
            started_at,
            tail: String::new(),
            is_task: false,
            is_stopping: false,
        }
    }

    pub(super) fn is(&self, turn: &str, item: &str) -> bool {
        self.place.turn == turn && self.place.item == item
    }

    /// Whether this one, found without its turn, is the command `told` of.
    pub(super) fn may_be(&self, item: &str, told: &Told<'_>) -> bool {
        let place = &self.place;
        let is_there = told.thread.is_none_or(|thread| thread == place.thread);
        let is_same = if place.process.is_some() && told.process.is_some() {
            !place.is_not(told.process)
        } else {
            // It ran when it was found: one that began later is another.
            told.started_at <= self.started_at
        };
        place.turn.is_empty() && place.item == item && is_there && is_same
    }

    /// What it takes in memory, about.
    pub(super) fn bytes(&self) -> usize {
        let Place {
            thread,
            turn,
            item,
            process,
        } = &self.place;
        let place = thread.len() + turn.len() + item.len();
        let process = process.as_ref().map_or(0, String::len);
        RECORD_ROOM + place + process + self.id.len() + self.line.len() + self.tail.len()
    }
}

/// The text under `key`, unless it is empty.
pub(super) fn name<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    text(value, key).filter(|name| !name.is_empty())
}
