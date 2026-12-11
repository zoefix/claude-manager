//! A verifier's worktree is put at the author's commit as each round starts: what it builds and
//! tests is what it is to give its verdict on (`review::verify`).

use super::place::task_place;
use super::{GoalGit, LinuxRepos, TaskGit, is_object_id};
use crate::team::git::failed;
use crate::team::worktrees::WORKTREE_LIMIT;

impl LinuxRepos {
    /// Nothing to do while its worktree is not made: it is made at the commit it is given.
    pub(super) async fn pin_to(
        &self,
        goal: GoalGit,
        task: TaskGit,
        commit: String,
    ) -> Result<(), String> {
        if !is_object_id(&commit) {
            return Err("that is no commit".into());
        }
        let site = self.site(&goal).await?;
        let (worktree, _) = task_place(&site.repository, &task);
        if !self.is_listed(&site, &worktree).await? {
            return Ok(());
        }
        let lock = self.lock(&task.id);
        let _held = lock.lock().await;
        let ran = site
            .repo(&worktree)
            .run(
                &worktree,
                &["reset", "--hard", "--quiet", &commit],
                WORKTREE_LIMIT,
            )
            .await?;
        if ran.code != Some(0) {
            return Err(failed("git reset", &ran));
        }
        Ok(())
    }
}
