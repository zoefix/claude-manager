//! `crew.clearClosedWorktrees`: the worktrees of a project's closed tasks, cleared at the
//! person's word (2147D2GJ), one after another. One kept on purpose, or that the project keeps
//! once merged, stays; git's side is stricter than the background clean-up's (`git/clear.rs`).

use std::sync::Arc;

use cm_proto::{
    ApiError, CrewClearedWorktrees, CrewKeptWorktree, CrewTaskState, CrewWorktreeStays,
    MAX_CREW_WORKTREES,
};

use super::list::Owner;
use crate::crew::Crew;
use crate::crew::actions::{is_kept, is_merged};
use crate::crew::board::Task;
use crate::crew::directory::project_not_found;
use crate::crew::git::{Stays, Still, TaskGit};

impl Crew {
    /// `crew.clearClosedWorktrees`.
    pub(in crate::crew) async fn clear_closed_worktrees(
        self: &Arc<Self>,
        project: &str,
    ) -> Result<CrewClearedWorktrees, ApiError> {
        let keeps_merged = self
            .state()
            .project(project)
            .ok_or_else(|| project_not_found(project))?
            .view
            .keep_merged_worktrees;
        let mut removed = 0_u32;
        let mut kept = Vec::new();
        for found in self.found_worktrees(project).await? {
            let Owner::Task(task) = found.owner else {
                continue;
            };
            if task.state != CrewTaskState::Closed {
                continue;
            }
            let recorded = task.worktree.clone().unwrap_or_default();
            let stays = if is_kept(&task) {
                Some(Stays::because(CrewWorktreeStays::Kept))
            } else if keeps_merged && is_merged(&task) {
                Some(Stays::because(CrewWorktreeStays::KeepsMerged))
            } else if !self.is_nobodys(&task.id, &recorded) {
                Some(Stays::because(CrewWorktreeStays::InUse))
            } else {
                self.clear_one(&task, &recorded).await
            };
            match stays {
                None => {
                    removed += 1;
                    self.worktrees.sizes.forget(&found.path);
                }
                Some(stays) => kept.push(CrewKeptWorktree {
                    path: found.path.display().to_string(),
                    task: task.id.clone(),
                    title: task.title.clone(),
                    why: stays.why,
                    detail: stays.detail,
                }),
            }
        }
        let kept_total = u32::try_from(kept.len()).unwrap_or(u32::MAX);
        kept.truncate(MAX_CREW_WORKTREES);
        Ok(CrewClearedWorktrees {
            removed,
            kept,
            kept_total,
            worktrees: self.worktrees(project).await?,
        })
    }

    /// `None` once it is gone.
    async fn clear_one(self: &Arc<Self>, task: &Task, recorded: &str) -> Option<Stays> {
        let goal = match self.goal_git(&task.goal) {
            Ok(goal) => goal,
            Err(error) => return Some(Stays::other(error.message)),
        };
        let still: Still = {
            let (crew, id, recorded) = (Arc::clone(self), task.id.clone(), recorded.to_owned());
            Arc::new(move || crew.is_nobodys(&id, &recorded))
        };
        let cleared = self
            .repos
            .clear(goal, TaskGit::of(task), is_merged(task), still)
            .await;
        match cleared {
            Ok(None) => {
                self.sweeps.goes(&task.id);
                self.forget_worktree(task, recorded).await;
                None
            }
            Ok(Some(stays)) => Some(stays),
            Err(problem) => Some(Stays::other(problem)),
        }
    }
}
