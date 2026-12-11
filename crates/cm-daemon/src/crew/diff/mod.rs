//! A task's changes for the app's Changes view (`crew.taskDiff`): files with their counts, and
//! one file's hunks, within size limits. Which commits are compared follows how the task stands.

use std::sync::Arc;

use cm_proto::{ApiError, CrewClosedHow, CrewHandInState, CrewTaskDiff, CrewTaskDiffQuery};

use super::Crew;
use super::board::Task;
use super::directory::validate::invalid;
use super::git::{Compare, Diffed, TaskGit};
use super::handin::is_pending;

const MAX_PATH_BYTES: usize = 4096;

/// Comparing may start an account's Linux and reads much: one at a time.
#[derive(Default)]
pub(super) struct Diffs {
    turn: tokio::sync::Mutex<()>,
}

impl Crew {
    /// `crew.taskDiff`.
    pub(crate) async fn task_diff(
        self: &Arc<Self>,
        query: &CrewTaskDiffQuery,
    ) -> Result<CrewTaskDiff, ApiError> {
        if query
            .path
            .as_ref()
            .is_some_and(|path| path.len() > MAX_PATH_BYTES || path.contains('\0'))
        {
            return Err(invalid("path", "invalid", "that is not a changed file"));
        }
        let open = self.state().tasks.get(&query.task).cloned();
        let task = match open {
            Some(task) => task,
            None => self.closed_task(&query.task).await?,
        };
        let goal = self.goal_git(&task.goal)?;
        let _turn = self.diffs.turn.lock().await;
        let diffed: Diffed = self
            .repos
            .diff(
                goal,
                TaskGit::of(&task),
                compare_of(&task),
                query.path.clone(),
            )
            .await
            .map_err(|problem| {
                ApiError::invalid_request(format!("the changes could not be read: {problem}"))
                    .with_param("reason", "git")
            })?;
        Ok(CrewTaskDiff {
            task: task.id,
            files: diffed.files,
            path: diffed.path,
            hunks: diffed.hunks,
            is_binary: diffed.is_binary,
            is_cut: diffed.is_cut,
            base: diffed.base,
            head: diffed.head,
        })
    }
}

/// A merged task is compared by what went in; a handed-in one by what was handed in; a closed
/// one by its branch; any other by what it has now.
fn compare_of(task: &Task) -> Compare {
    let handed = task.hand_in.as_ref();
    match &task.closed {
        Some(closed) if closed.how == CrewClosedHow::Merged => {
            let through_queue = handed
                .filter(|hand_in| hand_in.state == CrewHandInState::Merged)
                .and_then(|hand_in| hand_in.commit.clone());
            match (through_queue, &closed.commit) {
                (Some(head), _) => Compare::Upto { head },
                (None, Some(commit)) => Compare::Merge {
                    commit: commit.clone(),
                },
                (None, None) => Compare::Branch,
            }
        }
        Some(_) => Compare::Branch,
        None => match handed.and_then(|hand_in| hand_in.commit.clone()) {
            Some(head) if is_pending(task) => Compare::Upto { head },
            _ => Compare::Open,
        },
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::{CrewClosed, CrewHandIn, TeamActor};
    use jiff::Timestamp;
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::crew::board::record::tests::task;

    fn closed(how: CrewClosedHow, commit: Option<&str>) -> Option<CrewClosed> {
        Some(CrewClosed {
            how,
            commit: commit.map(str::to_owned),
            by: TeamActor::User,
            at: Timestamp::now(),
            keeps_worktree: false,
            landed_at: None,
        })
    }

    #[test]
    fn what_is_compared_follows_how_the_task_stands() {
        let mut found = task("t00001");
        assert_eq!(compare_of(&found), Compare::Open);
        found.closed = closed(CrewClosedHow::Merged, Some("abc1234"));
        let merge = Compare::Merge {
            commit: "abc1234".into(),
        };
        assert_eq!(compare_of(&found), merge);
        found.hand_in = Some(CrewHandIn {
            state: CrewHandInState::Merged,
            id: None,
            position: None,
            reason: None,
            commit: Some("def5678".into()),
            merged_commit: Some("abc1234".into()),
            by_hand: true,
            is_released: false,
            at: Timestamp::now(),
            checked_at: None,
            returned: 0,
        });
        let handed = Compare::Upto {
            head: "def5678".into(),
        };
        assert_eq!(compare_of(&found), handed);
        found.closed = closed(CrewClosedHow::Kept, None);
        assert_eq!(compare_of(&found), Compare::Branch);
    }
}
