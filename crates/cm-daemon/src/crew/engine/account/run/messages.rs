//! Messages on their way into a member's conversation.

use std::sync::Arc;

use cm_proto::chat::limits::MAX_OTHER_CHARS;
use cm_proto::chat::{
    CardAnswer, ChatAction, ChatCommand, QuestionAnswer, QueuedMessage, SendWhen,
};
use cm_proto::{ApiError, ErrorCode};
use tokio::time::Instant;

use super::super::super::{End, Message, Output, Start, ends, frame};
use super::super::sent::{Held, Sent};
use super::super::turns::Question;
use super::held::IN_TERMINAL;
use super::{MESSAGE_INTERRUPT_WAIT, PICTURES_WAIT, Run, SETTLE, TAKEN_AFTER, key};
use crate::chat::Viewer;

/// What answers a question dialog when the words do not fit into one: they follow.
const ANSWER_FOLLOWS: &str = "The answer is in the message that follows.";

impl Run<'_> {
    pub(super) async fn begin(&mut self) -> Option<End> {
        let first = match &self.spec.start {
            Start::Fresh { prompt } => Held::words(prompt),
            Start::Resume {
                message: Some(message),
                ..
            } => Held::message(message.clone(), false),
            Start::Resume { message: None, .. } => Held::words(frame::CONTINUE),
        };
        self.held.push_front(first);
        self.deliver().await
    }

    pub(super) async fn message(&mut self, message: Message, interrupt: bool) -> Option<End> {
        if self.pause_at.is_some() {
            // Not read: it goes with the next start.
            return None;
        }
        self.held.push_back(Held::message(message, interrupt));
        if self.waits_for.as_deref() == Some(IN_TERMINAL) {
            // It waits for the terminal, which whoever sent it hears again.
            self.tell_hold().await;
        }
        self.deliver().await
    }

    /// Puts what is held into the conversation, in order, as far as it takes it; the conversation
    /// keeps it until Claude Code can.
    pub(super) async fn deliver(&mut self) -> Option<End> {
        while let Some(mut held) = self.held.pop_front() {
            let error = match self.give(&mut held).await {
                Ok(()) => {
                    self.has_begun = true;
                    continue;
                }
                Err(error) => error,
            };
            if error.code == ErrorCode::Busy {
                // Its box is held, or its queue full: again in a moment.
                self.held.push_front(held);
                return None;
            }
            tracing::warn!(task = self.spec.task, code = %error.code, "a member's conversation did not take its words");
            let Some(id) = held.id else {
                return Some(End::CannotStart {
                    detail: ends::detail(&error.message),
                });
            };
            self.say(Output::Undelivered {
                id,
                reason: error.message,
            })
            .await;
            if !self.held.is_empty() {
                continue;
            }
            if !self.has_begun {
                // What it was to go on with: it goes on without.
                self.held.push_back(Held::words(frame::CONTINUE));
            } else if !self.is_turn_on && self.sent.is_empty() && self.turn_over.is_none() {
                // The message would have begun a turn: there is none.
                self.turn_over = Some((Instant::now() + SETTLE, None));
            }
        }
        None
    }

    async fn give(&mut self, held: &mut Held) -> Result<(), ApiError> {
        let images = Arc::clone(&self.launched.chat);
        let instance = self.chat.instance;
        held.hold_pictures(|picture| images.images.hold(instance, picture.data.to_vec()).ok());
        if !held.interrupt
            && let Some(question) = self.asked.clone()
            && self.answer(&question, held).await?
        {
            return Ok(());
        }
        match self.put_in(held).await {
            Err(error) if error.code != ErrorCode::Busy && !held.images.is_empty() => {
                held.lose_pictures();
                self.put_in(held).await
            }
            put => put,
        }
    }

    async fn put_in(&mut self, held: &Held) -> Result<(), ApiError> {
        let chat = Arc::clone(&self.launched.chat);
        let live = Arc::clone(&self.launched.live);
        let key = key();
        let text = held.sent_text();
        let images = held.images.clone();
        if held.interrupt {
            let command = ChatCommand {
                chat: live.chat(),
                key: key.clone(),
                action: ChatAction::Send {
                    text,
                    images,
                    when: SendWhen::Now,
                },
                viewer: None,
            };
            chat.command(&Viewer::daemon(), command).await?;
            if self.is_turn_on {
                self.interrupted(MESSAGE_INTERRUPT_WAIT);
            }
        } else {
            chat.tell_as_daemon(&live, key.clone(), text, images)
                .await?;
        }
        self.owes_turn |= !self.is_in_turn;
        self.sent.push(Sent::new(key, held.clone()));
        Ok(())
    }

    /// Answers Claude Code's question dialog with `held`, the same to each of its questions;
    /// `false`: the dialog holds too little for it, or is gone, and the words go as a message.
    async fn answer(&mut self, question: &Question, held: &Held) -> Result<bool, ApiError> {
        let words = held.answer.as_str();
        let is_option = question.options.iter().any(|option| option == words);
        let fits =
            held.images.is_empty() && !words.is_empty() && words.chars().count() <= MAX_OTHER_CHARS;
        let answer = if is_option {
            QuestionAnswer {
                labels: vec![words.to_owned()],
                other: None,
            }
        } else {
            QuestionAnswer {
                labels: Vec::new(),
                other: Some(if fits { words } else { ANSWER_FOLLOWS }.to_owned()),
            }
        };
        let command = ChatCommand {
            chat: self.launched.live.chat(),
            key: key(),
            action: ChatAction::Answer {
                card: question.card.clone(),
                answer: CardAnswer::Question {
                    answers: vec![answer; question.count],
                    is_skipped: false,
                },
            },
            viewer: None,
        };
        match self.launched.chat.command(&Viewer::daemon(), command).await {
            Ok(_) => {}
            Err(error) if error.code == ErrorCode::Busy => return Err(error),
            Err(error) => {
                tracing::info!(task = self.spec.task, code = %error.code, "a member's question was not answered; the words go in as a message");
                self.asked = None;
                return Ok(false);
            }
        }
        self.asked = None;
        if !is_option && !fits {
            return Ok(false);
        }
        if let Some(id) = held.id.clone() {
            self.say(Output::Delivered { id }).await;
        }
        Ok(true)
    }

    /// Pictures that do not attach hold up everything after them: tried again for a while, then
    /// the words go alone.
    pub(super) async fn queue_changed(&mut self, queue: &[QueuedMessage]) -> Option<End> {
        let head = queue
            .iter()
            .find(|entry| entry.is_failed && !entry.images.is_empty())?;
        let at = self.sent.iter().position(|sent| sent.key == head.key)?;
        let now = Instant::now();
        let is_refused = std::mem::take(&mut self.is_picture_refused);
        if self.sent[at].failed_at.is_none() && !is_refused {
            return None;
        }
        let failed_at = *self.sent[at].failed_at.get_or_insert(now);
        if now.duration_since(failed_at) < PICTURES_WAIT {
            return None;
        }
        let command = ChatCommand {
            chat: self.launched.live.chat(),
            key: key(),
            action: ChatAction::Unqueue {
                entry: head.id.clone(),
                is_back_to_box: false,
            },
            viewer: None,
        };
        let chat = Arc::clone(&self.launched.chat);
        // On its way in again: another try.
        chat.command(&Viewer::daemon(), command).await.ok()?;
        let mut held = self.sent.remove(at).held;
        tracing::info!(
            task = self.spec.task,
            "a member's pictures did not attach; its words go alone"
        );
        held.lose_pictures();
        self.held.push_front(held);
        self.deliver().await
    }

    pub(super) async fn taken(&mut self, sent: Sent) {
        if !self.has_session {
            // Its record is there from now on.
            self.has_session = true;
            let session = self.chat.session.clone();
            self.say(Output::Session(session)).await;
        }
        for id in std::mem::take(&mut self.carried) {
            self.say(Output::Delivered { id }).await;
        }
        if let Some(id) = sent.held.id {
            self.say(Output::Delivered { id }).await;
        }
    }

    /// What left the queue a while ago and a turn ran since went in, though no row of the
    /// conversation said so.
    pub(super) async fn settle_sent(&mut self) {
        if self.sent.iter().all(|sent| sent.at.elapsed() < TAKEN_AFTER) {
            return;
        }
        let Ok(waiting) = self.launched.live.runner.waiting().await else {
            return;
        };
        let has_gone = |sent: &Sent| {
            sent.at.elapsed() >= TAKEN_AFTER
                && !waiting.iter().any(|message| message.key == sent.key)
        };
        self.take_sent(has_gone).await;
    }

    /// Those of the sent that `has_gone` in, and that a turn ran after, are read.
    pub(super) async fn take_sent(&mut self, has_gone: impl Fn(&Sent) -> bool) {
        let seen = self.turn_seen_at;
        let (gone, left): (Vec<Sent>, Vec<Sent>) = std::mem::take(&mut self.sent)
            .into_iter()
            .partition(|sent| seen.is_some_and(|seen| seen >= sent.at) && has_gone(sent));
        self.sent = left;
        for sent in gone {
            self.taken(sent).await;
        }
    }
}
