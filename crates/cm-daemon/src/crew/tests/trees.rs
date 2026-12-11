//! What hand-ins, diffs and worktrees need of git, as the test says.

use std::sync::Mutex;

use futures::future::BoxFuture;

use super::play::Places;
use crate::crew::git::{
    Cleaned, Compare, Confirmed, Diffed, GoalGit, Ready, Removal, Stays, Still, TaskGit, Trees,
};

/// What it says, and what it was asked.
#[derive(Default)]
pub(in crate::crew) struct Script {
    /// What a task has to hand in; a commit of `d`s when unset.
    pub(in crate::crew) ready: Mutex<Option<Result<Ready, String>>>,
    /// Answers to `confirm`, the next one first; then merged and cleaned up.
    pub(in crate::crew) confirms: Mutex<Vec<Result<Confirmed, String>>>,
    /// Task and commit of every `confirm`.
    pub(in crate::crew) confirmed: Mutex<Vec<(String, String)>>,
    /// The repository and count of every `spares`.
    pub(in crate::crew) spares: Mutex<Vec<(String, u32)>>,
    /// What a fork is to start from; a commit of `e`s of a task with a branch when unset.
    pub(in crate::crew) work: Mutex<Option<Result<Option<String>, String>>>,
    /// The task of every `clear`.
    pub(in crate::crew) cleared: Mutex<Vec<String>>,
}

impl Trees for Places {
    fn ready(&self, _goal: GoalGit, _task: TaskGit) -> BoxFuture<'_, Result<Ready, String>> {
        let ready = self.trees.ready.lock().unwrap().clone();
        Box::pin(async {
            ready.unwrap_or_else(|| {
                Ok(Ready::Branch {
                    commit: "d".repeat(40),
                })
            })
        })
    }

    fn confirm(
        &self,
        _goal: GoalGit,
        task: TaskGit,
        commit: String,
    ) -> BoxFuture<'_, Result<Confirmed, String>> {
        self.trees
            .confirmed
            .lock()
            .unwrap()
            .push((task.id, commit.clone()));
        let next = {
            let mut confirms = self.trees.confirms.lock().unwrap();
            (!confirms.is_empty()).then(|| confirms.remove(0))
        };
        Box::pin(async {
            next.unwrap_or(Ok(Confirmed::Done {
                commit,
                cleaned: Cleaned::GONE,
            }))
        })
    }

    fn diff(
        &self,
        _goal: GoalGit,
        _task: TaskGit,
        _compare: Compare,
        _path: Option<String>,
    ) -> BoxFuture<'_, Result<Diffed, String>> {
        Box::pin(async { Ok(Diffed::default()) })
    }

    fn remove(
        &self,
        _goal: GoalGit,
        _removal: Removal,
        still: Still,
    ) -> BoxFuture<'_, Result<Cleaned, String>> {
        let is_still = still();
        Box::pin(async move {
            Ok(if is_still {
                Cleaned::GONE
            } else {
                Cleaned {
                    is_gone: false,
                    kept: Some("it is used again; it stays".into()),
                }
            })
        })
    }

    fn clear(
        &self,
        _goal: GoalGit,
        task: TaskGit,
        _is_merged: bool,
        still: Still,
    ) -> BoxFuture<'_, Result<Option<Stays>, String>> {
        self.trees.cleared.lock().unwrap().push(task.id);
        let is_still = still();
        Box::pin(async move {
            Ok((!is_still).then(|| Stays::because(cm_proto::CrewWorktreeStays::InUse)))
        })
    }

    fn forget_vanished(&self, _goal: GoalGit) -> BoxFuture<'_, Result<usize, String>> {
        Box::pin(async { Ok(0) })
    }

    fn spares(&self, goal: GoalGit, want: u32) -> BoxFuture<'_, Result<u32, String>> {
        let repository = goal.placed.repository.unwrap_or_default();
        self.trees.spares.lock().unwrap().push((repository, want));
        Box::pin(async move { Ok(want) })
    }

    fn exclude_reports(&self, _goal: GoalGit) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn work_to_fork(
        &self,
        _goal: GoalGit,
        task: TaskGit,
    ) -> BoxFuture<'_, Result<Option<String>, String>> {
        let said = self.trees.work.lock().unwrap().clone();
        let usual = task.from.or(task.branch.map(|_| "e".repeat(40)));
        Box::pin(async { said.unwrap_or(Ok(usual)) })
    }
}
