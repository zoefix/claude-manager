//! What the boards keep at hand in the crew's state, and reading it all as the crew starts.

use std::collections::HashMap;
use std::sync::Arc;

use cm_proto::{ApiError, CrewBoardMode, CrewTaskBoard, CrewTaskState, CrewThread};
use jiff::Timestamp;

use super::marks::Waiting;
use crate::crew::Crew;
use crate::crew::board::state::Refused;
use crate::crew::persist::{refused, task_not_found};

/// What the goals' boards keep at hand, in the crew's state.
#[derive(Debug, Default)]
pub(crate) struct Held {
    /// Files read from tasks' worktrees, and when.
    pub(super) changed: HashMap<String, (tokio::time::Instant, Vec<String>)>,
    /// Each open task's mark.
    pub(super) marks: HashMap<String, CrewTaskBoard>,
    /// By goal: threads that wait for 駕駛員 or the person, oldest change first.
    pub(super) waiting: HashMap<String, Vec<Waiting>>,
    /// By goal: the same, whole, the latest changed first, at most 50.
    pub(super) passed: HashMap<String, Vec<CrewThread>>,
    /// By goal: what its board cost this hour.
    pub(super) hours: HashMap<String, cm_store::CrewBoardHour>,
    /// By task: what it claimed.
    pub(super) claims: HashMap<String, Vec<String>>,
    /// By goal: its pinned decisions, newest first.
    pub(super) decisions: HashMap<String, Vec<cm_store::CrewPostRecord>>,
    /// One post at a time of each author: its limits are checked and kept in one go.
    pub(super) locks: HashMap<String, Arc<tokio::sync::Mutex<()>>>,
    /// When the questions' time was last counted, while the daemon runs.
    pub(super) ticked: Option<Timestamp>,
}

impl Held {
    /// A task's mark, while it has something to show.
    pub(in crate::crew) fn mark(&self, task: &str) -> Option<CrewTaskBoard> {
        self.marks
            .get(task)
            .filter(|mark| !mark.is_empty())
            .cloned()
    }

    /// Forgets what was kept of a task that left the crew's state.
    pub(in crate::crew) fn forget_task(&mut self, task: &str) {
        self.changed.remove(task);
        self.marks.remove(task);
        self.claims.remove(task);
        self.locks.remove(task);
    }
}

impl Crew {
    /// The lock that keeps one author's posts one at a time.
    pub(in crate::crew) fn lock_of(&self, key: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut state = self.state();
        Arc::clone(state.board.locks.entry(key.to_owned()).or_default())
    }

    /// Refuses a member's board call while its project's board is off.
    pub(in crate::crew) fn board_is_on_for(&self, task: &str) -> Result<(), ApiError> {
        let mode = {
            let state = self.state();
            let found = state.tasks.get(task).ok_or_else(|| task_not_found(task))?;
            if found.state == CrewTaskState::Closed {
                return Err(refused(&Refused("the task is closed")));
            }
            state
                .project(&found.project)
                .map_or(CrewBoardMode::On, |project| project.view.board)
        };
        if mode == CrewBoardMode::Off {
            return Err(refused(&Refused(
                "the project's board is off: ask the pilot with ask, or report",
            )));
        }
        Ok(())
    }

    /// Reads what the boards keep, as the crew is read: digests waiting for tasks, marks,
    /// claims, decisions, threads waiting for 駕駛員 or the person, and the hours' turns.
    pub(in crate::crew) async fn load_board(&self) -> Result<(), ApiError> {
        self.restore_hours().await?;
        self.restore_digests().await?;
        let (tasks, goals): (Vec<String>, Vec<String>) = {
            let state = self.state();
            (
                state.tasks.keys().cloned().collect(),
                state.goals.keys().cloned().collect(),
            )
        };
        let wanted = tasks.clone();
        let claims = self
            .store
            .call(move |store| {
                wanted
                    .into_iter()
                    .map(|task| {
                        let claimed =
                            store.crew_task_paths_of(&task, cm_store::CrewPathKind::Claimed)?;
                        Ok((task, claimed))
                    })
                    .collect::<Result<Vec<_>, cm_store::StoreError>>()
            })
            .await?;
        {
            let mut state = self.state();
            for (task, claimed) in claims {
                if !claimed.is_empty() {
                    state.board.claims.insert(task, claimed);
                }
            }
        }
        for goal in &goals {
            self.refresh_decisions(goal).await;
            self.refresh_waiting(goal).await;
        }
        self.refresh_marks(&tasks).await;
        Ok(())
    }

    /// The goal was archived: its threads close, what was on its way in them is taken back,
    /// and whoever waited for an answer in them goes on.
    pub(in crate::crew) async fn board_archived(&self, goal: &str) {
        let wanted = goal.to_owned();
        let closed = self
            .store
            .call(move |store| store.close_crew_threads(&wanted, Timestamp::now()))
            .await;
        let closed = match closed {
            Ok(closed) => closed,
            Err(error) => {
                tracing::warn!(goal, code = %error.code, "could not close an archived goal's threads");
                return;
            }
        };
        for thread in &closed {
            self.end_answer_waits(thread, false).await;
        }
        let tasks: Vec<String> = {
            let mut state = self.state();
            let mut touched = Vec::new();
            for task in state.tasks.values_mut().filter(|task| task.goal == goal) {
                let before = task.live.unread.len();
                task.live.unread.retain(|unread| !unread.is_open_digest());
                if task.live.unread.len() != before {
                    touched.push(task.id.clone());
                }
            }
            touched
        };
        for task in &tasks {
            self.publish_task(task);
        }
        let all: Vec<String> = self
            .state()
            .tasks
            .values()
            .filter(|task| task.goal == goal)
            .map(|task| task.id.clone())
            .collect();
        self.refresh_marks(&all).await;
        self.refresh_waiting(goal).await;
        self.board_changed(&closed).await;
    }
}
