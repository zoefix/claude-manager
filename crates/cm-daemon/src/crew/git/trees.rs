//! What hand-ins, the Changes view and the worktree list need of git, besides [`super::Repos`].

use std::path::PathBuf;

use cm_proto::{CrewDiffFile, CrewDiffHunk};
use futures::future::BoxFuture;

use super::{Cleaned, GoalGit, LinuxRepos, Stays, Still, TaskGit};

/// What a task has to hand in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::crew) enum Ready {
    /// It has no branch of its own, or nothing that the goal or the work branch lacks.
    Nothing,
    /// The tip of its branch, with everything committed.
    Branch { commit: String },
}

/// Whether what the project's queue merged is here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::crew) enum Confirmed {
    /// The work branch does not have the commit.
    NotThere { into: String },
    /// The goal's branch cannot take the work branch; nothing changed.
    Conflict { into: String, files: Vec<String> },
    /// The goal's branch has it, and the task's worktree was cleaned up unless it is kept.
    Done { commit: String, cleaned: Cleaned },
}

/// Which changes of a task to compare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::crew) enum Compare {
    /// What it has now, committed or not.
    Open,
    /// What was handed in, up to `head`.
    Upto { head: String },
    /// What its merge commit brought in.
    Merge { commit: String },
    /// Its branch, once it is closed.
    Branch,
}

/// A task's changes, as `crew.taskDiff` answers them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::crew) struct Diffed {
    pub(in crate::crew) files: Vec<CrewDiffFile>,
    /// The asked file, when it is one of the changed ones.
    pub(in crate::crew) path: Option<String>,
    pub(in crate::crew) hunks: Vec<CrewDiffHunk>,
    pub(in crate::crew) is_binary: bool,
    pub(in crate::crew) is_cut: bool,
    pub(in crate::crew) base: Option<String>,
    /// None: the files of the worktree.
    pub(in crate::crew) head: Option<String>,
}

/// A worktree the person removes from the list.
#[derive(Debug, Clone)]
pub(in crate::crew) enum Removal {
    /// A task's, at `path`: leftovers are committed to its branch first. `is_merged`: the branch
    /// goes too, when the goal's branch has all of it.
    Task {
        task: TaskGit,
        path: PathBuf,
        is_merged: bool,
    },
    /// An archived goal's: refused while it holds anything that is not committed.
    Goal,
    /// A spare, or one nothing knows: refused while it holds anything that is not committed.
    Other { path: PathBuf },
}

pub(in crate::crew) trait Trees: Send + Sync {
    /// Commits what the task left uncommitted: what its branch has to hand in.
    fn ready(&self, goal: GoalGit, task: TaskGit) -> BoxFuture<'_, Result<Ready, String>>;
    /// Once the work branch has `commit`: brings it into the goal's branch, then cleans the
    /// task's worktree up unless the project keeps merged ones.
    fn confirm(
        &self,
        goal: GoalGit,
        task: TaskGit,
        commit: String,
    ) -> BoxFuture<'_, Result<Confirmed, String>>;
    fn diff(
        &self,
        goal: GoalGit,
        task: TaskGit,
        compare: Compare,
        path: Option<String>,
    ) -> BoxFuture<'_, Result<Diffed, String>>;
    /// Removes a worktree the person picked, unless `still` no longer holds once nothing can
    /// begin to use it.
    fn remove(
        &self,
        goal: GoalGit,
        removal: Removal,
        still: Still,
    ) -> BoxFuture<'_, Result<Cleaned, String>>;
    /// Removes a closed task's worktree as `crew.clearClosedWorktrees` does, unless `still` no
    /// longer holds once nothing can begin to use it: `None` once it is gone, or why it stays.
    fn clear(
        &self,
        goal: GoalGit,
        task: TaskGit,
        is_merged: bool,
        still: Still,
    ) -> BoxFuture<'_, Result<Option<Stays>, String>>;
    /// Has git forget the worktrees of Claude Manager's in the goal's repository whose folders
    /// are gone, while an account of the project runs: how many.
    fn forget_vanished(&self, goal: GoalGit) -> BoxFuture<'_, Result<usize, String>>;
    /// Keeps `want` spare worktrees in the goal's repository, making one at most per call: how
    /// many are there then.
    fn spares(&self, goal: GoalGit, want: u32) -> BoxFuture<'_, Result<u32, String>>;
    /// Keeps the crew's report files out of git's sight.
    fn exclude_reports(&self, goal: GoalGit) -> BoxFuture<'_, Result<(), String>>;
    /// What a fork of the task is to start from: the tip of what it committed, when the goal's
    /// branch lacks any of it.
    fn work_to_fork(
        &self,
        goal: GoalGit,
        task: TaskGit,
    ) -> BoxFuture<'_, Result<Option<String>, String>>;
}

impl Trees for LinuxRepos {
    fn ready(&self, goal: GoalGit, task: TaskGit) -> BoxFuture<'_, Result<Ready, String>> {
        Box::pin(self.ready_task(goal, task))
    }

    fn confirm(
        &self,
        goal: GoalGit,
        task: TaskGit,
        commit: String,
    ) -> BoxFuture<'_, Result<Confirmed, String>> {
        Box::pin(self.confirm_merged(goal, task, commit))
    }

    fn diff(
        &self,
        goal: GoalGit,
        task: TaskGit,
        compare: Compare,
        path: Option<String>,
    ) -> BoxFuture<'_, Result<Diffed, String>> {
        Box::pin(self.diff_task(goal, task, compare, path))
    }

    fn remove(
        &self,
        goal: GoalGit,
        removal: Removal,
        still: Still,
    ) -> BoxFuture<'_, Result<Cleaned, String>> {
        Box::pin(self.remove_listed(goal, removal, still))
    }

    fn clear(
        &self,
        goal: GoalGit,
        task: TaskGit,
        is_merged: bool,
        still: Still,
    ) -> BoxFuture<'_, Result<Option<Stays>, String>> {
        Box::pin(self.clear_closed(goal, task, is_merged, still))
    }

    fn forget_vanished(&self, goal: GoalGit) -> BoxFuture<'_, Result<usize, String>> {
        Box::pin(self.forget_vanished(goal))
    }

    fn spares(&self, goal: GoalGit, want: u32) -> BoxFuture<'_, Result<u32, String>> {
        Box::pin(self.keep_spares(goal, want))
    }

    fn exclude_reports(&self, goal: GoalGit) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(self.exclude_report_files(goal))
    }

    fn work_to_fork(
        &self,
        goal: GoalGit,
        task: TaskGit,
    ) -> BoxFuture<'_, Result<Option<String>, String>> {
        Box::pin(self.forked_work(goal, task))
    }
}
