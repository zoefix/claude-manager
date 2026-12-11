//! What a fork of a task takes up: the original's committed work, which its branch starts with.

use std::time::Duration;

use cm_proto::CrewWorkspace;

use super::place::task_place;
use super::{GoalGit, LinuxRepos, Site, TaskGit, is_object_id};
use crate::crew::board::Task;

const LIMIT: Duration = Duration::from_secs(60);

/// What a fork's branch is still to be made at: until it is made, that is the fork's base. A
/// verifier's review starts the same way, at the author's latest commit.
pub(super) fn unmade_from(task: &Task) -> Option<String> {
    let is_started_elsewhere = task.forked_from.is_some() || task.review.is_some();
    let is_unmade = is_started_elsewhere && task.branch.is_none() && task.worktree.is_none();
    task.base.clone().filter(|_| is_unmade)
}

impl LinuxRepos {
    /// The tip of what the task committed, when the goal's branch lacks any of it. Of a fork
    /// that has no branch yet: what it is to start from itself.
    pub(super) async fn forked_work(
        &self,
        goal: GoalGit,
        task: TaskGit,
    ) -> Result<Option<String>, String> {
        let has_branch = task.workspace == CrewWorkspace::Own && task.branch.is_some();
        if !has_branch && task.from.is_none() {
            return Ok(None);
        }
        let site = self.site(&goal).await?;
        let repo = site.here();
        let tip = match &task.from {
            Some(commit) => Some(commit.clone()),
            None => {
                let (_, branch) = task_place(&site.repository, &task);
                repo.branch_commit(&branch).await?
            }
        };
        let head = match &goal.placed.branch {
            Some(branch) => repo.branch_commit(branch).await?,
            None => None,
        };
        match (tip, head) {
            (Some(tip), Some(head)) if repo.is_ancestor(&tip, &head).await? => Ok(None),
            (tip, _) => Ok(tip),
        }
    }

    /// Where the branch of a fork of `commit` starts, the goal's branch being at `head`, and the
    /// commit its changes are counted from.
    pub(super) async fn fork_point(
        &self,
        site: &Site<'_>,
        commit: &str,
        head: &str,
    ) -> Result<(String, String), String> {
        let repo = site.here();
        let found = match is_object_id(commit) {
            true => repo.commit_of(commit).await?,
            false => None,
        };
        let commit = found.ok_or("the work it was forked from is gone; fork the task again")?;
        if repo.is_ancestor(&commit, head).await? {
            return Ok((head.to_owned(), head.to_owned()));
        }
        let ran = repo
            .run(&site.repository, &["merge-base", head, &commit], LIMIT)
            .await?;
        let left = ran.stdout.trim();
        let base = if ran.code == Some(0) && is_object_id(left) {
            left.to_owned()
        } else {
            commit.clone()
        };
        Ok((commit, base))
    }
}
