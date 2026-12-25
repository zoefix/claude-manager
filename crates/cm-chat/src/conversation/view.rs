//! What a viewer that opens the conversation gets: the events after the `seq` it has when the
//! log still holds them, else a snapshot built from the state (the newest items and every card
//! still waiting); and the pages of older items and of long texts. Pages end where Claude Code's
//! record takes over ([`super::HistoryBoundary`]).

use cm_chat_proto::Timestamp;
use cm_chat_proto::limits::{
    ITEM_TEXT_PAGE_BYTES, MAX_PAGE_BYTES, MAX_PAGE_ITEMS, SNAPSHOT_ITEMS, cut_bytes, encoded_len,
};
use cm_chat_proto::{
    CardAsk, ChatItem, ChatItemsPage, ChatItemsQuery, ChatOpened, ChatSnapshot, ItemBody,
    ItemTextPage, ItemTextQuery, OpenChat,
};

use super::print::TextPrint;
use super::{Conversation, Effects};

/// Room for the rest of a snapshot beside its items.
pub(crate) const SNAPSHOT_ROOM: usize = 16 * 1024;

pub(crate) fn cursor_of(order: u64) -> String {
    format!("o{order}")
}

pub(crate) fn order_of(cursor: &str) -> Option<u64> {
    cursor.strip_prefix('o')?.parse().ok()
}

pub(crate) fn item_bytes(item: &ChatItem) -> usize {
    encoded_len(item).unwrap_or(MAX_PAGE_BYTES)
}

/// The text an item shows, which `chat.itemText` continues.
pub(crate) fn shown_text(body: &ItemBody) -> Option<&str> {
    match body {
        ItemBody::User { text, .. }
        | ItemBody::Assistant { text, .. }
        | ItemBody::Thinking { text, .. } => Some(text),
        ItemBody::Tool(call) => call.output.as_deref(),
        ItemBody::Card(card) => match &card.ask {
            CardAsk::PlanReview { plan, .. } => Some(plan),
            CardAsk::Permission { detail, .. } => detail.as_deref(),
            _ => None,
        },
        _ => None,
    }
}

impl Conversation {
    /// `chat.open`: the events after `after` while this log has them, else a snapshot. Text
    /// still waiting to be numbered is numbered first, for every viewer.
    pub fn open(&mut self, now: Timestamp, request: &OpenChat) -> (ChatOpened, Effects) {
        self.now = now;
        self.flush_text();
        let effects = self.take_effects();
        let page = match (request.epoch.as_deref(), request.after) {
            (Some(epoch), Some(after)) if epoch == self.log.epoch() => self.log.after(after),
            _ => None,
        };
        let opened = match page {
            Some(page) => ChatOpened::Events {
                events: page.events,
                next: page.next,
                has_later: page.has_later,
            },
            None => ChatOpened::Snapshot(Box::new(self.snapshot())),
        };
        (opened, effects)
    }

    /// The conversation as it stands. Call [`Conversation::open`] instead while text may wait
    /// to be numbered: a snapshot holds it already.
    pub fn snapshot(&self) -> ChatSnapshot {
        let floor = self.memory_floor();
        let entries: Vec<_> = self
            .items
            .iter()
            .filter(|entry| entry.item.order >= floor || entry.is_waiting_card())
            .collect();
        let newest_from = entries.len().saturating_sub(SNAPSHOT_ITEMS);
        let mut chosen: Vec<&ChatItem> = Vec::new();
        let mut bytes = SNAPSHOT_ROOM;
        let mut earliest = None;
        // From the newest back: every waiting card, and the newest items while they fit.
        for (index, entry) in entries.iter().enumerate().rev() {
            let size = item_bytes(&entry.item);
            let is_card = entry.is_waiting_card();
            let is_wanted =
                earliest.is_none() && index >= newest_from && bytes + size <= MAX_PAGE_BYTES;
            if is_card || is_wanted {
                bytes += size;
                chosen.push(&entry.item);
            } else if earliest.is_none() {
                earliest = Some(entry.item.order + 1);
            }
        }
        chosen.reverse();
        let earlier = earliest.map(cursor_of);
        ChatSnapshot {
            chat: self.chat.clone(),
            provider: cm_chat_proto::Provider::Claude,
            epoch: self.log.epoch().to_owned(),
            next: self.log.next(),
            title: self.title.clone(),
            cwd: self.cwd.clone(),
            status: self.shown.status.clone(),
            controls: self.shown.controls.clone(),
            queue: self.shown.queue.clone(),
            items: chosen.into_iter().cloned().collect(),
            earlier,
            kept: None,
        }
    }

    /// `chat.items`: the items before a cursor that memory still has, oldest first.
    pub fn items_before(&self, query: &ChatItemsQuery) -> ChatItemsPage {
        let before = order_of(&query.cursor).unwrap_or(0);
        let floor = self.memory_floor();
        let limit = query.limit.unwrap_or(MAX_PAGE_ITEMS).min(MAX_PAGE_ITEMS) as usize;
        let older: Vec<&ChatItem> = self
            .items
            .iter()
            .map(|entry| &entry.item)
            .filter(|item| item.order < before && item.order >= floor)
            .collect();
        let mut items = Vec::new();
        let mut bytes = SNAPSHOT_ROOM;
        for item in older.iter().rev() {
            let size = item_bytes(item);
            if items.len() >= limit || (bytes + size > MAX_PAGE_BYTES && !items.is_empty()) {
                break;
            }
            bytes += size;
            items.push((*item).clone());
        }
        items.reverse();
        let earlier = (items.len() < older.len())
            .then(|| items.first().map(|item| cursor_of(item.order)))
            .flatten();
        ChatItemsPage {
            items,
            earlier,
            kept: None,
        }
    }

    /// `chat.itemText`: more of an item's text than the item holds, from a byte offset. None
    /// for an item memory does not have, and for one whose whole text it let go: the record has
    /// it ([`Conversation::find_item_text`] says how to know it there).
    pub fn item_text(&self, query: &ItemTextQuery) -> Option<ItemTextPage> {
        match self.find_item_text(query)? {
            ItemText::Page(page) => Some(page),
            ItemText::InRecord(_) => None,
        }
    }

    /// `chat.itemText` as memory answers it: a page of the text it holds, or, for a reply or
    /// thinking whose whole text it let go, what finds that text in Claude Code's record. None
    /// for an item memory does not have, and for any other item whose whole text it let go:
    /// the record names those so that they are found by id.
    pub fn find_item_text(&self, query: &ItemTextQuery) -> Option<ItemText> {
        let entry = self.items.get(&query.item)?;
        let text = match &entry.full {
            Some(full) => full.as_str(),
            None if entry.is_full_dropped => {
                let print = entry.print.clone()?;
                let after = self.items.reference_before(&query.item);
                return Some(ItemText::InRecord(LetGo { print, after }));
            }
            None => shown_text(&entry.item.body)?,
        };
        Some(ItemText::Page(text_page(text, query.offset)))
    }
}

/// What memory answers `chat.itemText` with.
#[derive(Debug, Clone)]
pub enum ItemText {
    Page(ItemTextPage),
    /// A reply's or thinking's whole text that memory let go: Claude Code's record has it.
    InRecord(LetGo),
}

/// A reply's or thinking's whole text that memory let go, to look for in the record.
#[derive(Debug, Clone)]
pub struct LetGo {
    pub print: TextPrint,
    /// The `ref` of the person's message it came after, as far as memory knows: where the
    /// record is looked in first.
    pub after: Option<String>,
}

/// The page of `text` from byte `offset` (a page's `next`, or 0), as `chat.itemText` gives it:
/// an offset past the end gives an empty page, one inside a character starts after it.
pub fn text_page(text: &str, offset: u32) -> ItemTextPage {
    let mut start = (offset as usize).min(text.len());
    while !text.is_char_boundary(start) {
        start += 1;
    }
    let page = cut_bytes(&text[start..], ITEM_TEXT_PAGE_BYTES);
    let end = start + page.len();
    ItemTextPage {
        text: page.to_owned(),
        next: (end < text.len()).then(|| u32::try_from(end).unwrap_or(u32::MAX)),
    }
}
