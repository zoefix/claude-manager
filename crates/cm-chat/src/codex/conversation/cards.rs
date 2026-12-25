//! Cards: what the server waits on the person for, in the conversation itself or in one of its
//! subagents. The first answer is the one the server gets, wherever it was given; whoever
//! answers here after it hears so, with the card as it now stands. What it does not wait for has
//! cards of its own ([`super::plan`], [`super::in_passing`]).

use std::collections::BTreeSet;

use cm_chat_proto::desktop::DesktopCardInput;
use cm_chat_proto::limits::bound_tool_input;
use cm_chat_proto::{
    Capability, Card, CardAnswer, CardState, ChatCommandResult, ChatItem, ItemBody, ToolState,
    ViewerKind, ViewerRef,
};
use serde_json::{Map, Value, json};

use super::CodexConversation;
use super::lines::Ask;
use super::timers::Purpose;
use crate::codex::approval::{Approval, Asked, Line, asked, on_the_card};
use crate::codex::wire::text;
use crate::conversation::items::Entry;
use crate::conversation::{CommandOutcome, CommandRefused, OwnCard};
use crate::translate::card_item_id;

/// The server asks again right after a thread was taken up.
const ASKED_AGAIN_MS: u64 = 5_000;

/// After a card's id: what this app says on it, by codes, for the desktop. The card itself says
/// the same to a phone.
pub const WORDS: &str = "/words";

/// A request that waits for the person, by the row of its card.
#[derive(Debug)]
struct Waiting {
    card: String,
    /// The server's id for the request.
    request: Value,
    thread: String,
    turn: String,
    approval: Approval,
    /// It was asked over a connection that is gone, and not again since.
    is_unasked: bool,
}

#[derive(Debug, Default)]
pub(super) struct Cards {
    waiting: Vec<Waiting>,
    /// Requests that were answered or withdrawn over this connection.
    settled: BTreeSet<String>,
}

impl Cards {
    /// The server asks what is still open again over the next connection, by the same ids.
    pub(super) fn connection_lost(&mut self) {
        self.settled.clear();
        for waiting in &mut self.waiting {
            waiting.is_unasked = true;
        }
    }

    pub(super) fn clear(&mut self) {
        self.waiting.clear();
        self.settled.clear();
    }

    pub(super) fn is_waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    fn get(&self, card: &str) -> Option<&Waiting> {
        self.waiting.iter().find(|waiting| waiting.card == card)
    }

    fn take(&mut self, is_it: impl Fn(&Waiting) -> bool) -> Vec<Waiting> {
        let (taken, left) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition(|waiting| is_it(waiting));
        self.waiting = left;
        taken
    }

    pub(super) fn bytes(&self) -> usize {
        self.waiting
            .iter()
            .map(|waiting| {
                waiting.card.len()
                    + waiting.thread.len()
                    + waiting.turn.len()
                    + crate::conversation::memory::value_bytes(&waiting.approval.input)
                    + crate::conversation::memory::value_bytes(&waiting.approval.words)
                    + 256
            })
            .sum()
    }
}

/// The server counts its requests from 0 whenever it starts: with their turn no two are one.
fn card_of(turn: &str, request: &Value) -> String {
    let id = request
        .as_str()
        .map_or_else(|| request.to_string(), str::to_owned);
    let id: String = id.chars().filter(|c| !c.is_control()).take(100).collect();
    card_item_id(&format!("{turn}-{id}"))
}

impl CodexConversation {
    pub(super) fn on_request(&mut self, id: &Value, method: &str, params: &Value) {
        if self.cards.settled.contains(&id.to_string()) {
            return;
        }
        let thread = text(params, "threadId").unwrap_or(&self.main).to_owned();
        let turn = text(params, "turnId").unwrap_or_default();
        let known = self.threads.get(&thread);
        let item = text(params, "itemId").and_then(|item| known?.open(turn, item));
        let agent = (thread != self.main).then(|| known.map_or("", |known| known.name.as_str()));
        let approval = match asked(method, params, item, agent) {
            Some(Asked::Card(approval)) => *approval,
            Some(Asked::Settled { result, notice }) => {
                self.cards.settled.insert(id.to_string());
                self.send_line(json!({ "id": id, "result": result }));
                if let Some(Line {
                    code, values, text, ..
                }) = notice
                {
                    let row = self.next_item_id("notice");
                    let words =
                        |(name, value): (String, Value)| Some((name, value.as_str()?.to_owned()));
                    let params = values.into_iter().filter_map(words).collect();
                    self.add_told_notice(row, code, params, Some(text));
                }
                return;
            }
            None => {
                self.cards.settled.insert(id.to_string());
                self.refuse_request(id);
                return;
            }
        };
        let of = if turn.is_empty() { &thread } else { turn };
        let card = card_of(of, id);
        let body = ItemBody::Card(Box::new(Card {
            ask: approval.ask.clone(),
            state: CardState::Pending,
            words: on_the_card(&approval.words),
        }));
        self.cards.take(|waiting| waiting.card == card);
        self.cards.waiting.push(Waiting {
            card: card.clone(),
            request: id.clone(),
            thread,
            turn: turn.to_owned(),
            approval,
            is_unasked: false,
        });
        self.desktop.revision += 1;
        if self.items.contains(&card) {
            // Asked again over a new connection: whatever was answered never came through.
            self.change_item(&card, |entry| entry.item.body = body);
            return;
        }
        let item = ChatItem {
            id: card,
            order: 0,
            at: self.now,
            fallback: None,
            body,
        };
        self.add_entry(Entry::new(item), false);
    }

    /// `serverRequest/resolved`: answered elsewhere, or withdrawn as its turn was stopped. One
    /// answered here is told so too.
    pub(super) fn on_resolved(&mut self, thread: &str, request: &Value) {
        self.cards.settled.insert(request.to_string());
        let gone = self
            .cards
            .take(|waiting| waiting.thread == thread && waiting.request == *request);
        self.withdraw(gone);
    }

    /// The turn of `thread` is over: nothing it asked waits any more.
    pub(super) fn cancel_cards(&mut self, thread: &str) {
        let gone = self.cards.take(|waiting| waiting.thread == thread);
        self.withdraw(gone);
    }

    /// The conversation, or one of its subagents, was taken up over a new connection.
    pub(super) fn await_asked_again(&mut self) {
        if self.cards.waiting.iter().any(|waiting| waiting.is_unasked) {
            self.start_timer(Purpose::Cards, ASKED_AGAIN_MS);
        }
    }

    /// What the server did not ask again over the new connection it does not wait for.
    pub(super) fn drop_unasked_cards(&mut self) {
        let gone = self.cards.take(|waiting| waiting.is_unasked);
        self.withdraw(gone);
    }

    fn withdraw(&mut self, gone: Vec<Waiting>) {
        let cards: Vec<String> = gone.into_iter().map(|waiting| waiting.card).collect();
        self.settle_rows(cards, ToolState::Stopped, &CardState::Cancelled);
    }

    pub(super) fn answer_card(
        &mut self,
        key: &str,
        viewer: &ViewerRef,
        kind: ViewerKind,
        granted: &[Capability],
        card: &str,
        answer: CardAnswer,
    ) -> CommandOutcome {
        let entry = self.items.get(card).ok_or(CommandRefused::NoCard)?;
        let ItemBody::Card(current) = &entry.item.body else {
            return Err(CommandRefused::NoCard);
        };
        if current.state != CardState::Pending {
            return Ok(ChatCommandResult::AlreadyAnswered {
                item: entry.item.clone(),
            });
        }
        if kind != ViewerKind::Desktop && !current.ask.is_answerable_by(granted) {
            return Err(CommandRefused::DesktopOnly);
        }
        if self.plans.is_asked_in(card) {
            return self.answer_plan(key, viewer, kind, answer);
        }
        if self.questions.is_open(card) {
            return self.answer_question(key, viewer, kind, card, answer);
        }
        let waiting = self.cards.get(card).ok_or(CommandRefused::NoCard)?;
        if !self.is_open() || waiting.is_unasked {
            // Nobody there hears it now; the server asks again.
            return Err(CommandRefused::NotReady);
        }
        let result = waiting
            .approval
            .answer(&answer)
            .ok_or(CommandRefused::AnswerMismatch)?;
        let reason = waiting.approval.reason_to_steer(&answer).map(str::to_owned);
        let (thread, turn) = (waiting.thread.clone(), waiting.turn.clone());
        let line = json!({ "id": waiting.request, "result": result });
        let answer = waiting.approval.kept(answer);
        self.cards.settled.insert(waiting.request.to_string());
        self.cards.take(|waiting| waiting.card == card);
        self.send_line(line);
        if let Some(reason) = reason.filter(|_| !turn.is_empty()) {
            let params = Map::from_iter([
                ("threadId".to_owned(), json!(thread)),
                ("expectedTurnId".to_owned(), json!(turn)),
                (
                    "input".to_owned(),
                    json!([{ "type": "text", "text": reason }]),
                ),
            ]);
            self.ask("turn/steer", params, Ask::Reason);
        }
        let state = CardState::Answered {
            answer,
            by: kind,
            at: self.now,
            viewer: Some(viewer.clone()),
            label: None,
        };
        self.change_item(card, |entry| {
            if let ItemBody::Card(card) = &mut entry.item.body {
                card.state = state;
            }
        });
        Ok(ChatCommandResult::Done)
    }

    pub(super) fn on_own_card(&mut self, own: OwnCard) {
        if self.is_ended() {
            return;
        }
        let Some(mut entry) = own.among(&self.items) else {
            return;
        };
        let id = entry.item.id.clone();
        if self.items.contains(&id) {
            self.change_item(&id, |there| there.item.body = entry.item.body);
        } else {
            entry.item.at = self.now;
            self.add_entry(entry, false);
        }
    }

    /// What the desktop draws the waiting cards from, oldest first, within `room` bytes.
    pub(super) fn card_inputs(&self, room: usize) -> Vec<DesktopCardInput> {
        let size_of = |card: &DesktopCardInput| {
            cm_chat_proto::limits::encoded_len(card).unwrap_or(usize::MAX)
        };
        let mut left = room;
        let mut cards = Vec::new();
        for waiting in &self.cards.waiting {
            let input = &waiting.approval.input;
            let mut card = DesktopCardInput {
                card: waiting.card.clone(),
                input: (!input.is_null()).then(|| bound_tool_input(input)),
                can_remember: waiting.approval.can_remember,
            };
            let mut size = size_of(&card);
            if size >= left {
                // Too much to give whole: the desktop draws it from the card's detail.
                card.input = None;
                size = size_of(&card);
            }
            if size >= left {
                break;
            }
            left -= size + 1;
            cards.push(card);
        }
        // Only in the room that is left: without them the card says the same in Chinese.
        for waiting in &self.cards.waiting[..cards.len()] {
            let words = &waiting.approval.words;
            if words.is_null() || bound_tool_input(words) != *words {
                continue;
            }
            let card = DesktopCardInput {
                card: format!("{}{WORDS}", waiting.card),
                input: Some(words.clone()),
                can_remember: false,
            };
            let size = size_of(&card);
            if size < left {
                left -= size + 1;
                cards.push(card);
            }
        }
        cards.extend(self.items.own_words(left));
        cards
    }
}
