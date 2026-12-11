//! A worktree whose folder was removed by hand: git still lists it, and neither makes another
//! there nor lets its branch be checked out elsewhere. Only that one entry is taken away, never
//! with `git worktree prune`: Linux does not see the person's own worktrees outside the shared
//! folders, and would drop them.

use std::path::Path;

use super::{LinuxRepos, Site, guest, plain};
use crate::team::git::{Listed, failed};
use crate::team::worktrees::WORKTREE_LIMIT;

impl LinuxRepos {
    /// What git has at `worktree`, with what an earlier clean-up set aside of it put back: cut
    /// short, it left nothing but `.git` there, which reads as everything deleted.
    pub(super) async fn listed(
        &self,
        site: &Site<'_>,
        worktree: &Path,
    ) -> Result<Option<Listed>, String> {
        guest(worktree)?;
        let git = site.git();
        plain::looking(worktree, |_| ()).await?;
        self.team
            .restore_worktree(&git, &site.repository, worktree)
            .await?;
        git.find_worktree(&site.repository, worktree).await
    }

    /// Has git forget `worktree`, whose folder is gone; refused when that could lose anything.
    /// The caller checked that the path is one Claude Manager makes.
    pub(super) async fn forget_gone(
        &self,
        site: &Site<'_>,
        worktree: &Path,
        listed: &Listed,
    ) -> Result<(), String> {
        let name = worktree
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if !is_gone(worktree).await {
            return Err(format!(
                "{name} is no worktree of git's any more (its .git is gone), yet the folder is there; move it away, then try again"
            ));
        }
        if listed.branch.is_none() {
            let head = listed.head.as_deref().unwrap_or_default();
            if !self.is_on_a_ref(site, head).await? {
                return Err(format!(
                    "the folder of worktree {name} is gone, and it was on no branch, at {at}: keep those commits first (git branch <name> {at}), then remove it (git worktree remove)",
                    at = crate::team::stream::clean(head, 64)
                ));
            }
        }
        let place = guest(worktree)?;
        let ran = site
            .git()
            .run_within(
                &site.repository,
                &["worktree", "remove", &place],
                WORKTREE_LIMIT,
            )
            .await?;
        if ran.code != Some(0) {
            // Forgotten meanwhile, as another clean-up may have.
            let git = site.git();
            if git
                .find_worktree(&site.repository, worktree)
                .await?
                .is_none()
            {
                return Ok(());
            }
            return Err(failed("git worktree remove", &ran));
        }
        tracing::info!("git forgot a worktree whose folder was removed by hand");
        Ok(())
    }

    /// Whether some branch, remote branch or tag has `commit`.
    pub(super) async fn is_on_a_ref(&self, site: &Site<'_>, commit: &str) -> Result<bool, String> {
        let is_id =
            matches!(commit.len(), 40 | 64) && commit.bytes().all(|byte| byte.is_ascii_hexdigit());
        if !is_id {
            return Ok(false);
        }
        let ran = site
            .here()
            .run(
                &site.repository,
                &[
                    "rev-list",
                    "--max-count=1",
                    commit,
                    "--not",
                    "--branches",
                    "--remotes",
                    "--tags",
                    "--",
                ],
                WORKTREE_LIMIT,
            )
            .await?;
        if ran.code != Some(0) {
            return Err(failed("git rev-list", &ran));
        }
        Ok(ran.stdout.trim().is_empty())
    }
}

/// Whether nothing is at `worktree`, and what it was in is a folder itself: a disk that is not
/// connected, or a link to one, is no removal.
pub(super) async fn is_gone(worktree: &Path) -> bool {
    let worktree = worktree.to_owned();
    tokio::task::spawn_blocking(move || {
        let about = |path: &Path| match std::fs::symlink_metadata(path) {
            Ok(about) => Some(about.is_dir()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => Some(false),
        };
        // `.claude/worktrees`, `.claude` or the repository itself.
        about(&worktree).is_none()
            && worktree.ancestors().skip(1).take(3).find_map(about) == Some(true)
    })
    .await
    .unwrap_or(false)
}
