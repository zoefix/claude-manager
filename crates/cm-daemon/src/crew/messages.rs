//! Messages to a task, in any state (`docs/crew.md`〈規則〉): kept until its member read them,
//! with a receipt that says exactly when that is.

use std::sync::Arc;

use cm_proto::{
    AnswerCrewTask, ApiError, CrewDelivery, CrewEventKind, CrewQuestionKind, CrewSent, CrewSpeaker,
    CrewTask, CrewTaskState, MAX_CREW_MESSAGE_BYTES, MAX_STEER_IMAGES, TeamDeliveryState,
    TeamImage, TeamJobItem, TeamSpeaker,
};
use cm_store::{CrewImageRecord, CrewMessageRecord};
use jiff::Timestamp;

use super::Crew;
use super::asks::notice::{NOT_APPROVED, not_a_notice};
use super::board::record::{from_json, from_word, json, word};
use super::board::state::{Event, Refused};
use super::board::{Stage, Unread};
use super::directory::validate::{self, invalid};
use super::engine::{Input, Message, Picture};
use super::handin::{handed_in, is_pending};
use super::persist::{refused, task_not_found};
use crate::team::live::images::Image;

/// Messages one task keeps unread at most.
const MAX_UNREAD: usize = 50;

pub(super) fn message_id() -> String {
    crate::team::live::token("s")
}

/// A message the store kept for a task in `state`; its pictures are read when it is handed over.
pub(super) fn unread(record: CrewMessageRecord, state: CrewTaskState) -> Unread {
    // A speaker it cannot read has the least say: a member's.
    let from = from_word(&record.speaker).unwrap_or(CrewSpeaker::Member);
    // What 駕駛員 left for one that does not work waits for it to go on; a closed one keeps
    // nothing else.
    let is_later = match state {
        CrewTaskState::Waiting | CrewTaskState::Working => false,
        CrewTaskState::Closed => true,
        _ => from == CrewSpeaker::Lead,
    };
    Unread {
        from,
        id: record.id,
        text: record.text,
        // Whether it has any is known once it is read; until then it is handed over apart.
        has_images: true,
        stage: if is_later { Stage::Later } else { Stage::Held },
        board: None,
    }
}

/// How the command a task asked to run was decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Decision {
    Refused,
    /// `for_task`: the same command, asked again before the task closes, is approved at once.
    Approved {
        for_task: bool,
    },
}

/// What a message is, as the task's history says it.
enum What {
    Message(String),
    /// Left without waking a task that does not work now.
    Left(String),
    /// To that question, while it is open.
    Answer {
        question: String,
        words: String,
    },
    /// Approves or refuses the command that question asks to run.
    Approval {
        question: String,
        decision: Decision,
        words: String,
    },
    /// Claude Manager's own message, and what the history says of it.
    Noted {
        kind: CrewEventKind,
        words: String,
    },
}

impl What {
    fn question(&self) -> Option<&str> {
        match self {
            Self::Message(_) | Self::Left(_) | Self::Noted { .. } => None,
            Self::Answer { question, .. } | Self::Approval { question, .. } => Some(question),
        }
    }

    fn wakes(&self) -> bool {
        !matches!(self, Self::Left(_))
    }

    fn note(self) -> (CrewEventKind, String) {
        match self {
            Self::Message(words) | Self::Left(words) => (CrewEventKind::Messaged, words),
            Self::Answer { words, .. } => (CrewEventKind::Answered, words),
            Self::Approval {
                decision: Decision::Refused,
                words,
                ..
            } => (CrewEventKind::Denied, words),
            Self::Approval { words, .. } => (CrewEventKind::Approved, words),
            Self::Noted { kind, words } => (kind, words),
        }
    }
}

pub(super) fn answered_already() -> ApiError {
    ApiError::invalid_request(
        "that question is not open any more: it was answered, or the task went on",
    )
    .with_param("reason", "answered")
}

/// Words never approve a command: only approve and deny do, where the whole command is shown.
fn needs_approval() -> ApiError {
    invalid(
        "answer",
        "needs_approval",
        "it asks to run a command: only approve or deny answers that, in Claude Manager on the \
         computer, where the whole command is shown",
    )
}

/// How a message reached its task.
enum Reach {
    /// Given to the run under way.
    Now(CrewDelivery),
    Held(CrewDelivery),
    /// The task goes on with it.
    GoesOn,
    /// Kept for when the task goes on, which it does not now.
    Kept,
}

impl Crew {
    /// A message from the person or 駕駛員, and what exactly happened to it.
    pub(super) async fn send(
        self: &Arc<Self>,
        id: &str,
        from: CrewSpeaker,
        text: &str,
        images: &[String],
        interrupt: bool,
    ) -> Result<CrewSent, ApiError> {
        self.send_as(id, from, text, images, interrupt, true).await
    }

    /// A message left for a task without waking it: one that is stopped, done or closed stays
    /// so, and reads it when it goes on; the others get it as [`Self::send`] gives it.
    pub(super) async fn leave_message(
        self: &Arc<Self>,
        id: &str,
        from: CrewSpeaker,
        text: &str,
    ) -> Result<CrewSent, ApiError> {
        self.send_as(id, from, text, &[], false, false).await
    }

    async fn send_as(
        self: &Arc<Self>,
        id: &str,
        from: CrewSpeaker,
        text: &str,
        images: &[String],
        interrupt: bool,
        wakes: bool,
    ) -> Result<CrewSent, ApiError> {
        if images.len() > MAX_STEER_IMAGES {
            return Err(invalid(
                "images",
                "too_many",
                format!("at most {MAX_STEER_IMAGES} pictures in a message"),
            ));
        }
        let text = validate::text("text", text, MAX_CREW_MESSAGE_BYTES)?;
        if text.is_empty() && images.is_empty() {
            return Err(invalid("text", "empty", "the message is empty"));
        }
        self.hold(id).await?;
        self.check_not_pending(id)?;
        let pictures = if images.is_empty() {
            Vec::new()
        } else {
            self.images
                .take(id, images)
                .map_err(|reason| invalid("images", "gone", reason))?
        };
        let what = if wakes {
            What::Message(text.clone())
        } else {
            What::Left(text.clone())
        };
        let mut said = not_a_notice(&text);
        // 駕駛員's words wait for its decision, which they come after.
        if from != CrewSpeaker::Lead && self.asks_command(id) {
            said.push_str(NOT_APPROVED);
        }
        match self.put(id, from, &said, pictures, interrupt, what).await {
            Ok(sent) => Ok(sent),
            Err(error) => {
                self.drop_if_closed(id);
                Err(error)
            }
        }
    }

    fn asks_command(&self, id: &str) -> bool {
        let asks = self.edit(id, |task| {
            task.question
                .as_ref()
                .is_some_and(|question| question.kind == Some(CrewQuestionKind::Command))
        });
        asks == Some(true)
    }

    /// Claude Manager's own message to a task in any state; what a person or a model wrote in it
    /// has already gone through [`not_a_notice`].
    pub(super) async fn tell_member(
        self: &Arc<Self>,
        id: &str,
        from: CrewSpeaker,
        text: &str,
        kind: CrewEventKind,
        words: String,
    ) -> Result<CrewSent, ApiError> {
        self.hold(id).await?;
        let sent = match self.check_not_pending(id) {
            Ok(()) => {
                let what = What::Noted { kind, words };
                self.put(id, from, text, Vec::new(), false, what).await
            }
            Err(error) => Err(error),
        };
        if sent.is_err() {
            self.drop_if_closed(id);
        }
        sent
    }

    /// Claude Manager's answer to the command the task's `question` asks about.
    pub(super) async fn answer_command(
        self: &Arc<Self>,
        id: &str,
        from: CrewSpeaker,
        question: String,
        text: &str,
        decision: Decision,
        words: String,
    ) -> Result<CrewSent, ApiError> {
        let what = What::Approval {
            question,
            decision,
            words,
        };
        self.put(id, from, text, Vec::new(), false, what).await
    }

    async fn put(
        self: &Arc<Self>,
        id: &str,
        from: CrewSpeaker,
        text: &str,
        pictures: Vec<Image>,
        interrupt: bool,
        what: What,
    ) -> Result<CrewSent, ApiError> {
        let message = message_id();
        let record = CrewMessageRecord {
            id: message.clone(),
            task: id.to_owned(),
            speaker: word(&from),
            text: text.to_owned(),
            images: pictures
                .iter()
                .map(|image| CrewImageRecord {
                    media_type: image.media_type.to_owned(),
                    view: json(&image.view),
                    data: image.bytes.as_slice().to_vec(),
                })
                .collect(),
            at: Timestamp::now(),
        };
        self.store
            .call(move |store| store.add_crew_message(&record))
            .await?;
        let views: Vec<TeamImage> = pictures.into_iter().map(|image| image.view).collect();
        let is_live = self
            .edit(id, |task| task.worker.clone())
            .is_some_and(|worker| self.is_live(&worker));
        let was_closed = self.edit(id, |task| task.state == CrewTaskState::Closed) == Some(true);
        let reach = self.reach(
            id,
            Unread {
                id: message.clone(),
                from,
                text: text.to_owned(),
                has_images: !views.is_empty(),
                stage: Stage::Held,
                board: None,
            },
            is_live,
            interrupt,
            &what,
        );
        let reach = match reach {
            Ok(reach) => reach,
            Err(error) => {
                let gone = message.clone();
                let _ = self
                    .store
                    .call(move |store| store.remove_crew_message(&gone))
                    .await;
                return Err(error);
            }
        };
        if what.question().is_some() {
            // Answered from here on, whatever becomes of the daemon.
            self.keep(id).await;
        }
        let is_kept = matches!(reach, Reach::Kept);
        if was_closed && !is_kept {
            self.reopened(id);
        }
        let (kind, words) = what.note();
        self.note(id, kind, Some(from), Some(words)).await;
        if !is_kept {
            self.waits_heard(id);
        }
        self.record_message(id, &message, from, text, views);
        let (when, state) = match reach {
            Reach::Now(when) => {
                self.give(id, &message, interrupt).await;
                (when, TeamDeliveryState::Sent)
            }
            Reach::Held(when) => (when, TeamDeliveryState::Queued),
            Reach::Kept => (CrewDelivery::WithStart, TeamDeliveryState::Queued),
            Reach::GoesOn => {
                // Decided in this step, so that the receipt says what happened.
                self.keep(id).await;
                self.pass().await;
                let is_working =
                    self.edit(id, |task| task.state == CrewTaskState::Working) == Some(true);
                let when = if is_working {
                    CrewDelivery::Resumes
                } else {
                    CrewDelivery::WithStart
                };
                (when, TeamDeliveryState::Queued)
            }
        };
        if was_closed && is_kept {
            // Closed as the store keeps it: it only waits there with its messages.
            self.drop_if_closed(id);
        } else {
            self.keep(id).await;
        }
        Ok(CrewSent {
            id: message,
            when,
            state,
            task: self.task_view(id).await?,
        })
    }

    /// Adds the message to the task's unread ones, and moves the task on when it must. The
    /// question it answers is open until this step, which no other answer gets into.
    fn reach(
        &self,
        id: &str,
        mut message: Unread,
        is_live: bool,
        interrupt: bool,
        what: &What,
    ) -> Result<Reach, ApiError> {
        let answers = what.question();
        // 駕駛員's words leave a question open: they come after its answer.
        let waits_for_answer =
            message.from == CrewSpeaker::Lead && matches!(what, What::Message(_) | What::Left(_));
        self.edit(id, |task| {
            let not_now = |why| refused(&Refused(why));
            if task.is_read_only {
                return Err(not_now(
                    "the task is a record from before 協作 was rewritten and can only be read",
                ));
            }
            // It may have been handed in while the message was kept.
            if is_pending(task) {
                return Err(handed_in());
            }
            if answers.is_some_and(|question| task.open_question(question).is_none()) {
                return Err(answered_already());
            }
            // The board's digest is apart (`threads`).
            let messages = task
                .live
                .unread
                .iter()
                .filter(|unread| unread.board.is_none());
            if messages.count() >= MAX_UNREAD {
                return Err(not_now(
                    "the task has too many messages it has not read; wait until it reads them",
                ));
            }
            let answered = answers
                .and(task.question.as_ref())
                .and_then(|question| question.command.clone());
            let allowed = match what {
                What::Approval {
                    decision: Decision::Approved { for_task: true },
                    ..
                } => answered.clone(),
                _ => None,
            };
            let kept_before = task
                .live
                .unread
                .iter()
                .position(|unread| unread.stage == Stage::Later);
            let run = task.usable_run().cloned();
            let reach = match task.state {
                // How that ends decides when it is read; a message left does not change it.
                _ if task.live.is_closing && !what.wakes() => Reach::Kept,
                _ if task.live.is_closing => {
                    if answers.is_some() {
                        task.apply(Event::Wait, Timestamp::now())
                            .map_err(|error| refused(&error))?;
                    }
                    Reach::Held(CrewDelivery::WithStart)
                }
                CrewTaskState::Working => match run.filter(|run| run.is_started) {
                    // Between turns it starts the next one.
                    Some(run) if !run.is_in_turn => Reach::Now(CrewDelivery::NextStep),
                    Some(_) if interrupt => Reach::Now(CrewDelivery::Interrupts),
                    Some(_) if is_live => Reach::Now(CrewDelivery::NextStep),
                    Some(_) => Reach::Held(CrewDelivery::TurnEnd),
                    None => Reach::Held(CrewDelivery::WithStart),
                },
                CrewTaskState::Waiting => Reach::Held(CrewDelivery::WithStart),
                CrewTaskState::Asking if waits_for_answer => Reach::Kept,
                CrewTaskState::Stopped | CrewTaskState::Done | CrewTaskState::Closed
                    if !what.wakes() =>
                {
                    Reach::Kept
                }
                CrewTaskState::Asking
                | CrewTaskState::Stopped
                | CrewTaskState::Done
                | CrewTaskState::Closed => {
                    task.apply(Event::Wait, Timestamp::now())
                        .map_err(|error| refused(&error))?;
                    Reach::GoesOn
                }
            };
            if let Some(command) = &answered {
                task.forget_asked(command);
            }
            if let Some(command) = &allowed {
                task.allow(command, message.from);
            }
            if matches!(reach, Reach::Kept) {
                message.stage = Stage::Later;
            }
            // An answer is read before what was kept for after it.
            match kept_before.filter(|_| answers.is_some()) {
                Some(at) => task.live.unread.insert(at, message),
                None => task.push_message(message),
            }
            Ok(reach)
        })
        .ok_or_else(|| task_not_found(id))?
    }

    /// Hands held messages to the run under way, when its member can read them now: between
    /// turns (`is_between`), or at any time for one that reads while it works.
    pub(super) async fn deliver_held(&self, id: &str, is_between: bool) {
        let held = self.edit(id, |task| {
            let is_free = is_between || task.usable_run().is_some_and(|run| !run.is_in_turn);
            let is_live = self.is_live(&task.worker);
            if !is_free && !is_live {
                return Vec::new();
            }
            // 駕駛員's and the person's words before the board's digest.
            let held = |is_board: bool| {
                task.live.unread.iter().filter(move |message| {
                    message.stage == Stage::Held && message.board.is_some() == is_board
                })
            };
            held(false)
                .chain(held(true))
                // One that reads only between turns gets one a turn.
                .take(if is_live { usize::MAX } else { 1 })
                .map(|message| message.id.clone())
                .collect()
        });
        for message in held.unwrap_or_default() {
            self.give(id, &message, false).await;
        }
    }

    /// Hands one message to the run under way.
    async fn give(&self, id: &str, message: &str, interrupt: bool) {
        let found = self
            .edit(id, |task| {
                let input = task.usable_run()?.input.clone();
                let unread = task
                    .live
                    .unread
                    .iter_mut()
                    .find(|unread| unread.id == message && unread.stage == Stage::Held)?;
                unread.stage = Stage::Sent;
                let unread = unread.clone();
                if let Some(run) = &mut task.live.run {
                    run.is_in_turn = true;
                    run.settled = None;
                }
                Some((input, unread))
            })
            .flatten();
        let Some((input, unread)) = found else { return };
        let mut message = self.message_of(&unread).await;
        // A member without the `board` tool is told to answer with lines.
        if unread.board.is_some() && self.posts_with_lines(id) {
            message.text = super::threads::digest_for_lines(&message.text);
        }
        let is_given = input
            .send(Input::Message { message, interrupt })
            .await
            .is_ok();
        if is_given && let Some(digest) = &unread.board {
            self.digest_given(id, digest).await;
        }
        if !is_given {
            self.edit(id, |task| {
                if let Some(found) = task
                    .live
                    .unread
                    .iter_mut()
                    .find(|found| found.id == unread.id)
                {
                    found.stage = Stage::Held;
                }
            });
        }
    }

    pub(super) async fn message_of(&self, unread: &Unread) -> Message {
        let wanted = unread.id.clone();
        let images = self
            .store
            .call(move |store| store.crew_message_images(&wanted))
            .await
            .unwrap_or_default();
        Message {
            id: unread.id.clone(),
            from: unread.from,
            text: unread.text.clone(),
            images: images
                .into_iter()
                .filter_map(|image| {
                    Some(Picture {
                        view: from_json(&image.view)?,
                        media_type: image.media_type,
                        data: Arc::from(image.data),
                    })
                })
                .collect(),
        }
    }

    /// The member read the message.
    pub(super) async fn was_read(&self, id: &str, run: u64, message: &str) {
        let mut digest = None;
        let was_there = self.edit(id, |task| {
            let before = task.live.unread.len();
            task.live.unread.retain(|unread| {
                let is_it = unread.id == message;
                if is_it && unread.board.is_some() {
                    digest.clone_from(&unread.board);
                }
                !is_it
            });
            if let Some(run) = task.live.run.as_mut().filter(|found| found.id == run) {
                run.is_in_turn = true;
            }
            let is_new = before != task.live.unread.len();
            if is_new {
                task.live.is_nudged = false;
                task.live.is_held_open = false;
                task.live.held_answer = None;
            }
            is_new
        });
        if was_there != Some(true) {
            return;
        }
        if let Some(digest) = digest {
            self.digest_read(id, &digest).await;
        } else {
            self.forget_message(message).await;
        }
        self.record_delivery(id, message, TeamDeliveryState::Delivered, None);
        self.publish_task(id);
    }

    /// This run will not read it; the next one begins with it.
    pub(super) async fn was_not_read(&self, id: &str, message: &str, reason: &str) {
        let is_known = self.edit(id, |task| {
            task.live
                .unread
                .iter_mut()
                .find(|unread| unread.id == message)
                .map(|unread| unread.stage = Stage::Deferred)
                .is_some()
        });
        if is_known == Some(true) {
            tracing::info!(task = id, "a run did not read a message");
            self.note(
                id,
                CrewEventKind::Note,
                None,
                Some(format!("a message was not read: {reason}")),
            )
            .await;
            self.publish_task(id);
        }
    }

    pub(super) async fn forget_message(&self, message: &str) {
        let gone = message.to_owned();
        let removed = self
            .store
            .call(move |store| store.remove_crew_message(&gone))
            .await;
        if let Err(error) = removed {
            tracing::warn!(code = %error.code, "could not forget a message that was read");
        }
    }

    /// Answers the task's question: words for the same conversation. Of several answers one
    /// counts; the others hear that it was answered.
    pub(super) async fn answer(
        self: &Arc<Self>,
        params: AnswerCrewTask,
        from: CrewSpeaker,
    ) -> Result<CrewTask, ApiError> {
        let answer = validate::text("answer", &params.answer, MAX_CREW_MESSAGE_BYTES)?;
        if answer.is_empty() {
            return Err(invalid("answer", "empty", "the answer is empty"));
        }
        let question = {
            let state = self.state();
            let task = state
                .tasks
                .get(&params.task)
                .ok_or_else(|| task_not_found(&params.task))?;
            task.open_question(&params.question)
                .cloned()
                .ok_or_else(answered_already)?
        };
        if question.kind == Some(CrewQuestionKind::Command) {
            return Err(needs_approval());
        }
        let is_held_open = self.edit(&params.task, |task| {
            task.usable_run().is_some() && task.live.is_held_open
        }) == Some(true);
        let (asked, said) = (not_a_notice(&question.text), not_a_notice(&answer));
        let framed = super::prompt::answer(&asked, &said, from);
        let text = if is_held_open { said } else { framed.clone() };
        let what = What::Answer {
            question: question.id,
            words: answer,
        };
        let sent = self
            .put(&params.task, from, &text, Vec::new(), false, what)
            .await?;
        if is_held_open {
            self.edit(&params.task, |task| {
                // Not read yet.
                let is_unread = task.live.unread.iter().any(|unread| unread.id == sent.id);
                if is_unread {
                    task.live.held_answer = Some((sent.id.clone(), framed));
                }
            });
        }
        Ok(sent.task)
    }

    fn record_message(
        &self,
        id: &str,
        message: &str,
        from: CrewSpeaker,
        text: &str,
        images: Vec<TeamImage>,
    ) {
        if self.edit(id, |task| task.has_transcript) != Some(true) {
            return;
        }
        self.record_items(
            id,
            vec![TeamJobItem::Message {
                from: match from {
                    CrewSpeaker::You => TeamSpeaker::User,
                    CrewSpeaker::Lead => TeamSpeaker::Leader,
                    CrewSpeaker::Member => TeamSpeaker::Helper,
                },
                text: text.to_owned(),
                images,
                id: Some(message.to_owned()),
            }],
        );
    }

    fn record_delivery(
        &self,
        id: &str,
        message: &str,
        state: TeamDeliveryState,
        reason: Option<String>,
    ) {
        if self.edit(id, |task| task.has_transcript) == Some(true) {
            self.record_items(
                id,
                vec![TeamJobItem::Delivery {
                    id: message.to_owned(),
                    state,
                    reason,
                }],
            );
        }
    }

    /// A closed task held for something that did not happen leaves the state again.
    pub(super) fn drop_if_closed(&self, id: &str) {
        let mut state = self.state();
        let is_idle = state
            .tasks
            .get(id)
            .is_some_and(|task| task.state == CrewTaskState::Closed && task.live.run.is_none());
        if is_idle {
            state.tasks.remove(id);
            state.board.forget_task(id);
        }
    }
}
