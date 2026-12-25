//! `/compact` and `/review` on their way: each is a request of its own that begins a turn, as a
//! message does. The server runs it on the settings the conversation has there, so what the next
//! turn is to run on is told first. Neither goes while a turn runs: the server would stop that for
//! it.

use serde_json::{Map, Value, json};

use super::CodexConversation;
use super::lines::Ask;
use crate::codex::slash::{self, Order, Skills};
use crate::conversation::queue::Entry;

/// How far an order has come before the server is given it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Moment {
    /// Another turn began meanwhile: it waits for the end of that.
    Later,
    Now,
}

/// What a message has the server do. With pictures it is words.
pub(super) fn order_in(entry: &Entry) -> Option<Order> {
    if !entry.images.is_empty() {
        return None;
    }
    slash::order_of(&entry.text)
}

/// Whether only a turn of its own has the server do what `entry` says: an order, or a skill. Of a
/// skill the model is given nothing in the middle of a turn, and nobody says so.
pub(super) fn needs_own_turn(entry: &Entry, skills: &Skills) -> bool {
    order_in(entry).is_some() || skills.picked(&entry.text).is_some()
}

impl CodexConversation {
    /// The order on its way that the server was not given yet, and whether it may be.
    fn next_order(&self) -> Option<(Order, Moment)> {
        let going = self.going.as_ref().filter(|going| !going.is_sent)?;
        let moment = if self.is_turn_running() {
            Moment::Later
        } else {
            Moment::Now
        };
        Some((going.order.clone()?, moment))
    }

    /// Tells the server what the order on its way is to run on. A mode made stricter must hold
    /// for it, so it goes only once the server has taken that ([`Self::on_order_prepared`]).
    pub(super) fn prepare_order(&mut self) {
        match self.next_order() {
            None => return,
            Some((_, Moment::Later)) => {
                self.take_back_going(false);
                return;
            }
            Some((_, Moment::Now)) => {}
        }
        let mut params = self.next_turn_settings();
        params.insert("threadId".to_owned(), json!(self.main));
        self.ask("thread/settings/update", params, Ask::PrepareOrder);
    }

    pub(super) fn on_order_prepared(&mut self, outcome: Result<&Value, &Value>) {
        // It may have been taken back since.
        let Some((order, moment)) = self.next_order() else {
            return;
        };
        if let Err(error) = outcome {
            self.not_taken(error);
            return;
        }
        if moment == Moment::Later {
            self.take_back_going(false);
            return;
        }
        if let Some(going) = &mut self.going {
            going.is_sent = true;
        }
        let mut params = Map::from_iter([("threadId".to_owned(), json!(self.main))]);
        let method = match order {
            Order::Compact => "thread/compact/start",
            Order::Review(target) => {
                params.insert("target".to_owned(), target.official());
                "review/start"
            }
        };
        self.ask(method, params, Ask::Send);
    }

    /// `item` begins in the turn that runs: an order of ours that comes to that was carried out.
    pub(super) fn note_order(&mut self, item: &Value) {
        let steered = self.steered.iter_mut().map(|steered| &mut steered.sent);
        for sent in self.going.iter_mut().chain(steered) {
            let order = sent.order.as_ref().filter(|_| sent.is_sent);
            sent.is_read |= order.is_some_and(|order| order.is_begun_by(item));
        }
    }
}
