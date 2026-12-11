//! A goal's branch and worktree, and its tasks', made when they are not there.

use std::path::{Path, PathBuf};

use cm_proto::CrewWorkspace;

use super::head::Head;
use super::{
    GoalGit, GoalPlaced, LinuxRepos, Placed, Site, TaskGit, guest, is_our_branch, is_ours,
    worktree_path,
};
use crate::team::git::{CHECKOUT_WORKERS, Listed, NO_HOOKS, Unran, failed, plain};
use crate::team::naming;
use crate::team::worktrees::{Turn, WORKTREE_LIMIT};

/// Git's own reason for the lock on a worktree it is making.
const MAKING: &str = "initializing";

impl LinuxRepos {
    pub(super) async fn place_task(&self, goal: GoalGit, task: TaskGit) -> Result<Placed, String> {
        let site = self.site(&goal).await?;
        let lock = self.lock(&goal.id);
        let held = lock.lock().await;
        let placed = self.goal_branch(&site, &goal).await?;
        let goal_worktree = self.goal_worktree(&site, &goal.id, &placed).await?;
        let is_first =
            task.workspace == CrewWorkspace::Own && task.from.is_none() && task.branch.is_none();
        if is_first && !goal.is_worktree_used {
            self.catch_up(&site, &goal, &placed, &goal_worktree).await;
        }
        drop(held);
        let placed = GoalPlaced {
            worktree: Some(goal_worktree.display().to_string()),
            ..placed
        };
        if task.workspace == CrewWorkspace::Goal {
            return Ok(Placed {
                goal: placed,
                repository: site.repository.clone(),
                worktree: goal_worktree,
                branch: None,
                base: None,
            });
        }
        // A clean-up in the background is over first, and looks no more.
        let lock = self.lock(&task.id);
        let _task_held = lock.lock().await;
        let (worktree, branch) = task_place(&site.repository, &task);
        let head = site
            .here()
            .branch_commit(placed.branch.as_deref().unwrap_or_default())
            .await?
            .ok_or("the goal's branch is gone")?;
        // A fork's branch starts with the original's work.
        let (start, base) = match &task.from {
            Some(commit) => self.fork_point(&site, commit, &head).await?,
            None => (head.clone(), head),
        };
        // Its first start takes a spare worktree, when there is one.
        let is_claimed =
            task.worktree.is_none() && self.claim_spare(&site, &worktree, &branch, &start).await;
        let is_new = self
            .worktree(&site, &worktree, &branch, Some(&start))
            .await?
            || is_claimed;
        let base = match task.base {
            Some(kept) if !is_new => kept,
            _ => base,
        };
        Ok(Placed {
            goal: placed,
            repository: site.repository.clone(),
            worktree,
            branch: Some(branch),
            base: Some(base),
        })
    }

    /// Brings the work branch's new commits into the goal's before a task first starts from it.
    /// A conflict or a failure stops no task: it starts from the goal's branch as it is.
    async fn catch_up(
        &self,
        site: &Site<'_>,
        goal: &GoalGit,
        placed: &GoalPlaced,
        worktree: &Path,
    ) {
        match self.sync(site, placed, worktree).await {
            Ok(files) if files.is_empty() => {}
            Ok(_) => tracing::info!(
                goal = goal.id,
                "the work branch conflicts with the goal's; a task starts from the goal's"
            ),
            Err(_) => tracing::warn!(
                goal = goal.id,
                "could not bring the work branch into the goal's before a task"
            ),
        }
    }

    /// The goal's branch, made the first time from the branch chosen for it, else from what its
    /// folder is on.
    pub(super) async fn goal_branch(
        &self,
        site: &Site<'_>,
        goal: &GoalGit,
    ) -> Result<GoalPlaced, String> {
        let repo = site.here();
        let name = format!("cm/goal/{}", goal.id);
        let existing = repo.branch_commit(&name).await?;
        if existing.is_some() && goal.placed.branch.is_some() {
            return Ok(GoalPlaced {
                repository: Some(site.repository.display().to_string()),
                ..goal.placed.clone()
            });
        }
        site.git().exclude_worktrees(&site.repository).await?;
        let work_branch = repo.current_branch().await?;
        // A work branch without a goal branch is one chosen before its first task.
        let chosen = goal
            .placed
            .work_branch
            .as_deref()
            .filter(|_| goal.placed.branch.is_none());
        let base = match (existing, chosen) {
            (Some(commit), _) => commit,
            (None, Some(chosen)) => {
                let commit = repo.branch_commit(chosen).await?.ok_or_else(|| {
                    format!(
                        "the goal starts from {chosen}, which is no branch of the repository any more; choose another where it starts"
                    )
                })?;
                repo.create_branch(&name, &commit).await?;
                commit
            }
            (None, None) => {
                let commit = repo.commit_of("HEAD").await?.ok_or(
                    "the repository has no commit yet; commit something in the folder first",
                )?;
                repo.create_branch(&name, &commit).await?;
                commit
            }
        };
        tracing::info!(goal = goal.id, "made a goal's branch");
        Ok(GoalPlaced {
            repository: Some(site.repository.display().to_string()),
            branch: Some(name),
            base: goal.placed.base.clone().or(Some(base)),
            work_branch: goal.placed.work_branch.clone().or(work_branch),
            worktree: goal.placed.worktree.clone(),
        })
    }

    /// The goal's worktree, on its branch.
    pub(super) async fn goal_worktree(
        &self,
        site: &Site<'_>,
        goal: &str,
        placed: &GoalPlaced,
    ) -> Result<PathBuf, String> {
        let worktree = worktree_path(&site.repository, &format!("cm-goal-{goal}"));
        let branch = placed.branch.as_deref().ok_or("the goal has no branch")?;
        self.worktree(site, &worktree, branch, None).await?;
        Ok(worktree)
    }

    /// Makes sure `worktree` is there on `branch`, which is made at `from` when it does not
    /// exist; whether the branch is new.
    async fn worktree(
        &self,
        site: &Site<'_>,
        worktree: &Path,
        branch: &str,
        from: Option<&str>,
    ) -> Result<bool, String> {
        let place = guest(worktree)?;
        let git = site.git();
        let mut listed = self.listed(site, worktree).await?;
        if let Some(gone) = listed.take_if(|listed| listed.is_prunable) {
            self.forget_gone(site, worktree, &gone).await?;
        }
        match listed {
            Some(Listed {
                lock: None,
                branch: Some(found),
                ..
            }) if found == branch => return Ok(false),
            Some(Listed { lock: None, .. }) => {
                self.back_on(site, worktree, branch, from.is_none()).await?;
                return Ok(false);
            }
            // Git locks a worktree while it makes it: one that was never finished.
            Some(Listed {
                lock: Some(reason), ..
            }) if reason == MAKING => {
                self.holds_nothing(site, worktree, branch).await?;
                let zero = "0".repeat(40);
                git.remove_unfinished(&site.repository, branch, &place, &zero, WORKTREE_LIMIT)
                    .await?;
            }
            Some(Listed { lock: Some(_), .. }) => {
                return Err(
                    "its worktree is locked (git worktree lock); unlock it, then try again".into(),
                );
            }
            None => {}
        }
        let _turn = self.turn(&site.repository).await;
        let exists = site.here().branch_commit(branch).await?.is_some();
        let added = if exists {
            let workers = format!("checkout.workers={CHECKOUT_WORKERS}");
            let argv = [
                "-c", &workers, "-c", NO_HOOKS, "worktree", "add", "--quiet", &place, branch,
            ];
            match git
                .run_with(&site.repository, &argv, plain(), WORKTREE_LIMIT)
                .await
            {
                Ok(ran) if ran.code == Some(0) => Ok(()),
                Ok(ran) => Err(Unran::Failed(failed("git worktree add", &ran))),
                Err(problem) => Err(problem),
            }
        } else {
            let from = from.ok_or("the branch is gone")?;
            git.add_worktree(&site.repository, branch, &place, from, WORKTREE_LIMIT)
                .await
        };
        match added {
            Ok(()) => {}
            Err(Unran::TooSlow(problem)) => {
                let commit = from.unwrap_or_default();
                git.remove_unfinished(&site.repository, branch, &place, commit, WORKTREE_LIMIT)
                    .await?;
                return Err(problem);
            }
            Err(Unran::Failed(problem)) => return Err(problem),
        }
        // Git on this computer reads the worktree too; a link it cannot follow only matters
        // there.
        let repository = guest(&site.repository)?;
        if git
            .relink_worktree(&site.repository, &place, &repository)
            .await
            .is_err()
        {
            tracing::warn!("could not make a worktree's git link relative");
        }
        Ok(!exists)
    }

    /// Puts a worktree that is elsewhere back on its branch, when no commit is lost by it.
    /// Otherwise a member goes on there with what it was doing, and the goal's own says why it
    /// cannot be used.
    async fn back_on(
        &self,
        site: &Site<'_>,
        worktree: &Path,
        branch: &str,
        is_goals: bool,
    ) -> Result<(), String> {
        let head = self.head(site, worktree, branch).await?;
        if self.may_switch(site, &head, branch).await? {
            let ran = site
                .here()
                .run(
                    worktree,
                    &["checkout", "--quiet", branch, "--"],
                    WORKTREE_LIMIT,
                )
                .await?;
            return if ran.code == Some(0) {
                Ok(())
            } else {
                Err(failed("git checkout", &ran))
            };
        }
        match head.refused(branch) {
            Some(_) if is_goals => Err(format!(
                "the goal's worktree {} is not on {branch} with everything committed; a task with workspace goal can put it right",
                worktree.file_name().unwrap_or_default().to_string_lossy()
            )),
            _ => Ok(()),
        }
    }

    /// Refuses when a worktree git did not finish making holds anything all the same.
    async fn holds_nothing(
        &self,
        site: &Site<'_>,
        worktree: &Path,
        branch: &str,
    ) -> Result<(), String> {
        let head = self.head(site, worktree, branch).await;
        let is_own = match &head {
            Ok(Head::Own) => true,
            Ok(head) => self.may_switch(site, head, branch).await?,
            Err(_) => false,
        };
        // Files it has not made yet are missing; anything else was put there.
        let status = site
            .git()
            .run(worktree, &["--no-optional-locks", "status", "--porcelain"])
            .await?;
        let is_empty = status.code == Some(0)
            && status
                .stdout
                .lines()
                .filter(|line| !line.trim().is_empty())
                .all(|line| line.starts_with(" D") || line.starts_with("D "));
        if is_own && is_empty {
            Ok(())
        } else {
            Err("its worktree was never finished, yet holds changes; move them away and remove it (git worktree remove), then try again".into())
        }
    }

    /// The turn to make a worktree: one at a time in a repository.
    pub(super) async fn turn(&self, repository: &Path) -> Turn {
        let mut waiting = match self.team.worktrees().try_turn(repository) {
            Ok(turn) => return turn,
            Err(waiting) => waiting,
        };
        loop {
            if let Some(turn) = waiting.next().await {
                return turn;
            }
        }
    }
}

/// The task's worktree and branch: those it has, else `cm/<member>-<task>`.
pub(super) fn task_place(repository: &Path, task: &TaskGit) -> (PathBuf, String) {
    let slug = naming::slug(&task.member, "task");
    let name = format!("{slug}-{}", task.id);
    let worktree = task
        .worktree
        .as_deref()
        .map(PathBuf::from)
        .filter(|worktree| is_ours(repository, worktree) && !worktree.ends_with("cm-goal"))
        .filter(|_| task.workspace == CrewWorkspace::Own)
        .unwrap_or_else(|| worktree_path(repository, &format!("cm-{name}")));
    let branch = task
        .branch
        .clone()
        .filter(|branch| is_our_branch(branch))
        .unwrap_or_else(|| format!("cm/{name}"));
    (worktree, branch)
}
