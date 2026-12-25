//! Keeping tasks and telling of them: the store is written with the latest state, one write at
//! a time, and what a task does now is told at most about four times a second.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{
    ApiError, CrewClosed, CrewClosedHow, CrewEventKind, CrewSpeaker, CrewTask, CrewTaskState,
    CrewWaitReason, Event,
};
use cm_store::CrewHistoryRecord;
use jiff::Timestamp;
use tokio::time::Instant;

use super::actions::By;
use super::board::Task;
use super::board::record::{from_json, json, word};
use super::board::state::{Event as Move, Refused};
use super::board::view::About;
use super::{Crew, State};

/// A task's activity is told at most this often.
const ACTIVITY_EVERY: Duration = Duration::from_millis(250);

/// The mark of a task's held report; the last colon keeps one id from matching another.
fn report_mark(task: &str) -> String {
    format!("report:{task}:")
}

fn may_hold_report(task: &Task) -> bool {
    matches!(
        task.state,
        CrewTaskState::Waiting | CrewTaskState::Working | CrewTaskState::Asking
    )
}

/// When each task was last told, and whose activity waits to be.
#[derive(Default)]
pub(super) struct Told(Mutex<HashMap<String, Due>>);

#[derive(Debug, Clone, Copy)]
struct Due {
    at: Instant,
    is_waiting: bool,
}

pub(super) fn task_not_found(task: &str) -> ApiError {
    ApiError::not_found("task", task)
}

pub(super) fn refused(refused: &Refused) -> ApiError {
    ApiError::invalid_request(refused.0).with_param("reason", "not_now")
}

/// An entry of a task's history, as it is kept: now.
pub(super) fn history_entry(
    what: CrewEventKind,
    by: Option<CrewSpeaker>,
    text: Option<String>,
) -> CrewHistoryRecord {
    CrewHistoryRecord {
        at: Timestamp::now(),
        speaker: by.map(|by| word(&by)),
        what: word(&what),
        text: text.map(|text| crate::team::stream::clean(&text, 2000)),
        plugin: None,
    }
}

/// The same, by `by`: a plugin's names which plugin.
pub(super) fn history_entry_by(
    what: CrewEventKind,
    by: &By,
    text: Option<String>,
) -> CrewHistoryRecord {
    CrewHistoryRecord {
        plugin: by.plugin().map(json),
        ..history_entry(what, Some(by.speaker()), text)
    }
}

impl State {
    pub(super) fn about(&self, task: &Task, is_live: bool) -> About {
        let card = self.card(task);
        let waits_on = |reason| {
            task.live
                .wait
                .as_ref()
                .is_some_and(|wait| wait.reason == reason)
        };
        About {
            board: self
                .board
                .mark(&task.id)
                .filter(|_| task.state != CrewTaskState::Closed),
            has_card: card.is_some(),
            is_live,
            needs_person: self
                .workers
                .get(&self.sign_in(task).base())
                .is_some_and(super::workers::Worker::needs_person),
            is_stuck: waits_on(CrewWaitReason::Dependency)
                && task
                    .depends_on
                    .iter()
                    .any(|dependency| match self.tasks.get(dependency) {
                        Some(other) => other.state == CrewTaskState::Stopped,
                        None => !self
                            .closed
                            .get(dependency)
                            .is_some_and(|how| *how != CrewClosedHow::Discarded),
                    }),
        }
    }
}

impl Crew {
    pub(super) fn is_live(&self, worker: &cm_proto::TeamMemberRef) -> bool {
        self.engine
            .get()
            .is_some_and(|engine| engine.is_live(worker))
    }

    /// The task as clients see it; a closed one is read from the store.
    pub(crate) async fn task_view(&self, id: &str) -> Result<CrewTask, ApiError> {
        if let Some(view) = self.open_view(id) {
            return Ok(view);
        }
        let task = self.closed_task(id).await?;
        Ok(self.view_of(&task))
    }

    pub(super) fn view_of(&self, task: &Task) -> CrewTask {
        let is_live = self.is_live(&task.worker);
        let about = self.state().about(task, is_live);
        task.view(about)
    }

    /// Open tasks that wait for the person, the longest waiting first.
    pub(crate) fn needing_person(&self) -> Vec<CrewTask> {
        let state = self.state();
        let mut needing: Vec<CrewTask> = state
            .tasks
            .values()
            .map(|task| task.view(state.about(task, self.is_live(&task.worker))))
            .filter(|task| task.next == cm_proto::CrewNext::You)
            .collect();
        needing.sort_by(|left, right| {
            left.since
                .cmp(&right.since)
                .then_with(|| left.id.cmp(&right.id))
        });
        needing
    }

    /// The goal's tasks at work, the latest to start first.
    pub(crate) fn working_of(&self, goal: &str) -> Vec<CrewTask> {
        let state = self.state();
        let mut working: Vec<CrewTask> = state
            .tasks
            .values()
            .filter(|task| task.goal == goal)
            .map(|task| task.view(state.about(task, self.is_live(&task.worker))))
            .filter(|task| task.state == CrewTaskState::Working)
            .collect();
        working.sort_by_key(|task| std::cmp::Reverse(task.since));
        working
    }

    /// How many tasks are at work in the account, with its Claude and with its Codex: each holds
    /// a place in the account's limit of work at once (`task_limit`) until it is done.
    pub(crate) fn working_in(&self, account: InstanceId) -> usize {
        let state = self.state();
        let is_there = |task: &&Task| {
            task.state == CrewTaskState::Working && task.worker.account() == Some(account)
        };
        state.tasks.values().filter(is_there).count()
    }

    pub(crate) fn open_view(&self, id: &str) -> Option<CrewTask> {
        let state = self.state();
        let task = state.tasks.get(id)?;
        let is_live = self.is_live(&task.worker);
        Some(task.view(state.about(task, is_live)))
    }

    /// A task the state does not hold: closed ones stay in the store.
    pub(super) async fn closed_task(&self, id: &str) -> Result<Task, ApiError> {
        if !cm_proto::is_crew_task_id(id) {
            return Err(task_not_found(id));
        }
        let wanted = id.to_owned();
        self.store
            .call(move |store| store.crew_task(&wanted))
            .await?
            .and_then(Task::from_record)
            .ok_or_else(|| task_not_found(id))
    }

    /// Makes sure the state holds the task, so that it can go on.
    pub(super) async fn hold(&self, id: &str) -> Result<(), ApiError> {
        if self.state().tasks.contains_key(id) {
            return Ok(());
        }
        let mut task = self.closed_task(id).await?;
        if task.is_read_only {
            return Err(refused(&Refused(
                "the task is a record from before 協作 was rewritten and can only be read",
            )));
        }
        // Messages left for when it goes on.
        let kept = self.store.call(|store| store.crew_messages()).await?;
        let state = task.state;
        task.live.unread.extend(
            kept.into_iter()
                .filter(|message| message.task == id)
                .map(|message| super::messages::unread(message, state)),
        );
        self.state().tasks.entry(task.id.clone()).or_insert(task);
        Ok(())
    }

    /// Changes a task the state holds; nothing is kept or told yet.
    pub(super) fn edit<T>(&self, id: &str, edit: impl FnOnce(&mut Task) -> T) -> Option<T> {
        self.state().tasks.get_mut(id).map(edit)
    }

    /// Moves a task to its next state, keeps it and tells everyone; refused when it cannot.
    pub(super) async fn apply(&self, id: &str, event: Move) -> Result<(), ApiError> {
        self.apply_with(id, event, |_| {}).await
    }

    /// Like [`Self::apply`], with `edit` made in the same step.
    pub(super) async fn apply_with(
        &self,
        id: &str,
        event: Move,
        edit: impl FnOnce(&mut Task) + Send,
    ) -> Result<(), ApiError> {
        let now = Timestamp::now();
        self.edit(id, |task| {
            task.apply(event, now)?;
            edit(task);
            Ok(())
        })
        .ok_or_else(|| task_not_found(id))?
        .map_err(|error| refused(&error))?;
        self.keep(id).await;
        // A verification's author says how far it is (`review::verify`).
        self.verify_follows(id).await;
        self.publish_dependents(id);
        if self.edit(id, |task| task.variant.is_some()) == Some(true) {
            self.variant_changed(id);
        }
        Ok(())
    }

    /// Whose move it is in the tasks that wait for `id` may have changed with it.
    pub(super) fn publish_dependents(&self, id: &str) {
        let waiting: Vec<String> = {
            let state = self.state();
            state
                .tasks
                .values()
                .filter(|task| {
                    task.state == CrewTaskState::Waiting
                        && task.depends_on.iter().any(|dependency| dependency == id)
                })
                .map(|task| task.id.clone())
                .collect()
        };
        for task in waiting {
            self.publish_task(&task);
        }
    }

    /// Writes the task as it is now and tells everyone. A closed one leaves the state.
    pub(super) async fn keep(&self, id: &str) {
        self.edit(id, super::handin::forget_taken_in);
        self.publish_task(id);
        let is_closed = {
            let _saving = self.saving.lock().await;
            let found = self
                .state()
                .tasks
                .get(id)
                .map(|task| (task.record(), task.state == CrewTaskState::Closed));
            let Some((record, is_closed)) = found else {
                return;
            };
            let saved = self
                .store
                .call(move |store| store.save_crew_task(&record))
                .await;
            if let Err(error) = saved {
                tracing::warn!(task = id, code = %error.code, "could not keep a task");
            }
            self.keep_held_report(id).await;
            self.forget_old_hand_in_ask(id).await;
            is_closed
        };
        // One closed while this wrote it as it was before stays, for its closing to write.
        if is_closed && let Some(goal) = self.let_go(id) {
            self.recount_results(&goal).await;
            self.forget_allowed(id).await;
            self.forget_next_accounts(id).await;
        }
    }

    /// A report held for the end of a turn outlives the daemon.
    async fn keep_held_report(&self, id: &str) {
        let change = self.edit(id, |task| {
            let held = task.live.reported.filter(|_| may_hold_report(task));
            let was_kept = std::mem::replace(&mut task.live.is_report_kept, held.is_some());
            (was_kept || held.is_some()).then_some(held)
        });
        let Some(Some(held)) = change else { return };
        let key = report_mark(id);
        let kept = self
            .store
            .call(move |store| match held {
                Some(held) => store.set_crew_mark(&key, &json(&held)),
                None => store.forget_crew_marks(&key).map(drop),
            })
            .await;
        if let Err(error) = kept {
            tracing::warn!(task = id, code = %error.code, "could not keep a held report");
        }
    }

    /// Puts back the held reports an earlier daemon kept, before its tasks go on.
    pub(super) async fn recall_held_reports(&self) -> Result<(), ApiError> {
        let ids: Vec<String> = {
            let state = self.state();
            let may_hold = state.tasks.values().filter(|task| may_hold_report(task));
            may_hold.map(|task| task.id.clone()).collect()
        };
        let found = self
            .store
            .call(move |store| {
                ids.into_iter()
                    .map(|id| Ok((store.crew_mark(&report_mark(&id))?, id)))
                    .collect::<Result<Vec<_>, cm_store::StoreError>>()
            })
            .await?;
        for (held, id) in found {
            let Some(held) = held.as_deref().and_then(from_json) else {
                continue;
            };
            self.edit(&id, |task| {
                task.live.reported = Some(held);
                task.live.is_report_kept = true;
                // The run that takes it up settles with it.
                task.live.is_retry = true;
            });
        }
        Ok(())
    }

    /// A closed task whose run ended stays only in the store. The goal, when the task closed
    /// just now.
    fn let_go(&self, id: &str) -> Option<String> {
        let mut state = self.state();
        let task = state.tasks.get(id)?;
        let closed = task
            .closed
            .clone()
            .filter(|_| task.state == CrewTaskState::Closed)?;
        let ended = {
            let mut ended = super::results::Ended::default();
            ended.add(task);
            ended
        };
        let goal = task.goal.clone();
        let project = task.project.clone();
        let is_running = task.live.run.is_some();
        let is_new = state.closed.insert(id.to_owned(), closed.how).is_none();
        if is_new && let Some(goal) = state.goals.get_mut(&goal) {
            goal.closed = goal.closed.saturating_add(1);
            goal.ended.landed = goal.ended.landed.saturating_add(ended.landed);
            goal.ended.merged = goal.ended.merged.saturating_add(ended.merged);
        }
        if !is_running {
            state.tasks.remove(id);
            state.board.forget_task(id);
        }
        drop(state);
        if is_new {
            // Scopes overlap only among tasks that are not closed.
            self.refresh_overlaps(&project);
        }
        is_new.then_some(goal)
    }

    /// A closed task goes on: it is open again.
    pub(super) fn reopened(&self, id: &str) {
        let mut state = self.state();
        let Some((goal, project)) = state
            .tasks
            .get(id)
            .map(|task| (task.goal.clone(), task.project.clone()))
        else {
            return;
        };
        state.closed.remove(id);
        if let Some(goal) = state.goals.get_mut(&goal) {
            goal.closed = goal.closed.saturating_sub(1);
        }
        drop(state);
        self.refresh_overlaps(&project);
        // How it had ended is not known here any more: the store says.
        self.recount_later(&goal);
    }

    pub(super) fn publish_task(&self, id: &str) {
        let Some(view) = self.open_view(id) else {
            return;
        };
        self.lock_told().insert(
            id.to_owned(),
            Due {
                at: Instant::now(),
                is_waiting: false,
            },
        );
        let (goal, project) = (view.goal.clone(), view.project.clone());
        self.events.publish(Event::CrewTask(Box::new(view)));
        self.publish_counts(&goal);
        self.inbox_changed(Some(&project));
    }

    /// The task's activity changed: told now, or soon.
    pub(super) fn publish_activity(&self, id: &str) {
        let wait = {
            let mut told = self.lock_told();
            let now = Instant::now();
            let due = told.entry(id.to_owned()).or_insert(Due {
                at: now - ACTIVITY_EVERY,
                is_waiting: false,
            });
            if due.is_waiting {
                return;
            }
            let wait = ACTIVITY_EVERY.saturating_sub(now.duration_since(due.at));
            due.is_waiting = !wait.is_zero();
            wait
        };
        if wait.is_zero() {
            self.publish_task(id);
            return;
        }
        let (Some(crew), id) = (self.arc(), id.to_owned()) else {
            return;
        };
        tokio::spawn(async move {
            tokio::time::sleep(wait).await;
            crew.publish_task(&id);
        });
    }

    fn lock_told(&self) -> std::sync::MutexGuard<'_, HashMap<String, Due>> {
        let mut told = self.told.0.lock().unwrap_or_else(PoisonError::into_inner);
        if told.len() > 1024 {
            told.retain(|_, due| due.is_waiting || due.at.elapsed() < Duration::from_secs(60));
        }
        told
    }

    /// Tells of the worker's waiting tasks: whose move it is in them may have changed.
    pub(super) fn publish_tasks_of_worker(&self, worker: &cm_proto::TeamMemberRef) {
        // Either sign-in's: what a task shows is worked out anew.
        let ids: Vec<String> = self
            .state()
            .tasks
            .values()
            .filter(|task| task.worker == *worker && task.state == CrewTaskState::Waiting)
            .map(|task| task.id.clone())
            .collect();
        for id in ids {
            self.publish_task(&id);
        }
    }

    /// Tells of every task of a card: it changed, or is gone.
    pub(super) fn publish_tasks_of_member(&self, member: &str) {
        let ids: Vec<String> = self
            .state()
            .tasks
            .values()
            .filter(|task| task.member.as_deref() == Some(member))
            .map(|task| task.id.clone())
            .collect();
        for id in ids {
            self.publish_task(&id);
        }
    }

    /// Adds what happened to the task's history.
    pub(super) async fn note(
        &self,
        id: &str,
        what: CrewEventKind,
        by: Option<CrewSpeaker>,
        text: Option<String>,
    ) {
        // A plugin's entry names which plugin: `note_by` writes it.
        debug_assert_ne!(by, Some(CrewSpeaker::Plugin));
        self.keep_note(id, history_entry(what, by, text)).await;
    }

    /// [`Self::note`], by `by`.
    pub(super) async fn note_by(
        &self,
        id: &str,
        what: CrewEventKind,
        by: &By,
        text: Option<String>,
    ) {
        self.keep_note(id, history_entry_by(what, by, text)).await;
    }

    async fn keep_note(&self, id: &str, entry: CrewHistoryRecord) {
        let task = id.to_owned();
        let added = self
            .store
            .call(move |store| store.add_crew_history(&task, &entry))
            .await;
        if let Err(error) = added {
            tracing::warn!(task = id, code = %error.code, "could not add to a task's history");
        }
    }

    /// Reads how the closed tasks that open ones depend on were closed.
    pub(super) async fn recall_closed(&self) -> Result<(), ApiError> {
        let wanted: Vec<String> = {
            let state = self.state();
            state
                .tasks
                .values()
                .flat_map(|task| &task.depends_on)
                .filter(|id| !state.tasks.contains_key(*id) && !state.closed.contains_key(*id))
                .cloned()
                .collect()
        };
        if wanted.is_empty() {
            return Ok(());
        }
        let found = self
            .store
            .call(move |store| store.closed_crew_tasks(&wanted))
            .await?;
        let mut state = self.state();
        for (id, closed) in found {
            if let Some(closed) = closed.as_deref().and_then(from_json::<CrewClosed>) {
                state.closed.insert(id, closed.how);
            }
        }
        Ok(())
    }

    /// Nudges the workers' view to be told again soon.
    pub(super) fn tell_workers(&self) {
        self.workers_wake.notify_one();
        self.inbox_changed(None);
    }

    /// Runs `work` on the crew until the daemon closes.
    pub(super) fn spawn<F>(self: &Arc<Self>, work: F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        self.runs.spawn(work);
    }

    /// Does `work` to its end, whatever becomes of who waits for it: a turn that is stopped, or
    /// a connection that closes, cuts no change and no git short. `None` when it failed inside.
    pub(super) async fn finish<F>(self: &Arc<Self>, work: F) -> Option<F::Output>
    where
        F: std::future::Future + Send + 'static,
        F::Output: Send + 'static,
    {
        match self.runs.spawn(work).await {
            Ok(done) => Some(done),
            Err(error) => {
                tracing::error!(%error, "work of the crew failed inside Claude Manager");
                None
            }
        }
    }
}
