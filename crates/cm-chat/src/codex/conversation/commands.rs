//! A viewer's commands: checked as [`crate::conversation::Conversation`] checks them, answered
//! once per key, then carried out. What the viewer reads of a refusal is the same.

use cm_chat_proto::limits::{MAX_QUEUE, MAX_VIEWER_NAME_CHARS, cut_chars};
use cm_chat_proto::{
    CannotSend, CardState, ChatAction, ChatCommandResult, ChatImage, ItemBody, RequestError,
    SendWhen, Timestamp, ViewerRef, ViewerRequest,
};

use super::CodexConversation;
use super::orders::needs_own_turn;
use super::send::Outgoing;
use super::stop::Why;
use crate::codex::in_passing;
use crate::conversation::keys::Kept;
use crate::conversation::queue::Entry;
use crate::conversation::{
    Checked, CommandOutcome, CommandRefused, PersonMessages, ViewerCommand, WantedSwitch,
};

/// Whose `send` it is.
#[derive(Debug, Clone, Copy)]
struct Sender {
    is_persons: bool,
    /// The daemon's own, for the next step.
    is_next_step: bool,
}

impl CodexConversation {
    pub(super) fn on_command(
        &mut self,
        given: ViewerCommand,
        is_next_step: bool,
    ) -> CommandOutcome {
        let ViewerCommand {
            viewer,
            kind,
            is_persons,
            capabilities,
            command,
            images,
            checked,
        } = given;
        command.validate()?;
        command.check_rights(&capabilities)?;
        if !self.goes_by(&command.chat) {
            return Err(CommandRefused::OtherChat);
        }
        match self.keys.result_of(&command.key, self.now) {
            Some(Kept::Result(result)) => return Ok(result),
            Some(Kept::Card(card)) => {
                // The card as it now stands; one memory let go of is gone for good.
                let item = self.items.get(&card).map(|entry| entry.item.clone());
                return item
                    .map(|item| ChatCommandResult::AlreadyAnswered { item })
                    .ok_or(CommandRefused::NoCard);
            }
            None => {}
        }
        if self.is_ended() || self.is_closing {
            return Err(CommandRefused::Ended);
        }
        if let Some(checked) = &checked {
            self.still_as_checked(checked, &command.action)?;
        }
        let outcome = match command.action {
            ChatAction::Send {
                text,
                images: ids,
                when,
            } => {
                let is_resolved = ids.len() == images.len()
                    && ids.iter().zip(&images).all(|(id, image)| *id == image.id);
                if !is_resolved {
                    return Err(RequestError::Invalid("images").into());
                }
                let from = Sender {
                    is_persons,
                    is_next_step,
                };
                self.send(&command.key, &text, images, when, from)
            }
            ChatAction::Stop => {
                self.stop_for_person();
                Ok(ChatCommandResult::Done)
            }
            ChatAction::Answer { card, answer } => {
                let viewer = bounded(viewer);
                self.answer_card(&command.key, &viewer, kind, &capabilities, &card, answer)
            }
            ChatAction::SetMode { mode, .. } => self.chosen(|controls| controls.set_mode(mode)),
            ChatAction::SetModel { model } => self.chosen(|controls| controls.set_model(&model)),
            ChatAction::SetEffort { level } => self.chosen(|controls| controls.set_effort(&level)),
            ChatAction::Unqueue {
                entry,
                is_back_to_box,
            } => self
                .unqueue(&entry)
                .map(|entry| {
                    if is_back_to_box {
                        ChatCommandResult::Withdrawn {
                            text: in_passing::shown(&entry.text).into_owned(),
                            images: entry.images,
                        }
                    } else {
                        ChatCommandResult::Done
                    }
                })
                .ok_or(CommandRefused::NoEntry),
            ChatAction::Retry => {
                if self.queue.is_head_failed() || self.queue.is_holding() {
                    self.queue.release();
                }
                Ok(ChatCommandResult::Done)
            }
        };
        if let Ok(result) = &outcome {
            self.keys.remember(&command.key, self.now, result);
        }
        outcome
    }

    /// Whether a command came under `key` within the hour: sent again it does nothing.
    pub fn has_taken(&mut self, now: Timestamp, key: &str) -> bool {
        self.keys.result_of(key, now).is_some()
    }

    /// Also by the names it had before the server gave it one.
    pub(super) fn goes_by(&self, chat: &cm_chat_proto::ChatRef) -> bool {
        self.chat == *chat || self.aliases.contains(chat)
    }

    /// A choice for the next turn: it needs no answer of the server's, and no idle moment.
    fn chosen(
        &mut self,
        choose: impl FnOnce(&mut crate::codex::controls::Controls) -> Result<(), CommandRefused>,
    ) -> CommandOutcome {
        choose(&mut self.controls)?;
        Ok(ChatCommandResult::Done)
    }

    /// `SwitchWhenIdle`: the conversation this one was opened from asks for its choice.
    pub(super) fn want_switch(&mut self, wanted: WantedSwitch) -> CommandOutcome {
        if self.is_ended() || self.is_closing {
            return Err(CommandRefused::Ended);
        }
        self.controls.want(wanted);
        Ok(ChatCommandResult::Done)
    }

    /// A command checked outside the engine is carried out only while the conversation still
    /// stands as the check saw it.
    fn still_as_checked(
        &self,
        checked: &Checked,
        action: &ChatAction,
    ) -> Result<(), CommandRefused> {
        let controls = self.controls.view();
        let switching_to = controls
            .switching
            .as_ref()
            .and_then(|switching| switching.mode);
        if controls.mode != checked.mode || switching_to != checked.switching_to {
            return Err(CommandRefused::ModeChanged);
        }
        let (Some(expected), ChatAction::Answer { card, .. }) = (&checked.card, action) else {
            return Ok(());
        };
        // One no longer waiting answers how it stands, whatever it asked.
        let waiting = self
            .items
            .get(card)
            .and_then(|entry| match &entry.item.body {
                ItemBody::Card(current) if current.state == CardState::Pending => {
                    Some(&current.ask)
                }
                _ => None,
            });
        match waiting {
            Some(ask) if ask != expected => Err(CommandRefused::CardChanged),
            _ => Ok(()),
        }
    }

    pub(super) fn queue_entry(&mut self, key: &str, text: &str, images: Vec<ChatImage>) -> Entry {
        Entry {
            id: self.next_item_id("queued"),
            key: key.to_owned(),
            text: text.to_owned(),
            images,
            is_failed: false,
            is_next_step: false,
            is_held: false,
            is_person: true,
            refusals: 0,
        }
    }

    /// While a turn runs a message waits in the queue, behind anything already there, so that
    /// messages reach the model in the order they were written; one for the next step goes ahead
    /// of those that wait for the turn's end.
    ///
    /// What waits for the person goes along with their next message. What a used-up limit keeps
    /// does with one they want sent now, or any once the limit is over; until then that waits
    /// with the rest. Nor does it go with what a plugin or the daemon sends.
    fn send(
        &mut self,
        key: &str,
        text: &str,
        images: Vec<ChatImage>,
        when: SendWhen,
        from: Sender,
    ) -> CommandOutcome {
        let is_now = when == SendWhen::Now;
        let is_busy = self.is_busy() || self.is_stopping_all();
        // The person says first how it goes on from a plan.
        let is_held = from.is_next_step && self.plans.is_waiting();
        let must_wait = is_busy || is_held || !self.is_open() || !self.queue.is_empty();
        let lets_go = self.limit.is_none() || (from.is_persons && (is_now || !self.is_limited()));
        if must_wait && self.queue.len() >= MAX_QUEUE {
            if is_now && lets_go {
                self.send_now();
            }
            return Err(CommandRefused::Busy(CannotSend::QueueFull));
        }
        let mut entry = self.queue_entry(key, text.trim(), images);
        entry.is_person = !from.is_next_step;
        let is_told_now = from.is_next_step || when == SendWhen::NextStep;
        entry.is_next_step =
            self.is_for_next_step(&entry) || (is_told_now && !needs_own_turn(&entry, &self.skills));
        entry.is_held = is_held;
        if !must_wait {
            self.begin_sending(Outgoing::alone(entry));
            return Ok(ChatCommandResult::Done);
        }
        if entry.is_person {
            self.queue.release_held();
        }
        let position = self.queue.push(entry);
        if lets_go && from.is_persons {
            self.queue.let_go();
        }
        if lets_go && (is_now || !is_busy) {
            self.send_now();
        }
        Ok(ChatCommandResult::Queued { position })
    }

    /// Whether a message of the person's goes to the model while it works, as an answer to what it
    /// asked in passing always does.
    pub(super) fn is_for_next_step(&self, entry: &Entry) -> bool {
        let is_told =
            self.person != PersonMessages::AfterTurn && !needs_own_turn(entry, &self.skills);
        is_told || in_passing::is_reply(&entry.text)
    }

    /// `TellNow`: what the person has waiting goes to the model while it works. What needs a turn
    /// of its own waits on, and so does what the turn does not take.
    pub(super) fn tell_now(&mut self) {
        let skills = &self.skills;
        self.queue.release();
        self.queue
            .bring_forward(|entry| needs_own_turn(entry, skills));
    }

    /// What the person says on a card goes as if they had typed it.
    pub(super) fn send_words(&mut self, key: &str, words: &str) -> CommandOutcome {
        let from = Sender {
            is_persons: true,
            is_next_step: false,
        };
        self.send(key, words, Vec::new(), SendWhen::Queue, from)
    }

    /// Sends what waits without waiting for the turn: one that runs is stopped, and once it is
    /// the queue goes on. With none the head goes now, also after it failed or was kept.
    fn send_now(&mut self) {
        if self.is_open() && self.is_turn_running() {
            if !self.queue.is_head_next_step() {
                self.queue.release();
            }
            self.stop(Why::Message);
        } else if self.going.is_none() || !self.is_open() {
            self.queue.release();
        }
    }

    /// Takes one out of the queue. What a failed one kept back goes when a turn that runs ends;
    /// with none to end it waits for the person, as that one did.
    fn unqueue(&mut self, id: &str) -> Option<Entry> {
        let (index, entry) = self.queue.remove(id)?;
        self.keys.withdraw(&entry.key, self.now);
        self.take_back_answer(&entry.text);
        let goes_later = self.is_busy();
        if entry.is_failed && !entry.is_next_step && (!goes_later || self.limit.is_some()) {
            self.queue.hold_from(index);
        }
        Some(entry)
    }
}

/// A viewer as the others are told of it: a phone's name within its limit.
fn bounded(mut viewer: ViewerRef) -> ViewerRef {
    viewer.name = viewer
        .name
        .map(|name| cut_chars(&name, MAX_VIEWER_NAME_CHARS).to_owned());
    viewer
}
