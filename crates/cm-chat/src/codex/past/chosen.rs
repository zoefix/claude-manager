//! The items of a page of the past: from the newest back, as many as fit.

use cm_chat_proto::limits::{MAX_PAGE_BYTES, encoded_len};
use cm_chat_proto::{ChatItem, ItemBody, ToolDetail};

use super::place::PastPlace;
use super::shown::ShownTurn;
use crate::conversation::view::{SNAPSHOT_ROOM, item_bytes};

/// The items of a page as they are chosen, the newest first.
pub(super) struct Chosen {
    items: Vec<ChatItem>,
    limit: usize,
    /// Of the items without the details of their calls.
    bytes: usize,
    pub(super) is_full: bool,
    /// The place of the oldest one.
    pub(super) oldest: Option<PastPlace>,
}

impl Chosen {
    pub(super) fn new(limit: u32) -> Self {
        Self {
            items: Vec::new(),
            limit: limit.max(1) as usize,
            bytes: SNAPSHOT_ROOM,
            is_full: false,
            oldest: None,
        }
    }

    /// Takes what there is room for of the first `count` items of `turn`, from the last one back;
    /// how many are left.
    pub(super) fn take(&mut self, turn: &ShownTurn, count: usize) -> usize {
        let count = count.min(turn.items.len());
        let mut left = count;
        for item in turn.items[..count].iter().rev() {
            let size = item_bytes(item) - detail_bytes(item);
            let is_over = self.bytes + size > MAX_PAGE_BYTES && !self.items.is_empty();
            if is_over || self.items.len() >= self.limit {
                self.is_full = true;
                break;
            }
            self.bytes += size;
            self.items.push(item.clone());
            left -= 1;
        }
        if left < count {
            let id = turn.ids.first().cloned().unwrap_or_default();
            self.oldest = Some(match turn.items.get(left).filter(|_| left > 0) {
                Some(item) => PastPlace::Row {
                    turn: Some(id),
                    row: item.id.clone(),
                },
                None => PastPlace::Turn(id),
            });
        }
        self.is_full |= self.items.len() >= self.limit;
        left
    }

    /// Oldest first. The details of a call are left out where they do not all fit: its output
    /// says the same, and the newest are what is looked at.
    pub(super) fn items(mut self) -> Vec<ChatItem> {
        for item in &mut self.items {
            let size = detail_bytes(item);
            if self.bytes + size <= MAX_PAGE_BYTES {
                self.bytes += size;
            } else if let ItemBody::Tool(call) = &mut item.body
                && matches!(call.detail, Some(ToolDetail::Bash { .. }))
            {
                call.detail = None;
            }
        }
        self.items.reverse();
        for (item, order) in self.items.iter_mut().zip(0..) {
            item.order = order;
        }
        self.items
    }
}

/// What the output of a command takes beside the start and the end of it the item has.
fn detail_bytes(item: &ChatItem) -> usize {
    match &item.body {
        ItemBody::Tool(call) => match &call.detail {
            Some(detail @ ToolDetail::Bash { .. }) => encoded_len(detail).unwrap_or(0),
            _ => 0,
        },
        _ => 0,
    }
}
