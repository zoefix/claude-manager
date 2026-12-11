//! External conditions the lead watches and members wait for (`docs/crew.md`): a time, a file
//! or any of several, a line in a log, a host job of their own or a process of one. The daemon
//! checks them without any model, across restarts.
//!
//! A task that waits has `Live::hold` set, and the scheduler holds it while it is; a transition
//! out of `waiting` clears it.

mod answer;
mod check;
mod condition;
mod hold;
pub(in crate::crew) mod paths;
mod prepare;
#[cfg(all(test, unix))]
mod races;
mod roots;
#[cfg(all(test, unix))]
mod tests;
mod tools;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cm_proto::{ApiError, CrewCondition, CrewWatch, CrewWatchState};
use serde::Deserialize;

use self::check::ReadTo;
use self::condition::Fields;
pub(in crate::crew) use self::condition::words as condition_words;
use super::Crew;
use super::directory::project_not_found;

/// Ended watches a project's list shows besides the pending ones.
const ENDED_SHOWN: u32 = 50;
/// Waits a task's detail shows.
const TASK_SHOWN: u32 = 20;
const CANCELLED_BY_PERSON: &str = "the person cancelled it";
const CANCELLED_BY_LEAD: &str = "the pilot cancelled it";

/// What the waits keep while the daemon lives.
#[derive(Default)]
pub(super) struct Waits {
    /// How far each watched log was read, by watch.
    read: Mutex<HashMap<String, ReadTo>>,
    /// Answers' waits: when each was last looked at, and the milliseconds it had left then.
    answer_left: Mutex<HashMap<String, (jiff::Timestamp, i64)>>,
}

impl Waits {
    fn read(&self) -> MutexGuard<'_, HashMap<String, ReadTo>> {
        self.read.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn answer_left(&self) -> MutexGuard<'_, HashMap<String, (jiff::Timestamp, i64)>> {
        self.answer_left
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// The lead's `watch`. Exactly one condition with `add`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WatchArgs {
    /// `add` (the default), `list` or `cancel`.
    #[serde(default)]
    pub(super) op: Option<String>,
    /// With `cancel`.
    #[serde(default)]
    pub(super) id: Option<String>,
    #[serde(default)]
    pub(super) label: Option<String>,
    /// RFC 3339.
    #[serde(default)]
    pub(super) at: Option<String>,
    #[serde(default)]
    pub(super) after_minutes: Option<u32>,
    #[serde(default)]
    pub(super) file: Option<String>,
    /// Any of them.
    #[serde(default)]
    pub(super) files: Vec<String>,
    #[serde(default)]
    pub(super) log: Option<String>,
    #[serde(default)]
    pub(super) contains: Option<String>,
    #[serde(default)]
    pub(super) pid: Option<u32>,
    #[serde(default)]
    pub(super) job: Option<String>,
    /// Until it is given up on.
    #[serde(default)]
    pub(super) hours: Option<u32>,
}

/// A member's `wait`. Exactly one condition.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WaitArgs {
    #[serde(default)]
    pub(super) at: Option<String>,
    #[serde(default)]
    pub(super) after_minutes: Option<u32>,
    #[serde(default)]
    pub(super) file: Option<String>,
    /// Any of them.
    #[serde(default)]
    pub(super) files: Vec<String>,
    #[serde(default)]
    pub(super) log: Option<String>,
    #[serde(default)]
    pub(super) contains: Option<String>,
    #[serde(default)]
    pub(super) pid: Option<u32>,
    #[serde(default)]
    pub(super) job: Option<String>,
    #[serde(default)]
    pub(super) hours: Option<u32>,
    /// What it will do then.
    #[serde(default)]
    pub(super) note: Option<String>,
    /// The answer to one of its own board questions: the question's post or thread id
    /// (`docs/crew-board.md`〈等回覆〉). Alone, or with `hours` and `note`.
    #[serde(default)]
    pub(in crate::crew) answer: Option<String>,
}

impl Crew {
    /// `crew.watches`.
    pub(crate) async fn watches(&self, project: &str) -> Result<Vec<CrewWatch>, ApiError> {
        if self.state().project(project).is_none() {
            return Err(project_not_found(project));
        }
        let wanted = project.to_owned();
        let records = self
            .store
            .call(move |store| store.crew_project_watches(&wanted, ENDED_SHOWN))
            .await?;
        Ok(records.into_iter().filter_map(condition::view).collect())
    }

    /// `crew.cancelWatch`: a member that waited goes on, the lead hears of its own.
    pub(crate) async fn cancel_watch(self: &Arc<Self>, watch: &str) -> Result<CrewWatch, ApiError> {
        let record = self.watch_record(watch).await?;
        let ended = self
            .end_watch(
                &record.id,
                CrewWatchState::Cancelled,
                Some(CANCELLED_BY_PERSON),
            )
            .await
            .ok_or_else(ended_already)?;
        self.tell_cancelled(&ended, CANCELLED_BY_PERSON).await;
        Ok(ended)
    }

    /// The person stopped the goal: what its lead watches no longer wakes it.
    pub(super) async fn end_lead_watches(&self, goal: &str) {
        let records = match self.store.call(|store| store.pending_crew_watches()).await {
            Ok(records) => records,
            Err(error) => {
                tracing::warn!(code = %error.code, "could not read the crew's watches");
                return;
            }
        };
        for record in records {
            if record.goal == goal && record.task.is_none() {
                let why = Some("the person stopped the goal");
                self.end_watch(&record.id, CrewWatchState::Cancelled, why)
                    .await;
            }
        }
    }

    /// A task's waits, newest first (`crew.task`).
    pub(super) async fn task_watches(&self, task: &str) -> Result<Vec<CrewWatch>, ApiError> {
        let wanted = task.to_owned();
        let records = self
            .store
            .call(move |store| store.crew_task_watches(&wanted, TASK_SHOWN))
            .await?;
        Ok(records.into_iter().filter_map(condition::view).collect())
    }

    /// Whether the task waits for the host job `key`, or was woken as it ended.
    pub(in crate::crew) async fn waits_for_job(&self, task: &str, key: &str) -> bool {
        self.task_watches(task).await.is_ok_and(|watches| {
            watches.iter().any(|watch| {
                matches!(&watch.condition, CrewCondition::Job { job } if job == key)
                    && matches!(watch.state, CrewWatchState::Pending | CrewWatchState::Met)
            })
        })
    }

    async fn watch_record(&self, watch: &str) -> Result<cm_store::CrewWatchRecord, ApiError> {
        let wanted = watch.to_owned();
        self.store
            .call(move |store| store.crew_watch(&wanted))
            .await?
            .ok_or_else(|| ApiError::not_found("watch", crate::team::stream::clean(watch, 20)))
    }
}

fn ended_already() -> ApiError {
    ApiError::invalid_request("that watch has ended already").with_param("reason", "ended")
}

impl WatchArgs {
    fn fields(&self) -> Fields<'_> {
        Fields {
            at: self.at.as_deref(),
            after_minutes: self.after_minutes,
            file: self.file.as_deref(),
            files: &self.files,
            log: self.log.as_deref(),
            contains: self.contains.as_deref(),
            pid: self.pid,
            job: self.job.as_deref(),
        }
    }
}

impl WaitArgs {
    fn fields(&self) -> Fields<'_> {
        Fields {
            at: self.at.as_deref(),
            after_minutes: self.after_minutes,
            file: self.file.as_deref(),
            files: &self.files,
            log: self.log.as_deref(),
            contains: self.contains.as_deref(),
            pid: self.pid,
            job: self.job.as_deref(),
        }
    }
}
