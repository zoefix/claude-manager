//! Questions that go up to 駕駛員 (〈等回覆〉): nobody answered in 30 minutes of the recipient's
//! working time, or the recipient is done, stopped, moved or closed. And what goes when the task
//! that asked is closed: its questions, so nobody owes it an answer any more.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::{CrewPassUp, CrewPostStage, CrewTaskState, CrewThreadState};
use cm_store::{CrewDeliveryRecord, CrewPostRecord, CrewThreadChange};
use jiff::{SignedDuration, Timestamp};
use tokio_util::sync::CancellationToken;

use super::BoardNews;
use super::deliver::leave_digest;
use super::record::{LEAD, Party, paths_of, stage_word, state_of};
use super::text;
use crate::crew::Crew;
use crate::crew::board::record::word;
use crate::crew::news::News;

/// How long a question waits for a recipient that works, in milliseconds (30 minutes).
pub(super) const UNANSWERED_MS: i64 = 30 * 60 * 1000;
const EVERY: Duration = Duration::from_secs(15);
/// The most one look counts: a computer that slept, or a daemon that was not running, does not
/// make a recipient's time run out.
const MAX_STEP: SignedDuration = SignedDuration::from_mins(5);
/// The stages of a post still on its way.
const ON_ITS_WAY: &[&str] = &["pending", "delivered", "later"];

impl Crew {
    /// Looks at the questions whose recipient's time runs, every few seconds, until `shutdown`.
    pub(in crate::crew) fn start_board(self: &Arc<Self>, shutdown: CancellationToken) {
        let crew = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    () = tokio::time::sleep(EVERY) => {}
                }
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    () = crew.check_dues(Timestamp::now()) => {}
                }
            }
        });
    }

    /// A question's 30 minutes run only while its recipient works, nothing is paused and the
    /// daemon runs; past them, or once the recipient is done, stopped or closed, it goes to
    /// 駕駛員.
    pub(in crate::crew) async fn check_dues(self: &Arc<Self>, now: Timestamp) {
        let step = {
            let mut state = self.state();
            let last = state.board.ticked.replace(now);
            match last {
                Some(last) if now > last => now.duration_since(last).min(MAX_STEP),
                _ => SignedDuration::ZERO,
            }
        };
        let timed = match self.store.call(|store| store.crew_timed_questions()).await {
            Ok(timed) => timed,
            Err(error) => {
                tracing::warn!(code = %error.code, "could not read the board's questions");
                return;
            }
        };
        let step = i64::try_from(step.as_millis()).unwrap_or(i64::MAX);
        for question in timed {
            if self.is_closing() {
                return;
            }
            self.check_due(question, step).await;
        }
    }

    async fn check_due(self: &Arc<Self>, question: CrewPostRecord, step: i64) {
        let (id, thread_id) = (question.id.clone(), question.thread.clone());
        let found = self
            .store
            .call(move |store| {
                Ok((
                    store.crew_thread(&thread_id)?,
                    store.crew_thread_deliveries(&thread_id)?,
                ))
            })
            .await;
        let Ok((Some(thread), deliveries)) = found else {
            return;
        };
        let withdrawn = stage_word(CrewPostStage::Withdrawn);
        let asked = deliveries
            .iter()
            .filter(|delivery| delivery.post == id && delivery.stage != withdrawn)
            .find_map(|delivery| {
                Party::from_key(&delivery.recipient)
                    .task()
                    .map(str::to_owned)
            });
        let (Some(asked), CrewThreadState::Open) = (asked, state_of(&thread)) else {
            self.end_dues(&thread.id).await;
            return;
        };
        let (is_paused, standing) = {
            let state = self.state();
            let standing = state
                .tasks
                .get(&asked)
                .map(|task| (task.state, task.live.is_closing));
            (state.paused.is_some(), standing)
        };
        let is_running = match standing {
            None | Some((CrewTaskState::Closed, _)) | Some((_, true)) => {
                self.pass_up_question(&question, CrewPassUp::CannotAnswer, &asked, false)
                    .await;
                return;
            }
            Some((CrewTaskState::Done | CrewTaskState::Stopped, _)) => {
                self.pass_up_question(&question, CrewPassUp::CannotAnswer, &asked, true)
                    .await;
                return;
            }
            Some((state, _)) => state == CrewTaskState::Working && !is_paused,
        };
        let left = question.due_left.unwrap_or(UNANSWERED_MS);
        if !is_running || step == 0 {
            return;
        }
        let left = left.saturating_sub(step);
        if left <= 0 {
            self.pass_up_question(&question, CrewPassUp::Unanswered, &asked, false)
                .await;
            return;
        }
        let _ = self
            .store
            .call(move |store| store.set_crew_post_due(&id, Some(left)))
            .await;
    }

    pub(super) async fn end_dues(&self, thread: &str) {
        let wanted = thread.to_owned();
        let ended = self
            .store
            .call(move |store| store.end_crew_thread_dues(&wanted))
            .await;
        if let Err(error) = ended {
            tracing::warn!(code = %error.code, "could not stop a question's time");
        }
    }

    /// The task was moved, stopped or closed: the questions it has not answered go to 駕駛員,
    /// and what it had not read of them is taken back (〈等回覆〉); one that stopped may still be
    /// woken to answer. Closed, the questions it asked go too.
    pub(in crate::crew) async fn board_withdraw(self: &Arc<Self>, task: &str) {
        let (is_closed, can_wake) = {
            let state = self.state();
            match state.tasks.get(task) {
                Some(found) => (
                    found.state == CrewTaskState::Closed,
                    found.state == CrewTaskState::Stopped && !found.live.is_closing,
                ),
                None => (true, false),
            }
        };
        let wanted = task.to_owned();
        let owed = self
            .store
            .call(move |store| store.crew_owed_questions(&wanted))
            .await;
        match owed {
            Ok(owed) => {
                for question in owed {
                    if Party::author_of(&question).is_member() {
                        self.pass_up_question(&question, CrewPassUp::Withdrawn, task, can_wake)
                            .await;
                    }
                }
            }
            Err(error) => {
                tracing::warn!(task, code = %error.code, "could not read what a task owes");
            }
        }
        if is_closed {
            self.close_asked(task).await;
        }
    }

    /// The task is closed: the threads of the questions it asked close, their time stops and
    /// what was on its way in them is taken back.
    async fn close_asked(&self, task: &str) {
        let wanted = task.to_owned();
        let closed = self
            .store
            .call(move |store| {
                let now = Timestamp::now();
                let close = CrewThreadChange {
                    state: Some(word(&CrewThreadState::Closed)),
                    only_from: vec![
                        word(&CrewThreadState::Open),
                        word(&CrewThreadState::Answered),
                        word(&CrewThreadState::WithLead),
                    ],
                    is_for_you: Some(false),
                    can_wake: Some(None),
                    ..CrewThreadChange::default()
                };
                let mut closed = Vec::new();
                for question in store.crew_asked_questions(&wanted)? {
                    let Some(thread) = store.change_crew_thread(&question.thread, &close, now)?
                    else {
                        continue;
                    };
                    store.end_crew_thread_dues(&thread.id)?;
                    let deliveries = store.crew_thread_deliveries(&thread.id)?;
                    let taken: Vec<CrewDeliveryRecord> = deliveries
                        .into_iter()
                        .filter(|delivery| ON_ITS_WAY.contains(&delivery.stage.as_str()))
                        .collect();
                    for delivery in &taken {
                        store.move_crew_deliveries(
                            &delivery.recipient,
                            std::slice::from_ref(&delivery.post),
                            ON_ITS_WAY,
                            &stage_word(CrewPostStage::Withdrawn),
                            now,
                        )?;
                    }
                    closed.push((thread.goal, thread.id, taken));
                }
                Ok(closed)
            })
            .await;
        let closed = match closed {
            Ok(closed) => closed,
            Err(error) => {
                tracing::warn!(task, code = %error.code, "could not close a closed task's questions");
                return;
            }
        };
        let mut touched = Vec::new();
        let mut goals = Vec::new();
        let mut threads = Vec::new();
        for (goal, thread, taken) in closed {
            for delivery in taken {
                if let Party::Task(recipient) = Party::from_key(&delivery.recipient) {
                    self.edit(&recipient, |found| {
                        leave_digest(found, std::slice::from_ref(&delivery.post))
                    });
                    self.publish_task(&recipient);
                    touched.push(recipient);
                }
            }
            if !goals.contains(&goal) {
                goals.push(goal);
            }
            threads.push(thread);
        }
        self.refresh_marks(&touched).await;
        for goal in &goals {
            self.refresh_waiting(goal).await;
        }
        self.board_changed(&threads).await;
    }

    /// The question goes to 駕駛員, which wakes; `asked` reads it no more, and the person may wake
    /// it to answer when `can_wake`.
    pub(super) async fn pass_up_question(
        self: &Arc<Self>,
        question: &CrewPostRecord,
        why: CrewPassUp,
        asked: &str,
        can_wake: bool,
    ) {
        let now = Timestamp::now();
        let (thread_id, post, recipient) = (
            question.thread.clone(),
            question.id.clone(),
            asked.to_owned(),
        );
        let lead_name = self.lead_name_of(&question.goal);
        let saved = self
            .store
            .call(move |store| {
                // Read and changed in one step: an answer or a decision meanwhile wins.
                let is_open = store
                    .crew_thread(&thread_id)?
                    .is_some_and(|thread| state_of(&thread) == CrewThreadState::Open);
                if !is_open {
                    return Ok(false);
                }
                let change = CrewThreadChange {
                    state: Some(word(&CrewThreadState::WithLead)),
                    only_from: vec![word(&CrewThreadState::Open)],
                    passed_up: Some(Some(word(&why))),
                    can_wake: Some(can_wake.then(|| recipient.clone())),
                    ..CrewThreadChange::default()
                };
                store.change_crew_thread(&thread_id, &change, now)?;
                store.end_crew_thread_dues(&thread_id)?;
                store.move_crew_deliveries(
                    &recipient,
                    std::slice::from_ref(&post),
                    ON_ITS_WAY,
                    &stage_word(CrewPostStage::Withdrawn),
                    now,
                )?;
                store.put_crew_delivery(&CrewDeliveryRecord {
                    post: post.clone(),
                    recipient: LEAD.to_owned(),
                    name: lead_name,
                    stage: stage_word(CrewPostStage::Delivered),
                    changed_at: now,
                })?;
                Ok(true)
            })
            .await;
        if !matches!(saved, Ok(true)) {
            return;
        }
        self.edit(asked, |task| {
            leave_digest(task, std::slice::from_ref(&question.id))
        });
        self.publish_task(asked);
        let meant_for_name = self
            .state()
            .tasks
            .get(asked)
            .map(|task| task.member_name.clone());
        let news = BoardNews::PassedUp {
            thread: question.thread.clone(),
            post: question.id.clone(),
            why,
            from: question.author_task.clone(),
            from_name: text::author_name(question),
            meant_for: Some(asked.to_owned()),
            meant_for_name,
            text: question.text.clone(),
            paths: paths_of(question),
            from_text: question.from_text,
        };
        self.tell(&question.goal, News::Board { board: news }, true)
            .await;
        self.board_turn(&question.goal).await;
        self.answer_waits_go_up(&question.thread).await;
        let mut touched = vec![asked.to_owned()];
        touched.extend(question.author_task.clone());
        self.refresh_marks(&touched).await;
        self.refresh_waiting(&question.goal).await;
        self.board_changed(std::slice::from_ref(&question.thread))
            .await;
    }

    /// The name of the goal's lead card, while it has one.
    pub(super) fn lead_name_of(&self, goal: &str) -> Option<String> {
        let state = self.state();
        let found = state.goals.get(goal)?;
        let project = state.project(&found.project)?;
        project
            .view
            .members
            .iter()
            .find(|member| {
                member.is_lead
                    && matches!(member.worker, cm_proto::TeamMemberRef::Account(account) if Some(account) == found.lead)
            })
            .map(|member| member.name.clone())
    }
}
