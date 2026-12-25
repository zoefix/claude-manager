//! What a viewer that opens the conversation gets, as [`crate::conversation::Conversation`]
//! gives it: events, else a snapshot, and pages of older items and long texts.

use cm_chat_proto::limits::{MAX_PAGE_BYTES, MAX_PAGE_ITEMS, SNAPSHOT_ITEMS};
use cm_chat_proto::{
    ChatItem, ChatItemsPage, ChatItemsQuery, ChatOpened, ChatSnapshot, ItemTextPage, ItemTextQuery,
    OpenChat, Provider, Timestamp,
};

use super::CodexConversation;
use crate::codex::CodexEffects;
use crate::conversation::view::{SNAPSHOT_ROOM, cursor_of, item_bytes, order_of, shown_text};
use crate::conversation::{ItemText, LetGo, text_page};

impl CodexConversation {
    /// `chat.open`: the events after `after` while this log has them, else a snapshot. Text
    /// still waiting to be numbered is numbered first, for every viewer.
    pub fn open(&mut self, now: Timestamp, request: &OpenChat) -> (ChatOpened, CodexEffects) {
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

    /// The conversation as it stands: the newest items while they fit, and every waiting card.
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
        for (index, entry) in entries.iter().enumerate().rev() {
            let size = item_bytes(&entry.item);
            let is_wanted =
                earliest.is_none() && index >= newest_from && bytes + size <= MAX_PAGE_BYTES;
            if entry.is_waiting_card() || is_wanted {
                bytes += size;
                chosen.push(&entry.item);
            } else if earliest.is_none() {
                earliest = Some(entry.item.order + 1);
            }
        }
        chosen.reverse();
        ChatSnapshot {
            provider: Provider::Codex,
            chat: self.chat.clone(),
            epoch: self.log.epoch().to_owned(),
            next: self.log.next(),
            title: self.title.clone(),
            cwd: self.folder.now().to_owned(),
            status: self.shown.status.clone(),
            controls: self.shown.controls.clone(),
            queue: self.shown.queue.clone(),
            items: chosen.into_iter().cloned().collect(),
            earlier: earliest.map(cursor_of),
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

    /// `chat.itemText` from memory alone; none where [`Self::find_item_text`] names the record.
    pub fn item_text(&self, query: &ItemTextQuery) -> Option<ItemTextPage> {
        match self.find_item_text(query)? {
            ItemText::Page(page) => Some(page),
            ItemText::InRecord(_) => None,
        }
    }

    /// `chat.itemText` as memory answers it: a page of the text it holds, or, for a reply or
    /// thinking whose whole text it let go, what finds that text in the official record.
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
