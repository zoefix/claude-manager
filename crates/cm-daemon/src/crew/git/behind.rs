//! What the goal's branch changed that a task's branch has not taken in: from where they last
//! met to the goal's tip, which the task's `report` answer checks against its own changes.

use std::time::Duration;

use cm_proto::CrewWorkspace;

use super::place::task_place;
use super::{GoalGit, LinuxRepos, TaskGit};
use crate::team::git::{NO_HOOKS, Unran, failed, plain};

const LIMIT: Duration = Duration::from_secs(60);
/// Most bytes of the list read; a longer one is cut at its last whole name.
const MAX_LIST_BYTES: usize = 1024 * 1024;

impl LinuxRepos {
    pub(super) async fn behind_task(
        &self,
        goal: GoalGit,
        task: TaskGit,
    ) -> Result<Vec<String>, String> {
        let Some(goal_branch) = goal.placed.branch.clone() else {
            return Ok(Vec::new());
        };
        if task.workspace != CrewWorkspace::Own || task.branch.is_none() {
            return Ok(Vec::new());
        }
        let site = self.site_up(&goal).await?;
        let (worktree, branch) = task_place(&site.repository, &task);
        let head = if self.is_listed(&site, &worktree).await? {
            site.repo(&worktree).commit_of("HEAD").await?
        } else {
            site.here().branch_commit(&branch).await?
        };
        let Some(head) = head else {
            return Ok(Vec::new());
        };
        let range = format!("{head}...refs/heads/{goal_branch}");
        let args = [
            "-c",
            NO_HOOKS,
            "-c",
            "core.quotePath=false",
            "--no-optional-locks",
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--name-only",
            "-z",
            range.as_str(),
            "--",
        ];
        let ran = site
            .git()
            .run_capped(&site.repository, &args, plain(), LIMIT, MAX_LIST_BYTES)
            .await
            .map_err(Unran::into_text)?;
        if ran.code != Some(0) {
            return Err(failed("git diff", &ran));
        }
        let is_cut = ran.stdout.len() >= MAX_LIST_BYTES;
        let mut names: Vec<String> = ran
            .stdout
            .split('\0')
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect();
        if is_cut && !ran.stdout.ends_with('\0') {
            names.pop();
        }
        Ok(names)
    }
}
