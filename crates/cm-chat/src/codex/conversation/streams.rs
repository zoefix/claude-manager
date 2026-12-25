//! Text as it is being said: the first piece of a reply or of thinking adds its row, later ones
//! are appended to it, and the item's end has it whole. Several may be open at once.

use cm_chat_proto::limits::{bound_text, cut_bytes};
use cm_chat_proto::{ChatEventBody, ItemBody};
use serde_json::Value;

use super::CodexConversation;
use super::rows::Drawn;
use crate::codex::rows::{Row, row_id};
use crate::codex::wire::{list, millis, text};
use crate::conversation::BlockKind;

/// What a piece is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Said {
    Words,
    /// Of the summary's part of this number.
    Thought(u64),
}

impl Said {
    fn kind(self) -> BlockKind {
        match self {
            Said::Words => BlockKind::Text,
            Said::Thought(_) => BlockKind::Thinking,
        }
    }
}

#[derive(Debug)]
pub(super) struct Stream {
    row: String,
    turn: String,
    item: String,
    kind: BlockKind,
    /// The whole text so far, as far as it is kept.
    full: String,
    /// How many of its bytes the row holds.
    shown: usize,
    /// The part of the summary being written.
    part: Option<u64>,
}

impl Stream {
    pub(super) fn bytes(&self) -> usize {
        self.row.len() + self.turn.len() + self.item.len() + self.full.len() + 64
    }

    /// Takes a piece; what of it the row shows.
    fn take(&mut self, said: Said, piece: &str) -> String {
        if let Said::Thought(part) = said {
            if self.part.is_some_and(|last| last != part) && !self.full.is_empty() {
                self.full.push_str("\n\n");
            }
            self.part = Some(part);
        }
        self.full.push_str(piece);
        let (in_item, in_full) = self.kind.limits();
        let kept = cut_bytes(&self.full, in_full).len();
        self.full.truncate(kept);
        let shown = cut_bytes(&self.full, in_item);
        let added = shown.get(self.shown..).unwrap_or_default().to_owned();
        self.shown = self.shown.max(shown.len());
        added
    }
}

impl CodexConversation {
    /// Follows the text of an item that begins, from what it says already.
    pub(super) fn resume_item(&mut self, turn: &str, item: &Value) {
        let parts = list(item, "summary");
        let (said, full) = match text(item, "type") {
            Some("agentMessage" | "plan") => {
                let words = text(item, "text").unwrap_or_default();
                (Said::Words, words.to_owned())
            }
            Some("reasoning") => {
                let words: Vec<&str> = parts.iter().filter_map(Value::as_str).collect();
                (Said::Thought(0), words.join("\n\n"))
            }
            _ => return,
        };
        let id = text(item, "id").unwrap_or_default();
        let row = row_id(id, turn);
        self.streams.retain(|stream| stream.row != row);
        let kind = said.kind();
        self.streams.push(Stream {
            shown: cut_bytes(&full, kind.limits().0).len(),
            row,
            turn: turn.to_owned(),
            item: id.to_owned(),
            kind,
            full,
            part: u64::try_from(parts.len())
                .ok()
                .and_then(|n| n.checked_sub(1)),
        });
    }

    /// A piece of the conversation's own text.
    pub(super) fn stream(&mut self, turn: &str, item: &str, said: Said, piece: &str) {
        if piece.is_empty() || item.is_empty() {
            return;
        }
        let main = self.main.clone();
        if !self.goes_on(&main, turn) {
            return;
        }
        let row = row_id(item, turn);
        let at = match self.streams.iter().position(|stream| stream.row == row) {
            Some(at) => at,
            // It is over: heard twice.
            None if self.threads.of(&main).is_done(turn, item) => return,
            None => {
                self.streams.push(Stream {
                    row: row.clone(),
                    turn: turn.to_owned(),
                    item: item.to_owned(),
                    kind: said.kind(),
                    full: String::new(),
                    shown: 0,
                    part: None,
                });
                self.streams.len() - 1
            }
        };
        self.desktop.stream_chars += piece.chars().map(char::len_utf16).sum::<usize>() as u64;
        self.desktop.revision += 1;
        let stream = &mut self.streams[at];
        let added = stream.take(said, piece);
        if added.is_empty() {
            return;
        }
        let kind = stream.kind;
        let shown = stream.full[..stream.shown].to_owned();
        let is_added = self.items.get(&row).is_some_and(|entry| {
            matches!(
                &entry.item.body,
                ItemBody::Assistant { text, is_streaming: true, .. }
                | ItemBody::Thinking { text, is_streaming: true, .. }
                    if text.len() + added.len() == shown.len()
            )
        });
        if is_added {
            self.items.change(&row, |entry| {
                entry.item.body = kind.body(shown, None, None);
            });
            self.emit(ChatEventBody::TextAppended {
                id: row,
                text: added,
            });
            return;
        }
        // Its first piece, or it is said again from the start.
        let begun = self.threads.of(&main).open(turn, item);
        let begun = begun.and_then(|item| millis(item, "startedAtMs"));
        self.draw(
            Row {
                id: row,
                at: begun,
                body: kind.body(shown, None, None),
                full: None,
                reference: None,
            },
            Drawn::Now,
        );
    }

    /// Its item is over, and has the text whole.
    pub(super) fn drop_stream(&mut self, turn: &str, item: &Value) {
        let id = text(item, "id").unwrap_or_default();
        self.streams
            .retain(|stream| stream.item != id || stream.turn != turn);
    }

    /// Ends every text that is still being said, as far as it came.
    pub(super) fn close_streams(&mut self) {
        let now = self.now;
        for stream in std::mem::take(&mut self.streams) {
            let (in_item, in_full) = stream.kind.limits();
            let bounded = bound_text(&stream.full, in_item, in_full);
            self.change_item(&stream.row, |entry| {
                entry.item.body = stream.kind.body(bounded.text, bounded.total, Some(now));
                entry.full = bounded.total.map(|_| stream.full);
            });
        }
    }
}
