//! Git's record of worktrees Claude Manager made whose folders are gone (2147D2GJ): git reads
//! every one each time it lists its worktrees, and checks none of their branches out elsewhere.
//! The background clean-up has git forget them one by one, never with `git worktree prune`,
//! which would forget the person's own worktrees Linux does not see too.

use std::path::PathBuf;

use super::gone::is_gone;
use super::spare::lock_name;
use super::{GoalGit, LinuxRepos, is_ours};

/// Forgotten in one repository at once.
const MAX_FORGOTTEN: usize = 50;

impl LinuxRepos {
    /// In the goal's repository, while an account of its project runs: how many git forgot.
    pub(super) async fn forget_vanished(&self, goal: GoalGit) -> Result<usize, String> {
        let site = self.site_up(&goal).await?;
        let git = site.git();
        let vanished: Vec<PathBuf> = git
            .worktree_paths(&site.repository)
            .await?
            .iter()
            .filter_map(|path| cm_instance::host_path(path))
            .filter(|path| is_ours(&site.repository, path))
            .collect();
        let mut forgotten = 0;
        for worktree in vanished {
            if forgotten >= MAX_FORGOTTEN {
                break;
            }
            if !is_gone(&worktree).await {
                continue;
            }
            // Nothing makes, moves or claims a worktree in the repository meanwhile.
            let lock = self.lock(&lock_name(&site.repository));
            let _spares_held = lock.lock().await;
            let _turn = self.turn(&site.repository).await;
            let Some(listed) = git.find_worktree(&site.repository, &worktree).await? else {
                continue;
            };
            if !listed.is_prunable || !is_gone(&worktree).await {
                continue;
            }
            match self.forget_gone(&site, &worktree, &listed).await {
                Ok(()) => forgotten += 1,
                Err(problem) => {
                    tracing::info!(%problem, "git keeps a worktree whose folder is gone");
                }
            }
        }
        Ok(forgotten)
    }
}
