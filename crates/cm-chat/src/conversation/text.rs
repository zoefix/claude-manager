//! Streamed text and thinking. The first piece of a block adds its item, later ones are appended
//! to it, and the plugin never says a block ended: the next item, the next block or the turn's
//! end closes it, with its whole text once more (`protocol.md`, 對照表 `text`).

use cm_chat_proto::limits::{
    MAX_ASSISTANT_BYTES, MAX_ASSISTANT_ITEM_BYTES, MAX_THINKING_BYTES, MAX_THINKING_ITEM_BYTES,
    bound_text, cut_bytes,
};
use cm_chat_proto::{ChatEventBody, ItemBody, Timestamp};

use super::items::Entry;
use super::{Conversation, new_item};

/// Which of Claude's blocks: a reply's text or thinking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    Text,
    Thinking,
}

impl BlockKind {
    /// What an item holds of it, and what is kept of it in all.
    pub(crate) fn limits(self) -> (usize, usize) {
        match self {
            BlockKind::Text => (MAX_ASSISTANT_ITEM_BYTES, MAX_ASSISTANT_BYTES),
            BlockKind::Thinking => (MAX_THINKING_ITEM_BYTES, MAX_THINKING_BYTES),
        }
    }

    /// What is kept of it in all.
    pub(super) fn kept(self) -> usize {
        self.limits().1
    }

    /// The kind of an item streamed text makes.
    pub(crate) fn of(body: &ItemBody) -> Option<Self> {
        match body {
            ItemBody::Assistant { .. } => Some(BlockKind::Text),
            ItemBody::Thinking { .. } => Some(BlockKind::Thinking),
            _ => None,
        }
    }

    /// Its item; `ended_at` is when a block that is over had its last piece.
    pub(crate) fn body(
        self,
        text: String,
        text_total: Option<u32>,
        ended_at: Option<Timestamp>,
    ) -> ItemBody {
        let is_streaming = ended_at.is_none();
        match self {
            BlockKind::Text => ItemBody::Assistant {
                text,
                text_total,
                is_streaming,
            },
            BlockKind::Thinking => ItemBody::Thinking {
                text,
                text_total,
                is_streaming,
                ended_at,
            },
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct OpenBlock {
    id: String,
    kind: BlockKind,
    /// The whole text so far, as far as it is kept.
    full: String,
    /// How many of its bytes the item holds.
    shown: usize,
    /// When its latest piece came.
    last_at: Timestamp,
}

impl OpenBlock {
    /// What its whole text takes.
    pub(super) fn bytes(&self) -> usize {
        self.full.len() + self.id.len()
    }
}

fn keep(text: &mut String, limit: usize) {
    let kept = cut_bytes(text, limit).len();
    text.truncate(kept);
}

fn text_of(body: &ItemBody) -> &str {
    match body {
        ItemBody::Assistant { text, .. } | ItemBody::Thinking { text, .. } => text,
        _ => "",
    }
}

impl Conversation {
    pub(super) fn stream(&mut self, kind: BlockKind, id: String, text: &str) {
        self.desktop_mut().stream_chars += text.chars().map(char::len_utf16).sum::<usize>() as u64;
        if self.open_block.as_ref().is_some_and(|open| open.id == id) {
            self.extend_block(text);
            return;
        }
        self.close_block();
        let (in_item, in_full) = kind.limits();
        if self
            .items
            .get(&id)
            .is_some_and(|entry| entry.is_full_dropped)
        {
            self.extend_let_go(kind, &id, text);
            return;
        }
        if let Some(entry) = self.items.get(&id) {
            // A block that was closed already goes on: its item takes the rest whole.
            let mut full = entry
                .full
                .clone()
                .unwrap_or_else(|| text_of(&entry.item.body).to_owned());
            full.push_str(text);
            keep(&mut full, in_full);
            let bounded = bound_text(&full, in_item, in_full);
            let now = self.now;
            self.change_item(&id, |entry| {
                entry.item.body = kind.body(bounded.text, bounded.total, Some(now));
                entry.full = bounded.total.map(|_| full);
            });
            return;
        }
        let mut full = text.to_owned();
        keep(&mut full, in_full);
        let shown = cut_bytes(&full, in_item).to_owned();
        let open = OpenBlock {
            id: id.clone(),
            kind,
            shown: shown.len(),
            full,
            last_at: self.now,
        };
        self.add_entry(
            Entry::new(new_item(id, kind.body(shown, None, None))),
            false,
        );
        self.open_block = Some(open);
    }

    /// A closed block whose whole text memory let go goes on: the record will hold all of it, so
    /// only its length and what knows it again there grow; the item keeps its start.
    fn extend_let_go(&mut self, kind: BlockKind, id: &str, text: &str) {
        let now = self.now;
        self.change_item(id, |entry| {
            let Some(print) = &mut entry.print else {
                return;
            };
            print.extend(text);
            let total = u32::try_from(print.bytes()).unwrap_or(u32::MAX);
            let start = text_of(&entry.item.body).to_owned();
            entry.item.body = kind.body(start, Some(total), Some(now));
        });
    }

    fn extend_block(&mut self, text: &str) {
        let now = self.now;
        let Some(open) = &mut self.open_block else {
            return;
        };
        let (in_item, in_full) = open.kind.limits();
        open.last_at = now;
        open.full.push_str(text);
        keep(&mut open.full, in_full);
        let shown = cut_bytes(&open.full, in_item);
        if shown.len() <= open.shown {
            return;
        }
        let piece = shown[open.shown..].to_owned();
        let shown = shown.to_owned();
        open.shown = shown.len();
        let (id, kind) = (open.id.clone(), open.kind);
        self.items.change(&id, |entry| {
            entry.item.body = kind.body(shown, None, None);
        });
        self.emit(ChatEventBody::TextAppended { id, text: piece });
    }

    /// Ends the block being streamed, its whole text in its item once more.
    pub(super) fn close_block(&mut self) {
        let Some(open) = self.open_block.take() else {
            return;
        };
        let (in_item, in_full) = open.kind.limits();
        let bounded = bound_text(&open.full, in_item, in_full);
        let full = open.full;
        let ended = Some(open.last_at);
        self.change_item(&open.id, |entry| {
            entry.item.body = open.kind.body(bounded.text, bounded.total, ended);
            entry.full = bounded.total.map(|_| full);
        });
    }
}
