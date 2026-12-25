//! What the service keeps of a conversation across a restart (`stage2.md`, daemon 重新啟動):
//! the messages waiting in its queue, whole, the keys of those taken back, and whether the last
//! turn's end went unseen, or never came. ［繼續］ starts a conversation again with `--resume`
//! and hands them back: what waits goes once it is free.

use cm_chat_proto::desktop::DesktopUsageLimit;
use cm_chat_proto::limits::{MAX_IMAGES, MAX_SEND_CHARS, is_valid_key};
use cm_chat_proto::{ChatCommandResult, ChatImage, Timestamp, notice};
use serde::{Deserialize, Serialize};

use super::queue::Entry;
use super::{Conversation, Effects, PersonMessages};

/// A message waiting to be sent, whole, as the service keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingMessage {
    /// The key of the `send` that queued it.
    pub key: String,
    pub text: String,
    pub images: Vec<ChatImage>,
    /// It goes only once the person sends it again, and so does what stands behind it.
    pub is_held: bool,
}

/// A message taken back out of the queue, as the service keeps it: only that it went nowhere.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WithdrawnKey {
    /// The key of the `send` that queued it.
    pub key: String,
    /// The hour a key is known for counts from then.
    pub at: Timestamp,
}

impl From<&Entry> for WaitingMessage {
    fn from(entry: &Entry) -> Self {
        Self {
            key: entry.key.clone(),
            text: entry.text.clone(),
            images: entry.images.clone(),
            is_held: entry.is_failed && !entry.is_next_step,
        }
    }
}

impl WaitingMessage {
    /// What a `send` would have queued: a key, and words or images within their limits.
    pub(crate) fn is_sound(&self) -> bool {
        let text = self.text.trim();
        is_valid_key(&self.key)
            && text.chars().count() <= MAX_SEND_CHARS
            && self.images.len() <= MAX_IMAGES
            && (!text.is_empty() || !self.images.is_empty())
    }
}

impl Conversation {
    /// What to keep for a restart, oldest first, whole: what was entered and is on no record yet,
    /// for the person to send again, their messages that were handed over during a turn and not
    /// read, the one going in now and the queue. The daemon follows by itself what it handed over.
    pub fn waiting(&self) -> Vec<WaitingMessage> {
        if let Some(successor) = &self.successor {
            return successor.waiting();
        }
        let entered = self.delivery.unrecorded.entries().enumerate();
        entered
            .map(|(index, entry)| WaitingMessage {
                is_held: index == 0,
                ..WaitingMessage::from(entry)
            })
            .chain(
                self.reach
                    .entries()
                    .chain(self.delivery.going())
                    .filter(|entry| entry.is_person)
                    .chain(self.queue.entries())
                    .map(WaitingMessage::from),
            )
            .collect()
    }

    /// What Claude has not taken yet, oldest first: what was handed to it during a turn and is
    /// followed until it is read, the message going in now, until its Enter, and the queue. What
    /// a conversation's daemon-side callers read as waiting: a message the box was filling has
    /// not reached Claude Code.
    pub fn untaken(&self) -> Vec<WaitingMessage> {
        if let Some(successor) = &self.successor {
            return successor.untaken();
        }
        self.reach
            .entries()
            .chain(self.delivery.going())
            .chain(self.queue.entries())
            .map(WaitingMessage::from)
            .collect()
    }

    /// What to keep for a restart of the messages taken back within the hour, oldest first.
    pub fn withdrawn(&mut self, now: Timestamp) -> Vec<WithdrawnKey> {
        match &mut self.successor {
            Some(successor) => successor.withdrawn(now),
            None => self.keys.withdrawn(now),
        }
    }

    /// Goes on with those a restart kept: whoever asks is still told so, and none goes when its
    /// `send` is repeated.
    pub fn take_up_withdrawn(&mut self, now: Timestamp, kept: Vec<WithdrawnKey>) {
        for WithdrawnKey { key, at } in kept {
            if is_valid_key(&key) {
                self.keys.withdraw(&key, at.min(now));
            }
        }
    }

    /// Whether the last turn did not finish: it runs, or what the conversation ran on ended under
    /// it and none began since.
    pub fn is_turn_unfinished(&self) -> bool {
        match &self.successor {
            Some(successor) => successor.is_turn_unfinished(),
            None => self.turn.is_unfinished() || self.turn.was_cut_off,
        }
    }

    /// A turn ran as what the conversation runs on ended under it: nothing of that goes on, and
    /// the log says so before anything else.
    pub fn note_interrupted(&mut self, now: Timestamp) -> Effects {
        self.now = now;
        self.turn.was_cut_off = true;
        self.add_notice(notice::TURN_INTERRUPTED, "");
        self.take_effects()
    }

    /// Takes back what waited when the conversation was last stopped, behind anything waiting
    /// now, also past what a `send` may queue: what was going in comes on top of a full queue. A
    /// message unlike any a `send` queues is left out. They go once the session is free, or, held
    /// or kept for a used-up `limit`, once the person sends them.
    pub fn restore(
        &mut self,
        now: Timestamp,
        waiting: Vec<WaitingMessage>,
        limit: Option<DesktopUsageLimit>,
        is_unseen: bool,
    ) -> Effects {
        self.now = now;
        if let Some(successor) = &mut self.successor {
            // Its log is handed out once it is named, as `forward` does.
            let theirs = successor.restore(now, waiting, limit, is_unseen);
            let mut effects = self.take_effects();
            effects.requests.extend(theirs.requests);
            return effects;
        }
        if self.is_ended() {
            return self.take_effects();
        }
        let has_said = |entry: &Entry| entry.is_person && !entry.is_command();
        let is_alone = !self.queue.entries().iter().any(has_said);
        for message in waiting.into_iter().filter(WaitingMessage::is_sound) {
            let mut entry = self.queue_entry(&message.key, message.text.trim(), message.images);
            entry.is_next_step = self.person != PersonMessages::AfterTurn;
            // What a limit keeps is that limit's to hold (`restore_limit`).
            entry.is_failed = message.is_held && limit.is_none() && !entry.is_next_step;
            let position = self.queue.push(entry);
            // Whoever sent it may not have heard that it was taken, and sends it again.
            let taken = ChatCommandResult::Queued { position };
            self.keys.remember(&message.key, now, &taken);
        }
        self.turn.has_unseen_end |= is_unseen;
        self.restore_limit(limit, is_alone);
        self.pump();
        self.go_on_switching();
        self.refresh();
        self.take_effects()
    }
}
