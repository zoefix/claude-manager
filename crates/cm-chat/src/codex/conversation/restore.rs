//! What waits, whole, for the next engine of the conversation, and the used-up limit it is kept
//! for. Messages of the conversation are known to the server by their keys, so that one in its
//! history is not sent a second time ([`super::history`]). One it was given and that is not there
//! may come to be yet: the next engine waits for it as this one would have.

use cm_chat_proto::desktop::DesktopUsageLimit;
use cm_chat_proto::limits::is_valid_key;
use cm_chat_proto::{ChatCommandResult, Timestamp, TurnEndReason};

use super::CodexConversation;
use super::send::Outgoing;
use super::steer::Steered;
use crate::codex::{CodexEffects, CodexWaiting, in_passing};
use crate::conversation::queue::Entry;
use crate::conversation::{SendState, WaitingMessage, WithdrawnKey};

impl CodexConversation {
    /// What the server took and the model has not read, what is on its way, and the queue. A yes
    /// to a plan is no message to keep: should it not get through, the plan asks again.
    pub(super) fn unread_entries(&self) -> impl Iterator<Item = &Entry> {
        let going = self.going.iter().filter(|going| !going.is_read);
        self.not_read()
            .chain(going)
            .filter(|sent| sent.yes.is_none())
            .flat_map(|sent| &sent.entries)
            .chain(self.queue.entries())
    }

    /// What to keep for the next engine, oldest first, whole. The daemon follows by itself what
    /// it handed over.
    pub fn waiting(&self) -> Vec<CodexWaiting> {
        let handed = self.unread_entries().filter(|entry| entry.is_person);
        let waiting = self.queue.entries().iter().filter(|entry| !entry.is_person);
        let kept = handed.chain(waiting).map(|entry| CodexWaiting {
            message: WaitingMessage::from(entry),
            is_handed: self.is_handed(&entry.key),
        });
        kept.collect()
    }

    /// Whether the server was given the message of `key` and nobody heard more of it.
    fn is_handed(&self, key: &str) -> bool {
        let going = self.going.iter().filter(|going| going.is_sent);
        let mut given = self.not_read().chain(going);
        self.handed.contains(key)
            || given.any(|sent| sent.entries.iter().any(|entry| entry.key == key))
    }

    /// The conversation ends here with what the server was given still unread.
    pub(super) fn keep_handed(&mut self) {
        let going = self.going.iter();
        let going = going.filter(|going| going.is_sent && !going.is_read);
        let given = self.not_read().chain(going).flat_map(|sent| &sent.entries);
        self.handed = given.map(|entry| entry.key.clone()).collect();
    }

    /// The conversation's own turn that runs, by the server's id, for the next engine: also once
    /// the relay is gone or the conversation has ended here, as the turn may go on at the server.
    pub fn running_turn(&self) -> Option<&str> {
        self.last_turn.as_deref()
    }

    /// What Codex has not taken yet, oldest first, as people read it.
    pub fn untaken(&self) -> Vec<WaitingMessage> {
        let untaken = self.unread_entries().map(|entry| WaitingMessage {
            text: in_passing::shown(&entry.text).into_owned(),
            ..WaitingMessage::from(entry)
        });
        untaken.collect()
    }

    /// What became of the `send` under `key`.
    pub fn send_state(&mut self, now: Timestamp, key: &str) -> SendState {
        if self.queue_view().iter().any(|entry| entry.key == key) {
            return SendState::Waiting;
        }
        match self.keys.is_withdrawn(key, now) {
            None => SendState::Unknown,
            Some(true) => SendState::Withdrawn,
            Some(false) => SendState::Taken,
        }
    }

    /// What to keep for the next engine of the messages taken back within the hour, oldest first.
    pub fn withdrawn(&mut self, now: Timestamp) -> Vec<WithdrawnKey> {
        self.keys.withdrawn(now)
    }

    /// Goes on with those the engine before kept: whoever asks is still told so, and none goes
    /// when its `send` is repeated.
    pub fn take_up_withdrawn(&mut self, now: Timestamp, kept: Vec<WithdrawnKey>) {
        for WithdrawnKey { key, at } in kept {
            if is_valid_key(&key) {
                self.keys.withdraw(&key, at.min(now));
            }
        }
    }

    /// Takes back what waited when the conversation was last stopped, behind anything waiting
    /// now, also past what a `send` may queue. They go once the conversation is open and free,
    /// or, held or kept for a used-up `limit`, once the person sends them. One the server was
    /// given goes only if it does not have it after all. `turn` is the [`Self::running_turn`] of
    /// the engine before: that it went to its end meanwhile is told as if it did now.
    pub fn restore(
        &mut self,
        now: Timestamp,
        waiting: Vec<CodexWaiting>,
        turn: Option<String>,
        limit: Option<DesktopUsageLimit>,
        is_unseen: bool,
    ) -> CodexEffects {
        self.now = now;
        if self.is_ended() {
            return self.take_effects();
        }
        if !self.link.has_taken_up && self.last_turn.is_none() {
            self.last_turn = turn;
        }
        let is_alone = !self.queue.entries().iter().any(|entry| entry.is_person);
        for CodexWaiting { message, is_handed } in waiting {
            if !message.is_sound() || self.keys.result_of(&message.key, now).is_some() {
                // Nothing to send, or the server has it already.
                continue;
            }
            let mut entry = self.queue_entry(&message.key, message.text.trim(), message.images);
            entry.is_next_step = self.is_for_next_step(&entry);
            if is_handed {
                self.keys
                    .remember(&message.key, now, &ChatCommandResult::Done);
                self.steered
                    .push(Steered::restored(Outgoing::given(entry), now));
                continue;
            }
            entry.is_failed = message.is_held && limit.is_none() && !entry.is_next_step;
            let position = self.queue.push(entry);
            // Whoever sent it may not have heard that it was taken, and sends it again.
            let taken = ChatCommandResult::Queued { position };
            self.keys.remember(&message.key, now, &taken);
        }
        self.note_unread_answers();
        if self.is_open() && self.active_turn().is_none() && self.not_read().next().is_some() {
            self.await_arrival();
        }
        self.turn.has_unseen_end |= is_unseen;
        if limit.is_some() {
            self.keep_for(limit);
            if is_alone || self.is_limited() {
                self.queue.hold();
            }
        }
        self.pump();
        self.ask_about_plan();
        self.refresh();
        self.take_effects()
    }

    /// A turn ended, by `limit` if one was used up: what waits is kept for the person then, as
    /// sent on it would only fail in its turn. One that went through says that it is over.
    pub(super) fn follow_limit(&mut self, reason: TurnEndReason, limit: Option<DesktopUsageLimit>) {
        if limit.is_some() {
            self.queue.hold();
            self.keep_for(limit);
        } else if reason == TurnEndReason::Done
            && let Some(kept) = self.limit.clone()
        {
            let over = kept.resets_at.map_or(self.now, |at| at.min(self.now));
            self.keep_for(Some(DesktopUsageLimit {
                resets_at: Some(over),
                ..kept
            }));
        }
    }

    fn keep_for(&mut self, limit: Option<DesktopUsageLimit>) {
        if self.limit != limit {
            self.desktop.revision += 1;
            self.limit = limit;
        }
    }

    /// Nothing is kept once the person sent it or took it back.
    pub(super) fn settle_limit(&mut self) {
        if !self.queue.is_holding() {
            self.keep_for(None);
        }
    }

    /// Whether a message sent now would only fail: it waits behind those kept. Not known when it
    /// is over, the person's next message tries.
    pub(super) fn is_limited(&self) -> bool {
        let resets_at = self.limit.as_ref().and_then(|limit| limit.resets_at);
        resets_at.is_some_and(|at| at > self.now)
    }

    /// The limit messages wait for, for the desktop and for a restart.
    pub fn usage_limit(&self) -> Option<&DesktopUsageLimit> {
        self.limit.as_ref()
    }
}
