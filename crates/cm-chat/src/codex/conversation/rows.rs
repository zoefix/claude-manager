//! The conversation's rows as official items begin, change and end. What an item shows is the
//! same whether it is heard live or read from history (`codex::rows`); here it finds its place.

use cm_chat_proto::{CardAsk, CardState, ChatEventBody, ChatItem, ItemBody, ToolState};
use serde_json::Value;

use super::CodexConversation;
use super::link::or_now;
use crate::codex::notices::{fallback_of, is_mark};
use crate::codex::plan;
use crate::codex::rows::{Place, Row, group_for, row_id, rows_of};
use crate::codex::wire::{millis, take_over, text};
use crate::conversation::BlockKind;
use crate::conversation::items::Entry;
use crate::translate::is_starting;

/// How a row that is new here is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Drawn {
    /// It happens now, in the turn that runs.
    Now,
    /// It is of the conversation's past.
    Past,
    /// Not at all: only one that is known changes.
    IfKnown,
}

/// Whether something of it is still to come.
pub(super) fn is_unsettled(body: &ItemBody) -> bool {
    match body {
        ItemBody::Tool(call) => call.state == ToolState::Running,
        ItemBody::Assistant { is_streaming, .. } | ItemBody::Thinking { is_streaming, .. } => {
            *is_streaming
        }
        // The card of a call, for as long as that runs. What the server asks is settled apart
        // (`cards.rs`): it may ask the same again.
        ItemBody::Card(card) => {
            let is_start = matches!(card.ask, CardAsk::SubSession { .. });
            (is_start && card.state == CardState::Pending) || is_starting(card)
        }
        _ => false,
    }
}

/// What a row keeps of how it was drawn first.
fn keep_from(before: &ItemBody, body: &mut ItemBody) {
    match (before, body) {
        (ItemBody::Tool(before), ItemBody::Tool(call)) => call.group.clone_from(&before.group),
        (
            ItemBody::User {
                images: had,
                from_queue: waited,
                ..
            },
            ItemBody::User {
                images, from_queue, ..
            },
        ) => {
            if !had.is_empty() {
                images.clone_from(had);
            }
            *from_queue |= *waited;
        }
        // The history has the words of what is asked, and at most that they were answered: how is
        // known here. That a sub-session is being started its call does not say.
        (ItemBody::Card(card), body) => {
            let is_open = match body {
                ItemBody::Card(told) if is_starting(card) => told.state != CardState::Pending,
                ItemBody::Card(_) => card.state == CardState::Pending,
                _ => false,
            };
            if !is_open {
                body.clone_from(before);
            }
        }
        _ => {}
    }
}

/// The viewers go back to before a message by it.
fn show_reference(body: &mut ItemBody, turn: Option<&String>) {
    if let ItemBody::User { reference, .. } = body {
        *reference = turn.cloned();
    } else if let Some(turn) = turn {
        plan::name_turn(body, turn);
    }
}

impl CodexConversation {
    /// Draws a row, or changes the one with its id.
    pub(super) fn draw(&mut self, mut row: Row, drawn: Drawn) {
        let is_known = self.items.contains(&row.id);
        if !is_known && drawn == Drawn::IfKnown {
            return;
        }
        if drawn == Drawn::Now {
            self.turn.note_files(&row);
            self.turn.has_rows |= !is_mark(&row.body);
        }
        let has_detail = matches!(&row.body, ItemBody::Tool(call) if call.detail.is_some());
        if is_known {
            let Row {
                id,
                mut body,
                full,
                reference,
                ..
            } = row;
            self.change_item(&id, |entry| {
                if reference.is_some() {
                    entry.reference = reference;
                }
                keep_from(&entry.item.body, &mut body);
                show_reference(&mut body, entry.reference.as_ref());
                entry.item.body = body;
                if full.is_some() {
                    entry.is_full_dropped = false;
                    entry.print = None;
                }
                entry.full = full;
            });
        } else {
            if let ItemBody::Tool(call) = &mut row.body {
                let before = self.items.iter().rev().map(|entry| &entry.item.body);
                call.group = group_for(before, &call.call);
            }
            show_reference(&mut row.body, row.reference.as_ref());
            let mut entry = Entry::new(ChatItem {
                id: row.id,
                order: 0,
                at: or_now(row.at, self.now),
                fallback: fallback_of(&row.body),
                body: row.body,
            });
            entry.full = row.full;
            entry.reference = row.reference;
            if drawn == Drawn::Past {
                self.add_past_entry(entry);
            } else {
                self.add_entry(entry, false);
            }
        }
        if has_detail {
            for item in self.items.trim_details() {
                self.emit(ChatEventBody::ItemChanged { item });
            }
        }
    }

    pub(super) fn put_row(&mut self, row: Row) {
        self.draw(row, Drawn::Now);
    }

    /// The rows of an item of the conversation itself, as it stands.
    pub(super) fn draw_item(&mut self, turn: &str, item: &Value, is_over: bool, drawn: Drawn) {
        let id = text(item, "id").unwrap_or_default();
        let main = self.threads.get(&self.main);
        let running = main.and_then(|main| main.turn.as_ref());
        let running = running.filter(|running| running.is(turn));
        let place = Place {
            turn,
            is_opening: running.is_some_and(|running| running.opening.as_deref() == Some(id)),
            is_over,
            is_review: running.is_some() && self.turn.is_review,
        };
        let mut rows = rows_of(item, place);
        if text(item, "type") == Some("userMessage")
            && let Some(row) = rows.first_mut()
        {
            // Going back to before a review names the half that holds its message.
            if let Some(active) = running.and_then(|running| running.active.as_ref())
                && let Some(reference) = &mut row.reference
            {
                reference.clone_from(active);
            }
            if let Some(own) = self.own_row(item) {
                row.body = own;
            }
        }
        for row in rows {
            self.draw(row, drawn);
        }
    }

    /// Whether `turn` of `thread` runs, as something new of it says; one nobody told of begins.
    pub(super) fn goes_on(&mut self, thread: &str, turn: &str) -> bool {
        let known = self.threads.of(thread);
        if turn.is_empty() {
            return known.turn.is_some();
        }
        if known.has_ended(turn) {
            return false;
        }
        if known.go_on(turn) {
            if thread == self.main {
                self.follow_turn(None, false);
            } else {
                self.subagent_runs(thread);
            }
        }
        true
    }

    pub(super) fn on_item_started(&mut self, thread: &str, params: &Value) {
        let Some(item) = params.get("item") else {
            return;
        };
        let turn = text(params, "turnId").unwrap_or_default();
        self.note_subagent(thread, turn, item, true);
        if !self.goes_on(thread, turn) {
            return;
        }
        let known = self.threads.of(thread);
        if !known.open_item(turn, item) {
            return;
        }
        known.waited.note("item/started", params);
        let kind = text(item, "type").unwrap_or_default();
        if kind == "commandExecution" {
            self.running.started(thread, turn, item);
        }
        if thread != self.main {
            self.subagent_does(thread, turn, item, false);
            return;
        }
        self.note_answer(item);
        self.item_begins(kind, item);
        self.draw_item(turn, item, false, Drawn::Now);
        self.resume_item(turn, item);
        if kind == "userMessage" {
            self.note_read(item);
        }
    }

    /// What an item that begins says of its turn.
    pub(super) fn item_begins(&mut self, kind: &str, item: &Value) {
        self.plan_is_passed(item);
        match kind {
            "userMessage" => {
                let main = self.main.clone();
                if let Some(running) = &mut self.threads.of(&main).turn
                    && running.opening.is_none()
                {
                    running.opening = text(item, "id").map(str::to_owned);
                    self.opened_by(text(item, "clientId").unwrap_or_default());
                }
                // Whatever was being said is cut short there, and never told to be over.
                self.close_streams();
                return;
            }
            "contextCompaction" => {
                let since = or_now(millis(item, "startedAtMs"), self.now);
                self.desktop.compacting_since = Some(since);
                self.desktop.revision += 1;
                // A turn of its own; one in the middle of a turn is part of that.
                self.turn.is_closed |= !self.turn.has_rows;
            }
            "enteredReviewMode" => {
                self.turn.is_closed = true;
                self.turn.is_review = true;
            }
            _ => {}
        }
        self.note_order(item);
        self.recovered();
        self.queue.release_held();
    }

    pub(super) fn on_item_completed(&mut self, thread: &str, params: &Value) {
        let Some(item) = params.get("item") else {
            return;
        };
        let turn = text(params, "turnId").unwrap_or_default();
        self.note_subagent(thread, turn, item, true);
        let kind = text(item, "type").unwrap_or_default();
        let id = text(item, "id").unwrap_or_default();
        let known = self.threads.of(thread);
        known.waited.note("item/completed", params);
        let is_current = known.is_running(turn);
        let has_begun = known.open(turn, id).is_some();
        if is_current && !known.close_item(turn, item) {
            return;
        }
        if kind == "commandExecution" && self.running.ended(turn, item, self.now) {
            self.desktop.revision += 1;
        }
        if thread != self.main {
            self.subagent_does(thread, turn, item, !is_current);
            return;
        }
        if is_current && !has_begun {
            self.note_answer(item);
            self.item_begins(kind, item);
        }
        if kind == "contextCompaction" && self.desktop.compacting_since.take().is_some() {
            self.desktop.revision += 1;
        }
        self.drop_stream(turn, item);
        if !is_current {
            // A command that went on without its turn.
            self.draw_item(turn, item, true, Drawn::IfKnown);
            return;
        }
        self.draw_item(turn, item, false, Drawn::Now);
        self.note_plan(turn, item);
        self.note_question(turn, item);
        // Said in pieces, and with nothing in it in the end.
        let row = row_id(id, turn);
        let row = self
            .items
            .get(&row)
            .filter(|row| is_unsettled(&row.item.body));
        if let Some(row) = row.map(|row| row.item.id.clone()) {
            self.settle_rows([row], ToolState::Done, &CardState::Cancelled);
        }
        if kind == "userMessage" {
            self.note_read(item);
        }
    }

    /// `item/fileChange/patchUpdated`: the change as it stands so far.
    pub(super) fn on_patch(&mut self, thread: &str, params: &Value) {
        let turn = text(params, "turnId").unwrap_or_default();
        let id = text(params, "itemId").unwrap_or_default();
        let known = self.threads.of(thread);
        let has_changes = params.get("changes").is_some();
        let Some(item) = known.open_mut(turn, id).filter(|_| has_changes) else {
            return;
        };
        take_over(item, params, "changes");
        let item = item.clone();
        if thread == self.main {
            self.draw_item(turn, &item, false, Drawn::Now);
        } else {
            self.subagent_does(thread, turn, &item, false);
        }
    }

    /// Settles every row that is not over, and every card that waits.
    pub(super) fn settle_open_rows(&mut self, calls: ToolState, cards: &CardState) {
        let open: Vec<String> = self
            .items
            .iter()
            .filter(|entry| is_unsettled(&entry.item.body) || entry.is_waiting_card())
            .map(|entry| entry.item.id.clone())
            .collect();
        self.settle_rows(open, calls, cards);
    }

    pub(super) fn settle_rows(
        &mut self,
        rows: impl IntoIterator<Item = String>,
        calls: ToolState,
        cards: &CardState,
    ) {
        let now = self.now;
        for id in rows {
            self.change_item(&id, |entry| match &mut entry.item.body {
                ItemBody::Tool(call) if call.state == ToolState::Running => {
                    call.state = calls;
                    call.ended_at = Some(now);
                }
                ItemBody::Card(card) if card.state == CardState::Pending || is_starting(card) => {
                    card.state = cards.clone();
                }
                body @ (ItemBody::Assistant { .. } | ItemBody::Thinking { .. }) => {
                    let kind = BlockKind::of(body);
                    if let (
                        Some(kind),
                        ItemBody::Assistant {
                            text, text_total, ..
                        }
                        | ItemBody::Thinking {
                            text, text_total, ..
                        },
                    ) = (kind, &mut *body)
                    {
                        *body = kind.body(std::mem::take(text), *text_total, Some(now));
                    }
                }
                _ => {}
            });
        }
    }
}
