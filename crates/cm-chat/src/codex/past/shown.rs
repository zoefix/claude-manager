//! The turns of a conversation's past as viewers get them: what is read of the official server,
//! and what the daemon keeps for when there is no server to ask.

use std::collections::{BTreeMap, HashSet};

use cm_chat_proto::limits::cut_chars;
use cm_chat_proto::{ChatItem, ItemBody, Timestamp, ToolDetail};
use serde::{Deserialize, Serialize};

use super::PastTurn;
use crate::codex::notices::fallback_of;
use crate::codex::rows::{MAX_STDOUT_CHARS, Row};
use crate::conversation::fit::fit;

/// What a command printed is kept in two places while it is shorter: to say that it is not takes
/// as much.
const MIN_PACKED_BYTES: usize = 256;

/// One turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShownTurn {
    /// The official turns it is, the one its items come under first: a review's two are one here.
    pub ids: Vec<String>,
    /// It still ran when it was read: no end closes it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_running: bool,
    /// It has no end of its own: the server ended while it ran, or it runs in a program that the
    /// server does not know of, and has more to it once that is done.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_broken_off: bool,
    /// Oldest first, `order` counting from 0. None of one that shows nothing.
    pub items: Vec<ChatItem>,
    /// The whole texts of the items that hold only a part of theirs, by the items' ids.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub texts: BTreeMap<String, String>,
    /// The commands whose details are without what those printed ([`Self::pack`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub packed: Vec<String>,
}

impl ShownTurn {
    pub(super) fn is(&self, turn: &str) -> bool {
        self.ids.iter().any(|id| id == turn)
    }

    /// Item `item` of it, with its whole text where the item holds only a part of that.
    pub(super) fn find(&self, item: &str) -> Option<(&ChatItem, Option<&str>)> {
        let found = self.items.iter().find(|one| one.id == item)?;
        Some((found, self.texts.get(item).map(String::as_str)))
    }

    /// As it is kept in a file: a long output of a command is there once, not in its detail as
    /// well, and pictures are left out.
    pub fn pack(&mut self) {
        for item in &mut self.items {
            let ItemBody::Tool(call) = &mut item.body else {
                continue;
            };
            let printed = printed(&self.texts, &item.id, call.output.as_deref());
            match &mut call.detail {
                Some(ToolDetail::Bash { stdout, .. })
                    if stdout.len() >= MIN_PACKED_BYTES && stdout.as_str() == printed =>
                {
                    stdout.clear();
                    self.packed.push(item.id.clone());
                }
                Some(ToolDetail::Image { data, .. }) => *data = None,
                _ => {}
            }
        }
    }

    /// As it was before [`Self::pack`], but for the pictures.
    pub fn unpack(&mut self) {
        let packed: HashSet<String> = self.packed.drain(..).collect();
        for item in self
            .items
            .iter_mut()
            .filter(|item| packed.contains(&item.id))
        {
            let ItemBody::Tool(call) = &mut item.body else {
                continue;
            };
            let printed = printed(&self.texts, &item.id, call.output.as_deref());
            if let Some(ToolDetail::Bash { stdout, .. }) = &mut call.detail {
                printed.clone_into(stdout);
            }
        }
    }
}

/// What the detail of call `item` holds of what it printed, by the item's own `output` and the
/// whole `texts`.
fn printed<'a>(
    texts: &'a BTreeMap<String, String>,
    item: &str,
    output: Option<&'a str>,
) -> &'a str {
    let whole = texts.get(item).map(String::as_str).or(output);
    cut_chars(whole.unwrap_or_default(), MAX_STDOUT_CHARS)
}

/// `turns`, oldest first. A row nobody knows the time of has that of the one before it.
pub(super) fn shown(turns: impl Iterator<Item = PastTurn>) -> Vec<ShownTurn> {
    let mut at = Timestamp::UNIX_EPOCH;
    let turns = turns.map(|turn| {
        let mut texts = BTreeMap::new();
        let mut items = Vec::with_capacity(turn.rows.len());
        for (mut row, order) in turn.rows.into_iter().zip(0..) {
            at = row.at.unwrap_or(at);
            if let Some(full) = row.full.take() {
                texts.insert(row.id.clone(), full);
            }
            items.push(item_of(row, order, at));
        }
        ShownTurn {
            ids: turn.ids,
            is_running: turn.is_running,
            is_broken_off: turn.is_broken_off,
            items,
            texts,
            packed: Vec::new(),
        }
    });
    turns.collect()
}

fn item_of(row: Row, order: u64, at: Timestamp) -> ChatItem {
    let mut body = row.body;
    if let ItemBody::User { reference, .. } = &mut body {
        *reference = row.reference;
    }
    let mut item = ChatItem {
        id: row.id,
        order,
        at,
        fallback: fallback_of(&body),
        body,
    };
    fit(&mut item);
    item
}
