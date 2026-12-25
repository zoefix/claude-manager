//! The conversation's timeline as memory keeps it: at most [`KEPT_ITEMS`] items, every card still
//! waiting among them whatever its age, each small enough for one event, and the whole text of
//! those that hold only its start, within a budget.

use std::collections::VecDeque;
use std::hash::RandomState;

use cm_chat_proto::limits::KEPT_ITEMS;
use cm_chat_proto::{CardState, ChatItem, ItemBody, ToolDetail};

use super::fit::fit;
use super::memory::entry_bytes;
use super::print::TextPrint;
use super::text::BlockKind;
use crate::translate::is_starting;
use crate::wire::PermissionRequest;

/// Details are large: only the newest calls keep theirs, and fewer images keep their bytes.
const MAX_DETAILED_TOOLS: usize = 200;
const MAX_IMAGE_DATA: usize = 20;
/// The whole texts kept for `chat.itemText`, newest first.
const MAX_FULL_TEXT_BYTES: usize = 8 * 1024 * 1024;
/// Waiting cards are kept whatever their age, up to this many beyond the bound.
const MAX_EXTRA_CARDS: usize = 100;

#[derive(Debug, Clone)]
pub(crate) struct Entry {
    pub(crate) item: ChatItem,
    /// The whole text when the item holds only its start.
    pub(crate) full: Option<String>,
    /// The bridge's request behind a card.
    pub(crate) request: Option<PermissionRequest>,
    /// A card of the daemon's own (`own_card.rs`).
    pub(crate) is_own: bool,
    /// A person's message's id in the session file.
    pub(crate) reference: Option<String>,
    /// Its whole text was let go to save memory: Claude Code's record still has it.
    pub(crate) is_full_dropped: bool,
    /// For a reply or thinking whose whole text was let go, what knows it again in the record.
    pub(crate) print: Option<TextPrint>,
    /// What it takes in memory, as last counted.
    bytes: usize,
}

impl Entry {
    pub(crate) fn new(item: ChatItem) -> Self {
        Self {
            item,
            full: None,
            request: None,
            is_own: false,
            reference: None,
            is_full_dropped: false,
            print: None,
            bytes: 0,
        }
    }

    pub(crate) fn is_waiting_card(&self) -> bool {
        matches!(&self.item.body, ItemBody::Card(card) if card.state == CardState::Pending)
    }

    /// A start card whose start is being carried out.
    pub(crate) fn is_starting_card(&self) -> bool {
        matches!(&self.item.body, ItemBody::Card(card) if is_starting(card))
    }

    /// Lets its whole text go, a print of it kept for a reply or thinking; the bytes it held.
    fn let_go(&mut self, keys: &RandomState) -> usize {
        let Some(full) = self.full.take() else {
            return 0;
        };
        self.is_full_dropped = true;
        self.print = BlockKind::of(&self.item.body).map(|kind| TextPrint::of(kind, &full, keys));
        full.len()
    }
}

#[derive(Debug, Default)]
pub(crate) struct Items {
    entries: VecDeque<Entry>,
    full_bytes: usize,
    /// What all entries take, whole texts included.
    bytes: usize,
    /// Older items were let go: Claude Code's record holds what came before.
    has_dropped: bool,
    /// The prints' keys, this conversation's own.
    keys: RandomState,
}

impl Items {
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn iter(&self) -> std::collections::vec_deque::Iter<'_, Entry> {
        self.entries.iter()
    }

    pub(crate) fn get(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().rev().find(|entry| entry.item.id == id)
    }

    pub(crate) fn get_mut(&mut self, id: &str) -> Option<&mut Entry> {
        self.entries
            .iter_mut()
            .rev()
            .find(|entry| entry.item.id == id)
    }

    pub(crate) fn contains(&self, id: &str) -> bool {
        self.get(id).is_some()
    }

    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    pub(crate) fn full_bytes(&self) -> usize {
        self.full_bytes
    }

    pub(crate) fn has_dropped(&self) -> bool {
        self.has_dropped
    }

    fn count(&mut self, entry: &mut Entry) {
        entry.bytes = entry_bytes(entry);
        self.bytes += entry.bytes;
    }

    pub(crate) fn push(&mut self, mut entry: Entry) {
        fit(&mut entry.item);
        self.full_bytes += entry.full.as_ref().map_or(0, String::len);
        self.count(&mut entry);
        self.entries.push_back(entry);
        self.trim();
    }

    /// Before everything else, as the row that opens a conversation.
    pub(crate) fn push_front(&mut self, mut entry: Entry) {
        fit(&mut entry.item);
        self.full_bytes += entry.full.as_ref().map_or(0, String::len);
        self.count(&mut entry);
        self.entries.push_front(entry);
        self.trim();
    }

    /// Lets every whole text go; the bytes that freed.
    pub(crate) fn drop_full(&mut self) -> usize {
        let before = self.bytes;
        for entry in &mut self.entries {
            let freed = entry.let_go(&self.keys);
            entry.bytes -= freed;
            self.bytes -= freed;
        }
        self.full_bytes = 0;
        before - self.bytes
    }

    /// The `ref` of the latest person's message before item `id` that has one.
    pub(crate) fn reference_before(&self, id: &str) -> Option<String> {
        let mut latest: Option<&String> = None;
        for entry in &self.entries {
            if entry.item.id == id {
                return latest.cloned();
            }
            latest = entry.reference.as_ref().or(latest);
        }
        None
    }

    /// Changes an item in place, bounding it again; the item as it now stands.
    pub(crate) fn change(&mut self, id: &str, change: impl FnOnce(&mut Entry)) -> Option<ChatItem> {
        let entry = self.get_mut(id)?;
        let before = entry.full.as_ref().map_or(0, String::len);
        let was = entry.bytes;
        change(entry);
        fit(&mut entry.item);
        let after = entry.full.as_ref().map_or(0, String::len);
        entry.bytes = entry_bytes(entry);
        let now = entry.bytes;
        let item = entry.item.clone();
        self.full_bytes = self.full_bytes + after - before;
        self.bytes = self.bytes + now - was;
        self.trim_full();
        Some(item)
    }

    fn trim(&mut self) {
        while self.entries.len() > KEPT_ITEMS {
            let oldest = self
                .entries
                .iter()
                .position(|entry| !entry.is_waiting_card())
                .filter(|_| self.entries.len() <= KEPT_ITEMS + MAX_EXTRA_CARDS)
                .unwrap_or(0);
            if let Some(dropped) = self.entries.remove(oldest) {
                self.full_bytes -= dropped.full.as_ref().map_or(0, String::len);
                self.bytes -= dropped.bytes;
                self.has_dropped = true;
            }
        }
        self.trim_full();
    }

    fn trim_full(&mut self) {
        let mut entries = self.entries.iter_mut();
        while self.full_bytes > MAX_FULL_TEXT_BYTES {
            let Some(entry) = entries.next() else { break };
            let freed = entry.let_go(&self.keys);
            self.full_bytes -= freed;
            entry.bytes -= freed;
            self.bytes -= freed;
        }
    }

    /// Drops the details of all but the newest calls, and the bytes of all but the newest
    /// images; the items it changed.
    pub(crate) fn trim_details(&mut self) -> Vec<ChatItem> {
        let (mut tools, mut images) = (0, 0);
        let mut changed = Vec::new();
        for entry in self.entries.iter_mut().rev() {
            let ItemBody::Tool(call) = &mut entry.item.body else {
                continue;
            };
            tools += 1;
            if call.detail.is_none() {
                continue;
            }
            let was = changed.len();
            if tools > MAX_DETAILED_TOOLS {
                call.detail = None;
                changed.push(entry.item.clone());
            } else if let Some(ToolDetail::Image { data, .. }) = &mut call.detail
                && data.is_some()
            {
                images += 1;
                if images > MAX_IMAGE_DATA {
                    *data = None;
                    changed.push(entry.item.clone());
                }
            }
            if changed.len() > was {
                let before = entry.bytes;
                entry.bytes = entry_bytes(entry);
                self.bytes = self.bytes + entry.bytes - before;
            }
        }
        changed
    }
}
