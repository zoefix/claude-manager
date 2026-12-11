//! A mark of where a task's worktree stands: its commit, and the contents of what is not
//! committed in it. A different mark means a file changed or a commit was made (`notices`
//! counts turns that get nowhere by it). Only read where an account's Linux runs already;
//! nothing is written to the repository.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::time::Duration;

use super::place::task_place;
use super::{GoalGit, LinuxRepos, Site, TaskGit};
use crate::team::git::{NO_HOOKS, Unran, failed, plain};

const LIMIT: Duration = Duration::from_secs(60);
/// Most bytes of a list read; past it, the list as cut still marks it.
const MAX_LIST_BYTES: usize = 1024 * 1024;
/// Most changed files whose contents are read; past them, their names still mark it.
const MAX_HASHED: usize = 200;
/// Most bytes of their names on one command line.
const MAX_HASHED_BYTES: usize = 128 * 1024;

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
        let gone = names(&listed(&site, &worktree, &["ls-files", "-d", "-z"]).await?);
        let mut changed = names(
            &listed(
                &site,
                &worktree,
                &["ls-files", "-m", "-o", "--exclude-standard", "-z"],
            )
            .await?,
        );
        changed.retain(|name| !gone.contains(name));
        changed.sort();
        changed.dedup();
        let (hashed, named) = cut(&changed);
        let mut hasher = DefaultHasher::new();
        head.hash(&mut hasher);
        gone.hash(&mut hasher);
        named.hash(&mut hasher);
        if !hashed.is_empty() {
            let mut args = vec!["hash-object", "--"];
            args.extend(hashed.iter().map(String::as_str));
            // The contents themselves, so that an edit with the same counts changes the mark;
            // where they cannot be read (a submodule), their names alone.
            let objects = listed(&site, &worktree, &args).await.unwrap_or_default();
            hashed.hash(&mut hasher);
            objects.hash(&mut hasher);
        }
        Ok(Some(format!("{head}:{:016x}", hasher.finish())))
    }
}

/// The names a `-z` list holds.
fn names(list: &str) -> Vec<String> {
    list.split('\0')
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Those whose contents are read, and those only named.
fn cut(changed: &[String]) -> (&[String], &[String]) {
    let mut bytes = 0;
    let mut at = 0;
    for name in changed.iter().take(MAX_HASHED) {
        bytes += name.len() + 1;
        if bytes > MAX_HASHED_BYTES {
            break;
        }
        at += 1;
    }
    changed.split_at(at)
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
