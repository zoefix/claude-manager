//! Handing finished work to the project's own merge queue (`docs/crew.md`), with the commands
//! the person set, which run on this computer with the task only in environment variables.

mod ask;
mod back;
mod change;
#[cfg(test)]
mod checks;
mod command;
mod output;
mod poll;
#[cfg(test)]
mod races;
#[cfg(unix)]
mod records;
#[cfg(test)]
mod returns;
mod send;
mod settle;
#[cfg(test)]
mod tests;
mod words;

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use cm_proto::{ApiError, CrewHandIn, CrewHandInCommands, CrewHandInState, CrewTaskState};
use jiff::Timestamp;
use tokio::sync::{Notify, OwnedMutexGuard};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

pub(super) use self::ask::{ASKS_FIRST, HandInAsk};
pub(super) use self::words::{next_step, waits_on};
use super::Crew;
use super::actions::By;
use super::board::Task;

/// How soon after someone had a hand-in looked at they may have it looked at again.
const CHECK_AGAIN: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(super) struct HandIns {
    shell: OnceLock<command::Shell>,
    runs: command::Runs,
    track: Mutex<Track>,
    /// Wakes the polling loop.
    wake: Notify,
    /// Held by task while its hand-in is changed.
    changing: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

/// What of hand-ins only lives while the daemon does.
#[derive(Default)]
struct Track {
    /// The hand-in commands this daemon started, by task: cancelled to stop them.
    commands: HashMap<String, CancellationToken>,
    /// The latest run of the status command for each task.
    asking: HashMap<String, CancellationToken>,
    /// Who handed each task in; the person after a restart.
    by: HashMap<String, By>,
    /// When each pending hand-in is looked at next.
    due: HashMap<String, poll::Due>,
    /// When someone last had each task's hand-in looked at now.
    checked: HashMap<String, Instant>,
}

impl HandIns {
    /// What the commands start is noted under `data`, the daemon's data folder.
    pub(super) fn new(data: &Path) -> Self {
        Self {
            runs: command::Runs::noted_in(data.join("hand-in-runs")),
            ..Self::default()
        }
    }

    fn track(&self) -> MutexGuard<'_, Track> {
        self.track.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits until nothing else changes the task's hand-in: a change by hand, and what its
    /// command or the status command found, never overwrite one another halfway.
    async fn changing(&self, task: &str) -> OwnedMutexGuard<()> {
        let lock = {
            let mut changing = self.changing.lock().unwrap_or_else(PoisonError::into_inner);
            // Kept only while someone holds or waits for it.
            changing.retain(|_, lock| Arc::strong_count(lock) > 1);
            Arc::clone(changing.entry(task.to_owned()).or_default())
        };
        lock.lock_owned().await
    }

    fn shell(&self) -> &command::Shell {
        self.shell.get_or_init(command::Shell::login)
    }

    fn begin(&self, task: &str, closing: &CancellationToken) -> CancellationToken {
        let cancel = closing.child_token();
        let mut track = self.track();
        if let Some(old) = track.commands.insert(task.to_owned(), cancel.clone()) {
            old.cancel();
        }
        cancel
    }

    fn asking(&self, task: &str, closing: &CancellationToken) -> CancellationToken {
        let cancel = closing.child_token();
        self.track().asking.insert(task.to_owned(), cancel.clone());
        cancel
    }

    /// Ends the commands running for the task.
    fn stop(&self, task: &str) {
        let track = self.track();
        let running = [track.commands.get(task), track.asking.get(task)];
        running
            .into_iter()
            .flatten()
            .for_each(CancellationToken::cancel);
    }

    /// Whether this daemon started a hand-in command for the task.
    fn is_running(&self, task: &str) -> bool {
        self.track().commands.contains_key(task)
    }

    /// Notes that someone has the task's hand-in looked at now; false within
    /// [`CHECK_AGAIN`] of the last time.
    fn may_check(&self, task: &str, now: Instant) -> bool {
        let mut track = self.track();
        if track
            .checked
            .get(task)
            .is_some_and(|last| now < *last + CHECK_AGAIN)
        {
            return false;
        }
        track.checked.insert(task.to_owned(), now);
        true
    }

    fn handed(&self, task: &str, by: By) {
        self.track().by.insert(task.to_owned(), by);
    }

    fn handed_by(&self, task: &str) -> By {
        self.track().by.get(task).copied().unwrap_or(By::You)
    }

    fn forget(&self, task: &str) {
        let mut track = self.track();
        track.commands.remove(task);
        track.asking.remove(task);
        track.by.remove(task);
        track.due.remove(task);
        track.checked.remove(task);
    }
}

/// Handed in, and not yet confirmed merged, rejected or withdrawn: it is neither cleaned,
/// closed, moved nor sent anything.
pub(super) fn is_pending(task: &Task) -> bool {
    task.state != CrewTaskState::Closed
        && task
            .hand_in
            .as_ref()
            .is_some_and(|hand_in| match hand_in.state {
                CrewHandInState::Sending | CrewHandInState::Queued | CrewHandInState::Verifying => {
                    true
                }
                // One that was closed with it and goes on again has left it behind.
                CrewHandInState::Merged => {
                    task.settled_at.is_some_and(|settled| settled <= hand_in.at)
                }
                CrewHandInState::Rejected | CrewHandInState::Withdrawn => false,
            })
}

/// Why what a pending hand-in does not allow is refused.
pub(super) fn handed_in() -> ApiError {
    ApiError::invalid_request(
        "the task is handed in and not merged yet; withdraw the hand-in first",
    )
    .with_param("reason", "handed_in")
}

/// Drops a merged hand-in once its task goes on again.
pub(super) fn forget_taken_in(task: &mut Task) {
    let is_over = task.state != CrewTaskState::Closed
        && !is_pending(task)
        && task
            .hand_in
            .as_ref()
            .is_some_and(|hand_in| hand_in.state == CrewHandInState::Merged);
    if is_over {
        task.hand_in = None;
    }
}

/// Tasks that depend on it need not wait for it any more.
pub(super) fn lets_go(task: &Task) -> bool {
    task.hand_in
        .as_ref()
        .is_some_and(|hand_in| hand_in.is_released)
}

impl Crew {
    fn hand_in_commands(&self, task: &str) -> Option<CrewHandInCommands> {
        let state = self.state();
        let task = state.tasks.get(task)?;
        state.project(&task.project)?.view.hand_in.clone()
    }

    /// Ends what the commands of an earlier daemon, which crashed, left running. Blocks.
    pub(super) fn end_left_commands(&self) {
        self.hand_ins.runs.end_left();
    }

    /// Whether crew `merge` of the task hands it in instead.
    pub(super) fn hands_in(&self, task: &str) -> bool {
        self.hand_in_commands(task).is_some()
    }

    /// Ends what runs for the hand-ins of tasks that are gone.
    pub(super) fn end_hand_ins(&self, tasks: &[String]) {
        for task in tasks {
            self.hand_ins.stop(task);
            self.hand_ins.forget(task);
        }
    }

    pub(super) fn is_handed_in(&self, task: &str) -> bool {
        self.state().tasks.get(task).is_some_and(is_pending)
    }

    /// Refuses what a pending hand-in does not allow.
    pub(super) fn check_not_pending(&self, task: &str) -> Result<(), ApiError> {
        if self.is_handed_in(task) {
            return Err(handed_in());
        }
        Ok(())
    }

    /// Keeps `.claude/crew-files/` out of the repository of the goal.
    pub(super) async fn exclude_crew_files(&self, goal: &str) -> Result<(), String> {
        let goal = self.goal_git(goal).map_err(|error| error.message)?;
        self.repos.exclude_reports(goal).await
    }

    /// Changes the hand-in made at `at` while it is pending, then keeps and tells the task;
    /// whether it was there.
    async fn change_pending(
        &self,
        task: &str,
        at: Timestamp,
        change: impl FnOnce(&mut CrewHandIn) + Send,
    ) -> bool {
        let is_there = self.edit(task, |found| {
            if !is_pending(found) {
                return false;
            }
            match &mut found.hand_in {
                Some(hand_in) if hand_in.at == at => {
                    change(hand_in);
                    true
                }
                _ => false,
            }
        }) == Some(true);
        if is_there {
            self.keep(task).await;
            self.publish_dependents(task);
        }
        is_there
    }
}
