//! Making a task's worktree and taking away one git did not finish, for `worktrees.rs`.

use std::path::Path;
use std::time::Duration;

use super::registered::{registered, registered_at};
use super::{Git, Unran, failed};

/// Git processes that create a new worktree's files at once (`checkout.workers`). Through the
/// shared folder each file takes a round trip to the Mac, so files made side by side finish
/// sooner: measured on a throwaway Linux (4 processors) with a 7,288-file repository, 3.7 s with
/// one, 2.3 s with 4, 1.7 s with 8, 1.6 s with 16. Eight leave room for a second worktree
/// made at once (`worktrees::MAX_MAKING`) within the 16 workers of the shared-folder device.
pub(crate) const CHECKOUT_WORKERS: u32 = 8;

/// No hook of the repository's runs (`post-checkout`).
pub(crate) const NO_HOOKS: &str = "core.hooksPath=/dev/null";

/// A worktree as `git worktree list --porcelain` lists it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Listed {
    pub(crate) branch: Option<String>,
    /// Why it is locked, when it is. Git locks a worktree while `worktree add` makes it
    /// (`initializing`); Claude Manager never locks a task's worktree itself.
    pub(crate) lock: Option<String>,
    /// Where its HEAD is: always known when it is on no branch, maybe not when it is on one.
    pub(crate) head: Option<String>,
    /// Git finds nothing there any more.
    pub(crate) is_prunable: bool,
}

/// What makes git say things as they are read back, whatever the Linux speaks: its reason for
/// the lock on a worktree it makes is one of them.
pub(crate) fn plain() -> Vec<(String, String)> {
    vec![("LC_ALL".to_owned(), "C".to_owned())]
}

impl Git<'_> {
    /// `git worktree add`, given at most `limit`: through a shared folder a large repository
    /// takes minutes.
    pub(crate) async fn add_worktree(
        &self,
        repository: &Path,
        branch: &str,
        worktree: &str,
        commit: &str,
        limit: Duration,
    ) -> Result<(), Unran> {
        let workers = format!("checkout.workers={CHECKOUT_WORKERS}");
        let argv = [
            "git", "-c", &workers, "-c", NO_HOOKS, "worktree", "add", "--quiet", "-b", branch,
            worktree, commit,
        ];
        let ran = self
            .exec_env_within(repository, &argv, plain(), limit)
            .await?;
        if ran.code == Some(0) {
            Ok(())
        } else {
            Err(Unran::Failed(failed("git worktree add", &ran)))
        }
    }

    /// Takes away what a `git worktree add` that was stopped part way left: the worktree,
    /// and its branch while it still points at `commit` (it holds no work then). What is
    /// already gone is fine; only taking too long is said. Never `git worktree prune`: Linux
    /// does not see the user's own worktrees outside the shared folders, and would drop them.
    pub(crate) async fn remove_unfinished(
        &self,
        repository: &Path,
        branch: &str,
        worktree: &str,
        commit: &str,
        limit: Duration,
    ) -> Result<(), String> {
        let argv = ["git", "worktree", "remove", "--force", "--force", worktree];
        if let Err(Unran::TooSlow(problem)) = self.exec_within(repository, &argv, limit).await {
            return Err(problem);
        }
        let head = format!("refs/heads/{branch}");
        let _ = self
            .run(repository, &["update-ref", "-d", &head, commit])
            .await;
        Ok(())
    }

    /// The worktree git has at `worktree` (on this computer), if it has one there: as git's
    /// files say, or as git lists it when they do not say for sure.
    pub(crate) async fn find_worktree(
        &self,
        repository: &Path,
        worktree: &Path,
    ) -> Result<Option<Listed>, String> {
        let (repo, tree) = (repository.to_owned(), worktree.to_owned());
        let read = tokio::task::spawn_blocking(move || registered_at(&repo, &tree)).await;
        if let Ok(Some(found)) = read {
            return Ok(found);
        }
        let place = cm_instance::guest_path(worktree)
            .ok_or_else(|| "the worktree's path cannot be reached from the sandbox".to_owned())?;
        let listing = self.worktree_listing(repository).await?;
        Ok(listed_at(&listing, &place))
    }

    /// Where the worktrees git has for `repository` besides its own are, as Linux sees them.
    pub(crate) async fn worktree_paths(&self, repository: &Path) -> Result<Vec<String>, String> {
        let repo = repository.to_owned();
        let read = tokio::task::spawn_blocking(move || registered(&repo)).await;
        if let Ok(Some(found)) = read {
            return Ok(found
                .into_iter()
                .map(|found| found.path.trim_end_matches('/').to_owned())
                .collect());
        }
        let own = cm_instance::guest_path(repository).unwrap_or_default();
        let listing = self.worktree_listing(repository).await?;
        Ok(listing
            .lines()
            .filter_map(|line| line.strip_prefix("worktree "))
            .map(|path| path.trim_end_matches('/'))
            .filter(|path| *path != own.trim_end_matches('/'))
            .map(str::to_owned)
            .collect())
    }

    /// Every worktree git has for `repository`, whole.
    pub(crate) async fn worktree_listing(&self, repository: &Path) -> Result<String, String> {
        let argv = ["git", "worktree", "list", "--porcelain"];
        let ran = self
            .exec_bounded(
                repository,
                &argv,
                Vec::new(),
                super::LIMIT,
                super::MAX_LISTING,
            )
            .await
            .map_err(Unran::into_text)?;
        if ran.code != Some(0) {
            return Err(failed("git worktree list", &ran));
        }
        if ran.stdout.len() >= super::MAX_LISTING {
            return Err("the repository has too many worktrees to list".into());
        }
        Ok(ran.stdout)
    }
}

/// In `git worktree list --porcelain`, the worktree at `worktree`.
pub(super) fn listed_at(listing: &str, worktree: &str) -> Option<Listed> {
    listing.split("\n\n").find_map(|block| {
        let mut lines = block.lines();
        let path = lines.next()?.strip_prefix("worktree ")?;
        if path.trim_end_matches('/') != worktree.trim_end_matches('/') {
            return None;
        }
        let mut listed = Listed {
            branch: None,
            lock: None,
            head: None,
            is_prunable: false,
        };
        for line in lines {
            if let Some(head) = line.strip_prefix("HEAD ") {
                listed.head = Some(head.to_owned());
            } else if line.starts_with("prunable") {
                listed.is_prunable = true;
            } else if let Some(branch) = line.strip_prefix("branch refs/heads/") {
                listed.branch = Some(branch.to_owned());
            } else if let Some(reason) = line.strip_prefix("locked") {
                listed.lock = Some(reason.trim().to_owned());
            }
        }
        Some(listed)
    })
}
