//! Holding a task while it waits, and letting it go on.

use std::sync::Arc;

use cm_proto::{
    ApiError, CrewEventKind, CrewSpeaker, CrewTaskState, CrewWatch, CrewWatchState, Event,
    TeamJobItem, TeamSpeaker,
};
use cm_store::{CrewMessageRecord, CrewWatchRecord};
use jiff::Timestamp;

use super::condition::{self, Kept, words};
use super::{CANCELLED_BY_LEAD, CANCELLED_BY_PERSON};
use crate::crew::Crew;
use crate::crew::asks::notice::not_a_notice;
use crate::crew::board::record::word;
use crate::crew::board::state::{Event as Move, Refused};
use crate::crew::board::{Hold, Stage, Task, Unread};
use crate::crew::messages::message_id;
use crate::crew::news::News;
use crate::crew::persist::{refused, task_not_found};

impl Crew {
    /// Puts back the holds of waiting tasks, as the crew is read and before anything starts.
    pub(in crate::crew) async fn recall_waits(&self) -> Result<(), ApiError> {
        let records = self
            .store
            .call(|store| store.pending_crew_watches())
            .await?;
        for record in records {
            let Some(task) = record.task.as_deref() else {
                continue;
            };
            let is_restored = Kept::read(&record.condition).is_some_and(|kept| {
                self.edit(task, |task| {
                    let is_waiting =
                        task.state == CrewTaskState::Waiting && is_same_asker(task, &kept);
                    if is_waiting {
                        task.live.hold = Some(Hold {
                            watch: record.id.clone(),
                            condition: kept.condition.clone(),
                            deadline: record.deadline,
                        });
                    }
                    is_waiting
                }) == Some(true)
            });
            if !is_restored {
                self.end_watch(
                    &record.id,
                    CrewWatchState::Cancelled,
                    Some("the task went on"),
                )
                .await;
            }
        }
        Ok(())
    }

    /// A message was queued for a task: one that waits for a condition goes on with it.
    pub(in crate::crew) fn waits_heard(&self, task: &str) {
        let held = self.edit(task, |task| task.live.hold.take().map(|hold| hold.watch));
        let Some(watch) = held.flatten() else {
            return;
        };
        self.publish_task(task);
        self.kick();
        if let Some(crew) = self.arc() {
            let ending = Arc::clone(&crew);
            crew.spawn(async move {
                let why = Some("a message came");
                ending
                    .end_watch(&watch, CrewWatchState::Cancelled, why)
                    .await;
            });
        }
    }

    /// Sets the task waiting for the watch, unless something came meanwhile: decided in one
    /// step, so that a message either refuses it or ends it.
    pub(super) async fn hold_for(&self, id: &str, hold: Hold) -> Result<(), ApiError> {
        let now = Timestamp::now();
        let is_variant = self
            .edit(id, |task| {
                free_to_wait(task)?;
                task.apply(Move::Wait, now).map_err(|why| refused(&why))?;
                task.live.hold = Some(hold);
                Ok::<_, ApiError>(task.variant.is_some())
            })
            .ok_or_else(|| task_not_found(id))??;
        self.keep(id).await;
        self.publish_dependents(id);
        if is_variant {
            self.variant_changed(id);
        }
        Ok(())
    }

    /// The watch could not be kept: the task works on as it did.
    pub(super) async fn undo_hold(&self, id: &str, watch: &str) {
        let is_undone = self.edit(id, |task| {
            let is_held = task
                .live
                .hold
                .as_ref()
                .is_some_and(|hold| hold.watch == watch);
            is_held && task.apply(Move::Start, Timestamp::now()).is_ok()
        });
        if is_undone == Some(true) {
            self.keep(id).await;
            self.publish_dependents(id);
        }
    }

    /// Whether the task still waits for the watch, as the conversation that asked.
    pub(super) fn still_waits(&self, task: &str, watch: &str, kept: &Kept) -> bool {
        self.state().tasks.get(task).is_some_and(|task| {
            task.state == CrewTaskState::Waiting
                && task
                    .live
                    .hold
                    .as_ref()
                    .is_some_and(|hold| hold.watch == watch)
                && is_same_asker(task, kept)
        })
    }

    /// Takes the task's hold, when it is the watch's.
    fn release_hold(&self, task: &str, watch: &str) -> bool {
        let released = self.edit(task, |task| {
            let is_held = task
                .live
                .hold
                .as_ref()
                .is_some_and(|hold| hold.watch == watch);
            if is_held {
                task.live.hold = None;
            }
            is_held
        });
        released == Some(true)
    }

    /// A wait whose task went on, ended, or was moved to another conversation, ends unheard.
    pub(super) async fn drop_wait(&self, task: &str, watch: &str) {
        let was_held = self.release_hold(task, watch);
        let is_open = self.state().tasks.get(task).is_some_and(|task| {
            !matches!(
                task.state,
                CrewTaskState::Done | CrewTaskState::Stopped | CrewTaskState::Closed
            )
        });
        let why = if is_open {
            "the task went on"
        } else {
            "the task ended"
        };
        self.end_watch(watch, CrewWatchState::Cancelled, Some(why))
            .await;
        if was_held {
            self.publish_task(task);
            self.kick();
        }
    }

    /// Ends a pending watch and tells of it; `None` when it was not pending any more.
    pub(in crate::crew) async fn end_watch(
        &self,
        watch: &str,
        state: CrewWatchState,
        seen: Option<&str>,
    ) -> Option<CrewWatch> {
        let (id, state) = (watch.to_owned(), word(&state));
        let seen = seen.map(str::to_owned);
        let ended = self
            .store
            .call(move |store| {
                if store.end_crew_watch(&id, &state, seen.as_deref(), Timestamp::now())? {
                    store.crew_watch(&id)
                } else {
                    Ok(None)
                }
            })
            .await;
        match ended {
            Ok(record) => {
                let view = record.and_then(condition::view)?;
                self.waits.read().remove(&view.id);
                self.waits.answer_left().remove(&view.id);
                self.events
                    .publish(Event::CrewWatch(Box::new(view.clone())));
                Some(view)
            }
            Err(error) => {
                tracing::warn!(code = %error.code, "could not end a watch");
                None
            }
        }
    }

    pub(super) async fn add_watch_record(&self, record: CrewWatchRecord) -> Result<(), ApiError> {
        let kept = record.clone();
        self.store
            .call(move |store| store.add_crew_watch(&kept))
            .await?;
        if let Some(view) = condition::view(record) {
            self.events.publish(Event::CrewWatch(Box::new(view)));
        }
        Ok(())
    }

    /// The member's wait was met, or its time ran out: it hears of it and goes on.
    pub(super) async fn wake(&self, task: &str, watch: &CrewWatch, is_met: bool) {
        let what = not_a_notice(&words(&watch.condition));
        let (mut text, history) = if is_met {
            let seen = watch.detail.as_deref().unwrap_or("it happened");
            (
                format!(
                    "Claude Manager: what you waited for ({what}) happened: {seen}. Go on \
                     with your task."
                ),
                seen.to_owned(),
            )
        } else {
            (
                format!(
                    "Claude Manager: you waited for {what}, which did not happen in time. Go \
                     on: wait again if that still makes sense, ask, or report."
                ),
                "the time ran out".to_owned(),
            )
        };
        if let Some(note) = &watch.note {
            text.push_str(&format!(" Your note: {}", not_a_notice(note)));
        }
        self.go_on(task, &watch.id, text, history, CrewSpeaker::Lead)
            .await;
    }

    /// A watch the person, or for a member's the lead, cancelled (`why`): its member goes on,
    /// or the lead hears of its own.
    pub(super) async fn tell_cancelled(&self, watch: &CrewWatch, why: &str) {
        let what = words(&watch.condition);
        match &watch.task {
            Some(task) => {
                let who = if why == CANCELLED_BY_LEAD {
                    "the pilot"
                } else {
                    "the person"
                };
                let text = format!(
                    "Claude Manager: {who} cancelled your wait for {}. Go on without it, or ask \
                     if you cannot.",
                    not_a_notice(&what)
                );
                self.go_on(task, &watch.id, text, why.to_owned(), CrewSpeaker::Lead)
                    .await;
            }
            None => {
                let news = News::Watch {
                    watch: watch.id.clone(),
                    what,
                    met: false,
                    is_cancelled: true,
                    detail: Some(format!("{CANCELLED_BY_PERSON}; its time had not run out")),
                    note: watch.note.clone(),
                };
                self.tell(&watch.goal, news, true).await;
            }
        }
    }

    /// Queues `text` for the task that holds the watch, and lets it go on to read it.
    /// `from` says who speaks: Claude Manager's own notices go as 駕駛員's frame does, a
    /// teammate's answer as the board's. `false` when it could not be kept, or the task waits
    /// for that no more: it then does not go on.
    pub(in crate::crew) async fn go_on(
        &self,
        task: &str,
        watch: &str,
        text: String,
        history: String,
        from: CrewSpeaker,
    ) -> bool {
        let message = message_id();
        let record = CrewMessageRecord {
            id: message.clone(),
            task: task.to_owned(),
            speaker: word(&from),
            text: text.clone(),
            images: Vec::new(),
            at: Timestamp::now(),
        };
        let kept = self
            .store
            .call(move |store| store.add_crew_message(&record))
            .await;
        if let Err(error) = kept {
            tracing::warn!(task, code = %error.code, "could not keep what ends a wait");
            return false;
        }
        // In one step, so that the task never goes on without it.
        let is_woken = self.edit(task, |task| {
            if !task
                .live
                .hold
                .as_ref()
                .is_some_and(|hold| hold.watch == watch)
            {
                return false;
            }
            task.live.hold = None;
            task.push_message(Unread {
                id: message.clone(),
                from,
                text: text.clone(),
                has_images: false,
                stage: Stage::Held,
                board: None,
            });
            true
        });
        if is_woken != Some(true) {
            self.forget_message(&message).await;
            return false;
        }
        self.note(task, CrewEventKind::Woke, None, Some(history))
            .await;
        if self.edit(task, |task| task.has_transcript) == Some(true) {
            let item = TeamJobItem::Message {
                from: match from {
                    CrewSpeaker::Member => TeamSpeaker::Helper,
                    CrewSpeaker::You => TeamSpeaker::User,
                    CrewSpeaker::Lead => TeamSpeaker::Leader,
                },
                text,
                images: Vec::new(),
                id: Some(message),
            };
            self.record_items(task, vec![item]);
        }
        self.publish_task(task);
        self.kick();
        true
    }
}

/// A member waits only while it works, with nothing unread and nothing reported.
pub(super) fn free_to_wait(task: &Task) -> Result<(), ApiError> {
    let why = if task.live.hold.is_some() {
        "you wait already: end your turn"
    } else if task.state != CrewTaskState::Working || task.live.is_closing {
        "your task does not work now"
    } else if task
        .live
        .unread
        // The board's digest comes with whatever wakes it.
        .iter()
        .any(|message| message.stage == Stage::Held && message.board.is_none())
    {
        "there are messages you have not read: end your turn to get them, and wait after that \
         if you still need to"
    } else if task.live.reported.is_some() {
        "you have reported: end your turn"
    } else {
        return Ok(());
    };
    Err(refused(&Refused(why)))
}

/// Whether the card and conversation that asked still have the task.
fn is_same_asker(task: &Task, kept: &Kept) -> bool {
    kept.member == task.member && (kept.session.is_none() || kept.session == task.session)
}
