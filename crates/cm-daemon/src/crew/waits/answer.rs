//! `wait{answer}` (`docs/crew-board.md`〈等回覆〉): a member waits for the answer to one of its
//! own board questions, unless it came already, or it owes a teammate an answer itself. It is
//! a condition like any other, kept across restarts; only the answer, its time, or 駕駛員 or the
//! person ends it. Whether the answer is there is read from the board, so one that came while
//! the wait was being kept, or while the daemon was down, still ends it. Its time runs only while
//! the daemon runs and nothing is paused.

use std::sync::Arc;

use cm_proto::{
    ApiError, CrewCondition, CrewEventKind, CrewSpeaker, CrewWatchState, MAX_CREW_WATCH_HOURS,
};
use cm_store::CrewWatchRecord;
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

use super::WaitArgs;
use super::condition::{self, Kept, words};
use super::tools::record;
use crate::crew::Crew;
use crate::crew::board::Hold;
use crate::crew::board::record::json as to_json;
use crate::crew::directory::validate::invalid;
use crate::team::live::token;

/// How long a member waits for an answer unless it says (〈等回覆〉: 1 hour).
const DEFAULT_CREW_ANSWER_HOURS: u32 = 1;
/// The most one look counts: a computer that slept does not end a wait at once.
const MAX_STEP: SignedDuration = SignedDuration::from_mins(5);
/// How much of its time a wait may use before what is left is kept again.
const KEEP_EVERY_MS: i64 = 10_000;

impl Crew {
    /// A member's `wait{answer}`: the answer in hand, a refusal, or the task waiting for it.
    pub(super) async fn wait_for_answer(
        self: &Arc<Self>,
        task: &str,
        said: &str,
        args: &WaitArgs,
    ) -> Result<Value, ApiError> {
        let has_other = args.at.is_some()
            || args.after_minutes.is_some()
            || args.file.as_deref().is_some_and(|file| !file.is_empty())
            || !args.files.is_empty()
            || args.log.as_deref().is_some_and(|log| !log.is_empty())
            || args.contains.is_some()
            || args.pid.is_some()
            || args.job.as_deref().is_some_and(|job| !job.is_empty());
        if has_other {
            return Err(invalid(
                "answer",
                "alone",
                "answer goes alone, with hours and note at most",
            ));
        }
        let hours = args.hours.unwrap_or(DEFAULT_CREW_ANSWER_HOURS);
        if !(1..=MAX_CREW_WATCH_HOURS).contains(&hours) {
            return Err(invalid(
                "hours",
                "range",
                format!("hours is 1 to {MAX_CREW_WATCH_HOURS}"),
            ));
        }
        self.board_is_on_for(task)?;
        // Its own posts and this wait, one at a time: what it owes cannot change in between.
        let lock = self.lock_of(task);
        let _held = lock.lock().await;
        let now = Timestamp::now();
        let span = SignedDuration::from_hours(i64::from(hours));
        let deadline = now
            .checked_add(span)
            .map_err(|_| invalid("hours", "range", "that is too far ahead"))?;
        let note = condition::note(args.note.as_deref());
        let asker = self.member_asker(task)?;
        let question = self.own_question(task, said).await?;
        if !question.answers.is_empty() {
            let answers = self.answers_in_hand(task, &question.answers).await;
            return Ok(json!({
                "answered": true,
                "answers": answers,
                "next": "It was answered already: go on with your task.",
            }));
        }
        self.owes_nothing(task).await?;
        let condition = CrewCondition::Answer {
            thread: question.thread.clone(),
            from: question.asked.clone(),
        };
        let id = token("w");
        let kept = Kept {
            condition: condition.clone(),
            mark: None,
            marks: Vec::new(),
            member: asker.member.clone(),
            session: asker.session.clone(),
            left_ms: Some(i64::try_from(span.as_millis()).unwrap_or(i64::MAX)),
        };
        let hold = Hold {
            watch: id.clone(),
            condition: condition.clone(),
            deadline,
        };
        self.hold_for(task, hold).await?;
        let record = record(&id, &asker, &kept, note.clone(), deadline, now);
        if let Err(error) = self.add_watch_record(record).await {
            self.undo_hold(task, &id).await;
            return Err(error);
        }
        let what = words(&condition);
        let history = match &note {
            Some(note) => format!("{what}: {note}"),
            None => what.clone(),
        };
        self.note(
            task,
            CrewEventKind::Waits,
            Some(CrewSpeaker::Member),
            Some(history),
        )
        .await;
        self.kick();
        // An answer that came while the wait was being kept ends it at once.
        if let Some(answer) = self.answer_in(task, &question.thread).await {
            self.answer_came(task, &answer).await;
        }
        self.board_changed(std::slice::from_ref(&question.thread))
            .await;
        Ok(json!({
            "waiting_for": what,
            "until": deadline,
            "next": "End your turn now. You go on when the answer comes, or when the time runs \
                out; what else the board has for you comes then too.",
        }))
    }

    /// The answer a task waits for came: its wait is met, and it goes on with the answer, as
    /// `from` says it. `false` when it waits no more, so the answer goes into its digest
    /// instead.
    pub(in crate::crew) async fn wake_with_answer(
        &self,
        task: &str,
        thread: &str,
        text: String,
        from: CrewSpeaker,
    ) -> bool {
        let watch = self
            .edit(task, |task| {
                task.live
                    .hold
                    .as_ref()
                    .and_then(|hold| match &hold.condition {
                        CrewCondition::Answer {
                            thread: awaited, ..
                        } if awaited == thread => Some(hold.watch.clone()),
                        _ => None,
                    })
            })
            .flatten();
        let Some(watch) = watch else {
            return false;
        };
        // The answer is kept with the task before the wait ends: a daemon that stops in
        // between finds the wait and the answer again.
        if !self
            .go_on(task, &watch, text, "the answer came".to_owned(), from)
            .await
        {
            return false;
        }
        self.end_watch(&watch, CrewWatchState::Met, Some("the answer came"))
            .await;
        true
    }

    /// The thread was closed: whoever waits for an answer in it goes on, told who closed it.
    pub(in crate::crew) async fn end_answer_waits(&self, thread: &str, is_by_lead: bool) {
        let records = match self.store.call(|store| store.pending_crew_watches()).await {
            Ok(records) => records,
            Err(error) => {
                tracing::warn!(code = %error.code, "could not read the crew's watches");
                return;
            }
        };
        let why = if is_by_lead {
            super::CANCELLED_BY_LEAD
        } else {
            super::CANCELLED_BY_PERSON
        };
        for record in records {
            let is_it = Kept::read(&record.condition).is_some_and(|kept| {
                matches!(&kept.condition, CrewCondition::Answer { thread: awaited, .. } if awaited == thread)
            });
            if !is_it || record.task.is_none() {
                continue;
            }
            if let Some(ended) = self
                .end_watch(&record.id, CrewWatchState::Cancelled, Some(why))
                .await
            {
                self.tell_cancelled(&ended, why).await;
            }
        }
    }

    /// The pending answer waits on `thread` wait for 駕駛員's answer now (its question went up).
    pub(in crate::crew) async fn answer_waits_go_up(&self, thread: &str) {
        let records = match self.store.call(|store| store.pending_crew_watches()).await {
            Ok(records) => records,
            Err(error) => {
                tracing::warn!(code = %error.code, "could not read the crew's watches");
                return;
            }
        };
        for record in records {
            let Some(mut kept) = Kept::read(&record.condition) else {
                continue;
            };
            let CrewCondition::Answer {
                thread: awaited,
                from,
            } = &mut kept.condition
            else {
                continue;
            };
            if awaited != thread || from.is_none() {
                continue;
            }
            *from = None;
            let condition = kept.condition.clone();
            if let Some(task) = &record.task {
                self.edit(task, |task| {
                    if let Some(hold) = task
                        .live
                        .hold
                        .as_mut()
                        .filter(|hold| hold.watch == record.id)
                    {
                        hold.condition = condition.clone();
                    }
                });
                self.publish_task(task);
            }
            self.rewrite_watch(&record, &kept, record.deadline).await;
        }
    }

    /// Counts the time an answer's wait used since it was last looked at, unless everything is
    /// paused; at most a few minutes a look, so a computer that slept or a daemon that did not
    /// run uses none. What is left is kept every few seconds of use. `true`: its time is up.
    pub(super) async fn answer_time_is_up(
        &self,
        record: &CrewWatchRecord,
        kept: &Kept,
        now: Timestamp,
    ) -> bool {
        let is_paused = self.state().paused.is_some();
        let left = {
            let mut counted = self.waits.answer_left();
            let (last, left) = counted.get(&record.id).copied().unwrap_or_else(|| {
                let left = kept.left_ms.unwrap_or_else(|| {
                    i64::try_from(record.deadline.duration_since(now).as_millis()).unwrap_or(0)
                });
                (now, left)
            });
            let step = if is_paused || now <= last {
                SignedDuration::ZERO
            } else {
                now.duration_since(last).min(MAX_STEP)
            };
            let left = left.saturating_sub(i64::try_from(step.as_millis()).unwrap_or(i64::MAX));
            counted.insert(record.id.clone(), (now, left));
            left
        };
        if left <= 0 {
            return true;
        }
        if kept.left_ms.is_none_or(|was| was - left >= KEEP_EVERY_MS) {
            let deadline = now
                .checked_add(SignedDuration::from_millis(left))
                .unwrap_or(record.deadline);
            let running = Kept {
                left_ms: Some(left),
                ..kept.clone()
            };
            self.rewrite_watch(record, &running, deadline).await;
            if let Some(task) = &record.task {
                self.edit(task, |task| {
                    if let Some(hold) = task
                        .live
                        .hold
                        .as_mut()
                        .filter(|hold| hold.watch == record.id)
                    {
                        hold.deadline = deadline;
                    }
                });
            }
        }
        false
    }

    async fn rewrite_watch(&self, record: &CrewWatchRecord, kept: &Kept, deadline: Timestamp) {
        let (id, condition) = (record.id.clone(), to_json(kept));
        let saved = self
            .store
            .call(move |store| store.set_crew_watch_condition(&id, &condition, deadline))
            .await;
        if let Err(error) = saved {
            tracing::warn!(code = %error.code, "could not keep a wait's condition");
        }
    }
}
