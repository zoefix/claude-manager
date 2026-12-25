//! Official items as rows of the conversation: the one translation behind what is heard live and
//! what history gives.

mod call;
mod command;
mod cut;
mod files;
mod mcp;
mod other;
mod said;
mod session;
#[cfg(test)]
mod tests;

use std::borrow::Cow;

use cm_chat_proto::{ItemBody, Timestamp};
use serde_json::Value;

pub(crate) use self::command::MAX_STDOUT_CHARS;
pub(crate) use self::other::starts_subagent;
pub(crate) use self::said::{mark_relayed, question_lines, told_by};
pub use self::said::{recorded_picture, typed_in};
pub use self::session::{SESSIONS_SERVER, START_OUTCOME, START_SESSION, ToolCaller};
use super::wire::{millis, text};
use crate::conversation::tools::QUIET_TOOLS;

/// Ids shorter than this are the model's own count of its calls, which begins anew every turn.
const MIN_UNIQUE_CHARS: usize = 16;
/// The longest id a row takes as it is: with a file's number behind it, it stays within 200.
const MAX_ID_CHARS: usize = 190;
/// What a longer one keeps of its start and of its end.
const ID_END_CHARS: usize = 80;

/// Where an item stands, as far as its rows turn on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Place<'a> {
    pub(crate) turn: &'a str,
    /// The message that opened its turn: going back names that turn.
    pub(crate) is_opening: bool,
    /// Its turn is over: nothing is being said any more, and a command still running goes on
    /// without the turn.
    pub(crate) is_over: bool,
    /// Its turn is a review: the message in it is what the reviewer was told.
    pub(crate) is_review: bool,
}

/// One row, the same whether it was heard live or read from history.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Row {
    pub(crate) id: String,
    /// When it began, as the server says.
    pub(crate) at: Option<Timestamp>,
    pub(crate) body: ItemBody,
    /// The whole text when `body` holds only its start (`chat.itemText`).
    pub(crate) full: Option<String>,
    /// The official turn a person's message opened.
    pub(crate) reference: Option<String>,
}

/// An official item on its way to a row.
struct Official<'a> {
    item: &'a Value,
    /// The row's id.
    id: String,
    place: Place<'a>,
}

impl Official<'_> {
    fn text(&self, key: &str) -> &str {
        text(self.item, key).unwrap_or_default()
    }

    fn began(&self) -> Option<Timestamp> {
        millis(self.item, "startedAtMs").or_else(|| self.ended())
    }

    fn ended(&self) -> Option<Timestamp> {
        millis(self.item, "completedAtMs")
    }

    fn row(&self, body: ItemBody) -> Row {
        Row {
            id: self.id.clone(),
            at: self.began(),
            body,
            full: None,
            reference: None,
        }
    }
}

/// The id of the row (the first, of a change to several files) of an official item.
pub(crate) fn row_id(item: &str, turn: &str) -> String {
    let id = if item.chars().count() < MIN_UNIQUE_CHARS {
        format!("{item}@{turn}")
    } else {
        item.to_owned()
    };
    // Viewers name several rows in one line, a space between them.
    let is_plain = |c: char| !c.is_control() && !c.is_whitespace();
    if id.chars().count() <= MAX_ID_CHARS && id.chars().all(is_plain) {
        return id;
    }
    let plain: Vec<char> = id.chars().filter(|c| is_plain(*c)).collect();
    let tail = plain.len().saturating_sub(ID_END_CHARS).max(ID_END_CHARS);
    let head: String = plain.iter().take(ID_END_CHARS).collect();
    let tail: String = plain.iter().skip(tail).collect();
    format!("{head}~{:016x}~{tail}", digest(&id))
}

/// Whether `row` is of the item whose first row is `first`.
pub(crate) fn is_row_of(row: &str, first: &str) -> bool {
    let place = row.strip_prefix(first);
    place.is_some_and(|place| place.is_empty() || place.starts_with('#'))
}

/// FNV-1a: the same number for the same text, whichever version of the app asks.
fn digest(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The rows of an official item as it stands; none for one that shows nothing (yet).
pub(crate) fn rows_of(item: &Value, place: Place<'_>) -> Vec<Row> {
    let id = text(item, "id").filter(|id| !id.is_empty());
    let Some((kind, id)) = text(item, "type").zip(id) else {
        return Vec::new();
    };
    let id = row_id(id, place.turn);
    // A change to files tells by itself what is missing of it.
    let item = match kind {
        "fileChange" => Cow::Borrowed(item),
        _ => cut::marked(item),
    };
    let item = &Official {
        item: &item,
        id,
        place,
    };
    let row = match kind {
        "userMessage" => said::message(item),
        "agentMessage" | "plan" => said::reply(item),
        "reasoning" => said::thoughts(item),
        "commandExecution" => Some(command::row(item)),
        "fileChange" => return files::rows(item),
        "mcpToolCall" if session::is_start(item.item) => Some(session::card(item)),
        "mcpToolCall" => Some(mcp::row(item)),
        "webSearch" => Some(other::search(item)),
        "imageView" => Some(other::picture(item)),
        "collabAgentToolCall" | "subAgentActivity" => other::agent(item),
        "contextCompaction" => other::compacted(item),
        // What a review found comes again as a reply, word for word.
        "enteredReviewMode" | "exitedReviewMode" => None,
        _ => Some(other::unknown(item, kind)),
    };
    row.into_iter().collect()
}

/// The group a call joins: that of the calls just before it, thinking between them. `before` is
/// what stands before it, the newest first.
pub(crate) fn group_for<'a>(before: impl Iterator<Item = &'a ItemBody>, call: &str) -> String {
    for body in before {
        match body {
            ItemBody::Thinking { .. } => {}
            ItemBody::Tool(tool) if QUIET_TOOLS.contains(&tool.name.as_str()) => {}
            ItemBody::Tool(tool) => return tool.group.clone(),
            _ => break,
        }
    }
    call.to_owned()
}
