//! Clearing the worktrees of a project's closed tasks at the person's word
//! (`crew.clearClosedWorktrees`, 2147D2GJ): what the background clean-up does, all at once and
//! stricter. Changes that are not committed, commits the goal's branch lacks, a HEAD elsewhere
//! and every doubt of the background clean-up keep a worktree and say why; nothing is committed
//! for a member here.

use std::path::PathBuf;

use cm_proto::CrewWorktreeStays;

use super::clean::not_merged;
use super::head::Head;
use super::place::task_place;
use super::sweep::is_named_after;
use super::{Cleaned, GoalGit, Keeping, LinuxRepos, Site, Still, TaskGit, is_ours};

/// Why a closed task's worktree stays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::crew) struct Stays {
    pub(in crate::crew) why: CrewWorktreeStays,
    /// What git or Claude Manager said of it.
    pub(in crate::crew) detail: Option<String>,
}

impl Stays {
    pub(in crate::crew) fn because(why: CrewWorktreeStays) -> Self {
        Self { why, detail: None }
    }

    pub(in crate::crew) fn other(detail: String) -> Self {
        Self {
            why: CrewWorktreeStays::Other,
            detail: Some(detail),
        }
    }
}

impl LinuxRepos {
    /// `None` once it is gone.
    pub(super) async fn clear_closed(
        &self,
        goal: GoalGit,
        task: TaskGit,
        is_merged: bool,
        still: Still,
    ) -> Result<Option<Stays>, String> {
        let site = self.site(&goal).await?;
        let recorded = task.worktree.as_deref().map(PathBuf::from);
        let is_the_tasks = recorded
            .as_deref()
            .is_some_and(|path| is_ours(&site.repository, path) && is_named_after(path, &task.id));
        if !is_the_tasks {
            return Ok(Some(Stays::other(
                "its folder is not where this goal's are; it stays".into(),
            )));
        }
        let lock = self.lock(&goal.id);
        let _goal_held = lock.lock().await;
        let lock = self.lock(&task.id);
        let _task_held = lock.lock().await;
        if !still() {
            return Ok(Some(Stays::because(CrewWorktreeStays::InUse)));
        }
        if let Some(stays) = self.doubt(&site, &goal, &task).await? {
            return Ok(Some(stays));
        }
        let into = goal.placed.branch.as_deref().filter(|_| is_merged);
        let keeping = match into {
            Some(_) => Keeping::Nothing,
            None => Keeping::Branch,
        };
        Ok(match self.clean_held(&site, &task, keeping, into).await? {
            Cleaned { is_gone: true, .. } => None,
            Cleaned { kept, .. } => {
                Some(Stays::other(kept.unwrap_or_else(|| "it stays".to_owned())))
            }
        })
    }

    /// What keeps a worktree that is there, beyond what the background clean-up looks at. What
    /// git does not list, lists as gone or as locked, is left to that.
    async fn doubt(
        &self,
        site: &Site<'_>,
        goal: &GoalGit,
        task: &TaskGit,
    ) -> Result<Option<Stays>, String> {
        let (worktree, branch) = task_place(&site.repository, task);
        match self.listed(site, &worktree).await? {
            Some(listed) if !listed.is_prunable && listed.lock.is_none() => {}
            _ => return Ok(None),
        }
        if !site.git().uncommitted(&worktree).await?.lines.is_empty() {
            return Ok(Some(Stays::because(CrewWorktreeStays::Uncommitted)));
        }
        match self.head(site, &worktree, &branch).await? {
            Head::Own => {}
            Head::Busy(what) => {
                return Ok(Some(Stays::other(format!(
                    "its worktree is in the middle of {what}; it stays"
                ))));
            }
            Head::Elsewhere { .. } => {
                return Ok(Some(Stays::other(format!(
                    "its worktree is not on its own branch {branch}; it stays"
                ))));
            }
        }
        let repo = site.here();
        let Some(tip) = repo.branch_commit(&branch).await? else {
            return Ok(None);
        };
        let head = match goal.placed.branch.as_deref() {
            Some(into) => repo.branch_commit(into).await?,
            None => None,
        };
        let is_merged = match head {
            Some(head) => repo.is_ancestor(&tip, &head).await?,
            None => false,
        };
        Ok((!is_merged).then(|| Stays {
            why: CrewWorktreeStays::Unmerged,
            detail: Some(not_merged(&branch)),
        }))
    }
}
