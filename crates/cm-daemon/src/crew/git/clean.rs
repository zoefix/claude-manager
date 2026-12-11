//! Taking a task's worktree away, the quick way through a shared folder: its files set aside,
//! looked at once more, git's own record removed, the files deleted by a process of its own.
//! Whatever is not committed is committed first and its branch stays.

use std::path::Path;

use super::gone::is_gone;
use super::place::task_place;
use super::{
    Cleaned, GoalGit, Keeping, LinuxRepos, Site, TaskGit, guest, is_our_branch, is_ours, plain,
};
use crate::team::git::failed;
use crate::team::leftovers::Aside;
use crate::team::worktrees::WORKTREE_LIMIT;

// The app and the phones read these sentences (`mergeNotes.json`).
fn committed_on(branch: &str) -> String {
    format!("it had changes that were not committed: they are committed on {branch}, which stays")
}

pub(super) fn not_merged(branch: &str) -> String {
    format!("{branch} has commits that were not merged; it stays")
}

const LOCKED: &str = "its worktree is locked (git worktree lock); it stays";

impl LinuxRepos {
    pub(super) async fn clean_closed(
        &self,
        goal: GoalGit,
        task: TaskGit,
        keeping: Keeping,
    ) -> Result<Cleaned, String> {
        let site = self.site(&goal).await?;
        let lock = self.lock(&goal.id);
        let _held = lock.lock().await;
        self.clean_task(&site, &task, keeping, None).await
    }

    /// The caller holds the goal's lock. `merged_into`: the branch that has its work, checked
    /// again before its own branch goes.
    pub(super) async fn clean_task(
        &self,
        site: &Site<'_>,
        task: &TaskGit,
        keeping: Keeping,
        merged_into: Option<&str>,
    ) -> Result<Cleaned, String> {
        // Whoever places the task waits.
        let lock = self.lock(&task.id);
        let _held = lock.lock().await;
        self.clean_held(site, task, keeping, merged_into).await
    }

    /// Like [`Self::clean_task`]; the caller holds the task's lock too.
    pub(super) async fn clean_held(
        &self,
        site: &Site<'_>,
        task: &TaskGit,
        keeping: Keeping,
        merged_into: Option<&str>,
    ) -> Result<Cleaned, String> {
        let (worktree, branch) = task_place(&site.repository, task);
        let mut kept = None;
        match self.listed(site, &worktree).await? {
            Some(gone) if gone.is_prunable => self.forget_gone(site, &worktree, &gone).await?,
            Some(listed) if listed.lock.is_some() => {
                return Ok(Cleaned::kept(LOCKED.into()));
            }
            Some(_) => {
                let left = self
                    .commit_leftovers(site, &worktree, task, &branch)
                    .await?;
                let only_here = match left.shown() {
                    Some(shown) => Some(shown),
                    None => self.secrets_only_here(site, &worktree).await?,
                };
                if let Some(shown) = only_here {
                    return Ok(Cleaned::kept(shown));
                }
                if left.is_committed {
                    kept = Some(committed_on(&branch));
                }
                self.remove_worktree(site, &worktree).await?;
            }
            None if is_gone(&worktree).await => {}
            None => {
                return Ok(Cleaned::kept(
                    "its folder is there, but is no worktree of git's any more; it stays".into(),
                ));
            }
        }
        let kept = match kept {
            Some(kept) => Some(kept),
            None if keeping == Keeping::Branch || !is_our_branch(&branch) => None,
            None => self.drop_branch(site, &branch, merged_into).await,
        };
        Ok(Cleaned {
            is_gone: true,
            kept,
        })
    }

    /// Deletes the task's branch: why it stays, if it does.
    async fn drop_branch(
        &self,
        site: &Site<'_>,
        branch: &str,
        merged_into: Option<&str>,
    ) -> Option<String> {
        let dropped = self.try_drop_branch(site, branch, merged_into).await;
        dropped.unwrap_or_else(|problem| Some(format!("{branch} could not be removed: {problem}")))
    }

    async fn try_drop_branch(
        &self,
        site: &Site<'_>,
        branch: &str,
        merged_into: Option<&str>,
    ) -> Result<Option<String>, String> {
        let repo = site.here();
        let Some(tip) = repo.branch_commit(branch).await? else {
            return Ok(None);
        };
        if let Some(into) = merged_into {
            let head = repo.branch_commit(into).await?.unwrap_or_default();
            if head.is_empty() || !repo.is_ancestor(&tip, &head).await? {
                return Ok(Some(not_merged(branch)));
            }
        }
        let ran = repo
            .run(
                &site.repository,
                &["branch", "--delete", "--force", "--quiet", "--", branch],
                WORKTREE_LIMIT,
            )
            .await?;
        if ran.code == Some(0) {
            Ok(None)
        } else {
            Err(failed("git branch", &ran))
        }
    }

    /// Refuses while another worktree of git's, or a repository with work that is only there, is
    /// in `worktree`: what ignores them hides them from its status.
    async fn holds_no_others(&self, site: &Site<'_>, worktree: &Path) -> Result<(), String> {
        let git = site.git();
        let within = format!("{}/", guest(worktree)?);
        let others = git.worktree_paths(&site.repository).await?;
        let short = |path: &str| {
            let name = path.strip_prefix(&within).unwrap_or(path);
            crate::team::stream::clean(name, 200)
        };
        if let Some(other) = others.iter().find(|path| path.starts_with(&within)) {
            return Err(format!(
                "another worktree of git's is in its worktree ({}); it stays",
                short(other)
            ));
        }
        let found = plain::looking(worktree, plain::repositories).await?;
        let Some(found) = found else {
            return Err("its worktree has more files than can be looked through; it stays".into());
        };
        let found = found
            .iter()
            .map(|folder| guest(folder))
            .collect::<Result<Vec<String>, String>>()?;
        let only = git.only_in(&site.repository, &found).await?;
        if only.is_empty() {
            return Ok(());
        }
        let only: Vec<String> = only.iter().map(|folder| short(folder)).collect();
        Err(format!(
            "git repositories in its worktree may have work that is only there ({}); it stays",
            only.join(", ")
        ))
    }

    /// Removes a worktree whose work is committed; one that still holds some stays as it is.
    pub(super) async fn remove_worktree(
        &self,
        site: &Site<'_>,
        worktree: &Path,
    ) -> Result<(), String> {
        if !is_ours(&site.repository, worktree) {
            return Err("the worktree is not one Claude Manager made".into());
        }
        self.holds_no_others(site, worktree).await?;
        let place = guest(worktree)?;
        let git = site.git();
        let repository = site.repository.as_path();
        let _turn = self.team.worktrees().cleanup(repository).await;
        // An earlier clean-up stopped part way: its files go back first, or go.
        self.team.put_asides_back(&git, repository).await;
        let aside = Aside::new(worktree).ok_or("the worktree's path is not valid")?;
        let (aside_place, kept_place) = (guest(&aside.path)?, guest(&aside.kept())?);
        if git.has_submodules(repository, &place).await? {
            git.remove_whole(repository, &place, &aside_place, &guest(repository)?)
                .await?;
            git.clear_away(repository, &aside_place).await;
            return Ok(());
        }
        let is_aside = git.set_aside(repository, &place, &aside_place).await;
        if is_aside {
            let left = git.uncommitted_in(worktree, Some(&aside_place)).await;
            let still = git.left_in(repository, &place).await;
            let is_safe = left.as_ref().is_ok_and(|left| left.lines.is_empty())
                && still.as_ref().is_ok_and(Vec::is_empty);
            if !is_safe {
                let _ = git
                    .put_back(repository, &aside_place, &place, &kept_place)
                    .await;
                return Err("its worktree changed while it was being removed; it stays".into());
            }
        }
        let mut remove = vec!["worktree", "remove"];
        if is_aside {
            // Its files are gone to git once set aside; they were looked at.
            remove.push("--force");
        }
        remove.push(&place);
        let removed = git.run_within(repository, &remove, WORKTREE_LIMIT).await;
        let problem = match removed {
            Ok(ran) if ran.code == Some(0) => None,
            Ok(ran) => Some(failed("git worktree remove", &ran)),
            Err(problem) => Some(problem),
        };
        match problem {
            None => {
                if is_aside {
                    git.clear_away(repository, &aside_place).await;
                }
                Ok(())
            }
            Some(problem) => {
                if is_aside {
                    let _ = git
                        .put_back(repository, &aside_place, &place, &kept_place)
                        .await;
                }
                Err(problem)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn what_stays_of_a_branch_is_said_as_the_app_reads_it() {
        let notes = crate::crew::git::merge_notes();
        let branch = notes["committed"]["branch"].as_str().unwrap();
        assert_eq!(committed_on(branch), notes["committed"]["reason"]);
        assert_eq!(not_merged(branch), notes["unmerged"]["reason"]);
        assert_eq!(LOCKED, notes["locked"]);
    }
}
