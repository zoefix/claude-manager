//! How the conversation says what changed: events numbered into its log as they happen, streamed
//! text merged for a moment first, the derived values only when they change, and requests and
//! timers for the world.

use std::collections::BTreeMap;
use std::time::Duration;

use cm_chat_proto::limits::queue_preview;
use cm_chat_proto::{ChatEventBody, ChatItem, ItemBody, QueuedMessage, notice};
use serde_json::Value;

use super::CodexConversation;
use super::timers::Purpose;
use crate::codex::{CodexEffects, CodexRequest, in_passing};
use crate::conversation::TimerId;
use crate::conversation::items::Entry;

/// How long streamed text waits to be merged with the pieces after it.
const FLUSH_MS: u64 = 100;

impl CodexConversation {
    pub(super) fn emit(&mut self, body: ChatEventBody) {
        if let ChatEventBody::TextAppended { id, text } = &body {
            match &mut self.unnumbered {
                Some((_, waiting, pieces)) if waiting == id => {
                    pieces.push_str(text);
                    return;
                }
                _ => {}
            }
            self.flush_text();
            self.unnumbered = Some((self.now, id.clone(), text.clone()));
            self.start_timer(Purpose::Flush, FLUSH_MS);
            return;
        }
        self.flush_text();
        let event = self.log.append(self.now, body);
        self.out.events.push(event);
    }

    /// Numbers the streamed text that waited, as one event.
    pub(super) fn flush_text(&mut self) {
        if let Some((at, id, text)) = self.unnumbered.take() {
            self.timers.cancel(&Purpose::Flush);
            let event = self
                .log
                .append(at, ChatEventBody::TextAppended { id, text });
            self.out.events.push(event);
        }
    }

    pub(super) fn request(&mut self, request: CodexRequest) {
        self.out.requests.push(request);
    }

    pub(super) fn send_line(&mut self, line: Value) {
        self.request(CodexRequest::Send(line));
    }

    pub(super) fn start_timer(&mut self, purpose: Purpose, after_ms: u64) {
        self.timers.cancel(&purpose);
        let id = self.timers.start(purpose);
        self.request(CodexRequest::StartTimer {
            id,
            after: Duration::from_millis(after_ms),
        });
    }

    /// `{prefix}-{n}`, for what has no official id.
    pub(super) fn next_item_id(&mut self, prefix: &str) -> String {
        let id = format!("{prefix}-{}", self.next_id);
        self.next_id += 1;
        id
    }

    /// Adds an item after everything else, or before it, and tells the viewers.
    pub(super) fn add_entry(&mut self, entry: Entry, is_first: bool) {
        let item = self.keep_entry(entry, is_first);
        self.emit(ChatEventBody::ItemAdded { item });
    }

    /// Adds an item of the conversation's past: told as one that changed, which every viewer
    /// that does not know it adds, so that nobody takes it for something said just now.
    pub(super) fn add_past_entry(&mut self, entry: Entry) {
        let item = self.keep_entry(entry, false);
        self.emit(ChatEventBody::ItemChanged { item });
    }

    fn keep_entry(&mut self, mut entry: Entry, is_first: bool) -> ChatItem {
        self.flush_text();
        entry.item.order = if is_first { 0 } else { self.log.next() };
        let id = entry.item.id.clone();
        let given = entry.item.clone();
        if is_first {
            self.items.push_front(entry);
        } else {
            self.items.push(entry);
        }
        // As memory bounded it.
        let item = self.items.get(&id).map(|entry| entry.item.clone());
        let item = item.unwrap_or(given);
        self.note_card(&item);
        item
    }

    /// Changes an item and tells the viewers where it is another one then; nothing for an item
    /// memory no longer has.
    pub(super) fn change_item(&mut self, id: &str, change: impl FnOnce(&mut Entry)) {
        let Some(before) = self.items.get(id).map(|entry| entry.item.clone()) else {
            return;
        };
        let Some(item) = self.items.change(id, change) else {
            return;
        };
        if item != before {
            self.note_card(&item);
            self.emit(ChatEventBody::ItemChanged { item });
        }
    }

    /// The desktop's state holds the waiting cards' inputs.
    fn note_card(&mut self, item: &ChatItem) {
        if matches!(item.body, ItemBody::Card(_)) {
            self.desktop.revision += 1;
        }
    }

    pub(super) fn add_notice(&mut self, code: &str, detail: &str) {
        let id = self.next_item_id("notice");
        self.add_told_notice(id, code, with_detail(detail), None);
    }

    /// A notice, with its plain words for a viewer that does not know its code.
    pub(super) fn add_told_notice(
        &mut self,
        id: String,
        code: &str,
        params: BTreeMap<String, String>,
        fallback: Option<String>,
    ) {
        let body = ItemBody::Notice {
            code: code.to_owned(),
            params,
        };
        let item = ChatItem {
            id,
            order: 0,
            at: self.now,
            fallback,
            body,
        };
        self.add_entry(Entry::new(item), false);
    }

    /// The derived values the log has not said yet.
    pub(super) fn refresh(&mut self) {
        self.settle_limit();
        let status = self.status();
        if status != self.shown.status {
            self.shown.status = status.clone();
            self.emit(ChatEventBody::StatusChanged { status });
        }
        let controls = self.controls.view();
        if controls != self.shown.controls {
            self.shown.controls = controls.clone();
            self.emit(ChatEventBody::ControlsChanged { controls });
        }
        let queue = self.queue_view();
        if queue != self.shown.queue {
            self.shown.queue = queue.clone();
            self.emit(ChatEventBody::QueueChanged { queue });
        }
        let modes = self.controls.desktop_modes();
        if modes != self.shown.modes {
            self.shown.modes = modes;
            self.desktop.revision += 1;
        }
    }

    /// The first events of a log: how the conversation stands.
    pub(super) fn announce(&mut self) {
        let status = self.status();
        self.shown.status = status.clone();
        self.emit(ChatEventBody::StatusChanged { status });
        let controls = self.controls.view();
        self.shown.controls = controls.clone();
        self.emit(ChatEventBody::ControlsChanged { controls });
        self.shown.modes = self.controls.desktop_modes();
    }

    /// The person's messages in the turn that runs and not read yet, then what waits.
    pub(super) fn queue_view(&self) -> Vec<QueuedMessage> {
        let waiting = self.queue.entries().iter().map(|entry| QueuedMessage {
            text: preview_of(&entry.text),
            ..entry.view()
        });
        self.steered_view().into_iter().chain(waiting).collect()
    }

    pub(super) fn take_effects(&mut self) -> CodexEffects {
        let out = std::mem::take(&mut self.out);
        CodexEffects {
            events: out.events,
            requests: out.requests,
            reply: None,
            named: out.named,
        }
    }

    pub(super) fn on_timer(&mut self, timer: TimerId) {
        match self.timers.fire(timer) {
            Some(Purpose::Flush) => self.flush_text(),
            Some(Purpose::Open) => self.open_timed_out(),
            Some(Purpose::AskAgain) => self.open_thread(),
            Some(Purpose::Reread) => self.ask_page(None),
            Some(Purpose::TurnEnd(thread)) => self.turn_end_timed_out(&thread),
            Some(Purpose::Stop) => self.stop_timed_out(),
            Some(Purpose::Cards) if self.is_finding_subagents() => self.await_asked_again(),
            Some(Purpose::Cards) => self.drop_unasked_cards(),
            Some(Purpose::Reach) => self.reach_timed_out(),
            Some(Purpose::Arrival) => self.message_was_lost(),
            Some(Purpose::Reconnect(key)) => self.reconnect_timed_out(key),
            // What waits goes after every input, this one too.
            Some(Purpose::Again) | None => {}
        }
    }
}

/// The start of a message that waits, as people read it.
pub(super) fn preview_of(words: &str) -> String {
    queue_preview(&in_passing::shown(words)).to_owned()
}

/// The one value most notices have; none where there is nothing to say.
pub(super) fn with_detail(detail: &str) -> BTreeMap<String, String> {
    let detail = Some(detail).filter(|detail| !detail.is_empty());
    detail
        .map(|detail| (notice::DETAIL.to_owned(), detail.to_owned()))
        .into_iter()
        .collect()
}
