//! A person's messages the server has taken and the model has not read: put into a turn that runs
//! they are read at its next step, and until then viewers see them as handed over. In a
//! conversation whose person is answered at once the turn is stopped for one that stays unread.

use cm_chat_proto::{QueuedMessage, QueuedStage, Timestamp, TurnEndReason, notice};
use serde_json::Value;

use super::CodexConversation;
use super::emit::preview_of;
use super::send::{Outgoing, words_of};
use super::stop::Why;
use super::timers::Purpose;
use crate::codex::wire::text;
use crate::conversation::PersonMessages;

/// Unread this long after the server took it: the turn is stopped.
const REACH_MS: u64 = 12_000;
/// While a card waits, or the server compacts, nothing is done to the turn.
const REACH_AGAIN_MS: u64 = 5_000;

#[derive(Debug, Clone)]
pub(super) struct Steered {
    pub(super) sent: Outgoing,
    /// When the server took it.
    at: Timestamp,
    /// The engine before this one gave it to the server: for which turn is not known.
    pub(super) is_restored: bool,
}

impl Steered {
    pub(super) fn new(sent: Outgoing, at: Timestamp) -> Self {
        Self {
            sent,
            at,
            is_restored: false,
        }
    }

    pub(super) fn restored(sent: Outgoing, at: Timestamp) -> Self {
        Self {
            is_restored: true,
            ..Self::new(sent, at)
        }
    }

    /// It waits inside the turn that runs, rather than having begun it.
    fn is_unread(&self) -> bool {
        (self.sent.is_steer || self.is_restored) && !self.sent.is_read
    }
}

impl CodexConversation {
    /// The turn that runs takes what goes next.
    pub(super) fn takes_steer(&self) -> bool {
        self.active_turn().is_some()
            && self.queue.is_head_next_step()
            && !self.turn.is_closed
            && !self.turn.refuses_steer
    }

    /// The conversation's own turn, once it runs at the server.
    pub(super) fn active_turn(&self) -> Option<&str> {
        let running = self.threads.get(&self.main)?.turn.as_ref()?;
        running.active.as_deref()
    }

    /// The message sent under `key` began the turn. Another one of ours that was to begin one
    /// goes into that.
    pub(super) fn opened_by(&mut self, key: &str) {
        let steered = self.steered.iter_mut().map(|steered| &mut steered.sent);
        for sent in self.going.iter_mut().chain(steered) {
            sent.is_steer |= sent.is_sent && !sent.is_read && sent.key() != key;
        }
    }

    /// The engine before this one gave the server the message of `key`, and nobody heard more.
    pub(super) fn is_restored(&self, key: &str) -> bool {
        let is_it = |one: &Steered| one.is_restored && !one.sent.is_read && one.sent.key() == key;
        self.steered.iter().any(is_it)
    }

    /// What the server has taken and nobody heard to be in the conversation.
    pub(super) fn not_read(&self) -> impl Iterator<Item = &Outgoing> {
        let steered = self.steered.iter().map(|steered| &steered.sent);
        steered.filter(|sent| !sent.is_read)
    }

    pub(super) fn unread(&self) -> impl Iterator<Item = &Outgoing> {
        self.steered
            .iter()
            .filter(|steered| steered.is_unread())
            .map(|steered| &steered.sent)
    }

    /// A message of the person's was handed over and is not read yet.
    pub(super) fn has_unread(&self) -> bool {
        self.unread().any(Outgoing::is_persons)
    }

    /// The person's messages that were handed over, as viewers see them.
    pub(super) fn steered_view(&self) -> Vec<QueuedMessage> {
        let main = &self.main;
        let stage = if self.desktop.compacting_since.is_some() {
            QueuedStage::Compacting
        } else if self.is_stopping(main) {
            QueuedStage::Interrupting
        } else {
            QueuedStage::Handed
        };
        self.unread()
            .filter(|sent| sent.yes.is_none())
            .flat_map(|sent| &sent.entries)
            .filter(|entry| entry.is_person)
            .map(|entry| QueuedMessage {
                id: entry.id.clone(),
                key: entry.key.clone(),
                text: preview_of(&entry.text),
                images: entry.images.clone(),
                is_failed: false,
                stage: Some(stage),
            })
            .collect()
    }

    /// The turn that runs has no message in it yet: the first the engine before gave the server
    /// may be the one that began it.
    pub(super) fn first_restored_may_open(&mut self) {
        let mut unread = self.steered.iter_mut().filter(|one| !one.sent.is_read);
        if let Some(first) = unread.next().filter(|first| first.is_restored) {
            first.sent.is_steer = false;
        }
    }

    /// The server took a message for the turn that runs.
    pub(super) fn was_taken(&mut self) {
        if !self.is_turn_running() {
            // That was over by then, and nobody reads it there.
            self.take_back_steered(None);
            return;
        }
        if self.person == PersonMessages::AtOnce
            && self.has_unread()
            && !self.timers.is_waiting(&Purpose::Reach)
        {
            self.start_timer(Purpose::Reach, REACH_MS);
        }
    }

    /// `userMessage`: one of ours stands in the conversation from now on.
    pub(super) fn note_read(&mut self, item: &Value) {
        if let Some(key) = text(item, "clientId").filter(|key| !key.is_empty()) {
            self.server_has(key, &words_of(item));
        }
        self.turn_has_come();
        if !self.has_unread() {
            self.timers.cancel(&Purpose::Reach);
        }
    }

    /// The turn is over, `ended` as it did if that is known: what was handed over and not read
    /// goes first of what waits. The server keeps no trace of one that was to begin the turn when
    /// that is stopped right away: whoever stopped it decides whether it goes again.
    pub(super) fn take_back_steered(&mut self, ended: Option<TurnEndReason>) {
        self.timers.cancel(&Purpose::Reach);
        let has_unread = self.not_read().next().is_some();
        let turned_away = self.turn.turned_away.take().filter(|_| has_unread);
        if let Some(why) = &turned_away {
            self.add_notice(notice::SUBMIT_FAILED, why);
        }
        let steered = std::mem::take(&mut self.steered);
        for Steered {
            sent, is_restored, ..
        } in steered.into_iter().rev()
        {
            match ended {
                _ if sent.is_read => {}
                // An order is over with its turn, whatever that came to.
                Some(_) if sent.order.is_some() && !is_restored => {}
                _ if sent.order.is_some() => self.hold_back(sent),
                _ if turned_away.is_some() => self.put_back(sent, true),
                Some(TurnEndReason::Stopped) if !sent.is_steer && !self.turn.is_for_person => {
                    self.hold_back(sent);
                }
                None | Some(TurnEndReason::Stopped) => self.put_back(sent, false),
                Some(_) => {
                    let is_failed = !sent.is_steer && !is_restored;
                    self.put_back(sent, is_failed);
                }
            }
        }
    }

    pub(super) fn reach_timed_out(&mut self) {
        let oldest = self
            .steered
            .iter()
            .filter(|steered| steered.is_unread() && steered.sent.is_persons())
            .map(|steered| steered.at)
            .min();
        let Some(oldest) = oldest else { return };
        let is_held = self.cards.is_waiting() || self.desktop.compacting_since.is_some();
        let waited = crate::conversation::turn::millis_between(oldest, self.now);
        if is_held {
            self.start_timer(Purpose::Reach, REACH_AGAIN_MS);
        } else if waited < REACH_MS {
            self.start_timer(Purpose::Reach, REACH_MS - waited);
        } else {
            self.stop(Why::Message);
        }
    }

    pub(super) fn steered_bytes(&self) -> usize {
        let sent = self.steered.iter().map(|steered| &steered.sent);
        sent.chain(&self.going).map(Outgoing::bytes).sum()
    }
}
