//! A mark of where a task's worktree stands: its commit and what is not committed in it. A
//! different mark means a file changed or a commit was made (`notices` counts turns that get
//! nowhere by it). Only read where an account's Linux runs already.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::time::Duration;

use super::place::task_place;
use super::{GoalGit, LinuxRepos, Site, TaskGit};
use crate::team::git::{NO_HOOKS, Unran, failed, plain};

const LIMIT: Duration = Duration::from_secs(60);
/// Most bytes of a list read; past it, the list as cut still marks it.
const MAX_LIST_BYTES: usize = 1024 * 1024;

impl LinuxRepos {
    pub(super) async fn mark_of(
        &self,
        goal: GoalGit,
        task: TaskGit,
    ) -> Result<Option<String>, String> {
        let site = self.site_up(&goal).await?;
        let (worktree, _) = task_place(&site.repository, &task);
        if !self.is_listed(&site, &worktree).await? {
            return Ok(None);
        }
        let Some(head) = site.repo(&worktree).commit_of("HEAD").await? else {
            return Ok(None);
        };
        let changed = listed(
            &site,
            &worktree,
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--numstat",
                "-z",
                "HEAD",
                "--",
            ],
        )
        .await?;
        let new = listed(
            &site,
            &worktree,
            &["ls-files", "--others", "--exclude-standard", "-z"],
        )
        .await?;
        let mut hasher = DefaultHasher::new();
        changed.hash(&mut hasher);
        new.hash(&mut hasher);
        Ok(Some(format!("{head}:{:016x}", hasher.finish())))
    }
}

/// What a read-only git command lists in `cwd`.
async fn listed(site: &Site<'_>, cwd: &Path, command: &[&str]) -> Result<String, String> {
    let args: Vec<&str> = ["-c", NO_HOOKS, "--no-optional-locks"]
        .into_iter()
        .chain(command.iter().copied())
        .collect();
    let ran = site
        .git()
        .run_capped(cwd, &args, plain(), LIMIT, MAX_LIST_BYTES)
        .await
        .map_err(Unran::into_text)?;
    if ran.code != Some(0) {
        return Err(failed("git", &ran));
    }
    Ok(ran.stdout)
}
