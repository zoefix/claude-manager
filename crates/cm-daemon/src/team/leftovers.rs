//! Files a clean-up set aside and did not finish with (`docs/delegation.md`〈建立與清理 worktree〉):
//! Linux stopped or Claude Manager quit between moving a worktree's files aside and removing
//! the worktree, or putting them back failed. Each such folder is named after its worktree
//! (`.cm-task-aside.<worktree>.<random>`). While git still lists that worktree, its files go
//! back before anything works there again (a run of its task, or the next clean-up in the
//! repository); once git no longer lists it, the folder is deleted. Claude Desktop's own
//! folders (`.cm-removing-*`) are never touched here, and its sweep does not know these.

use std::path::{Path, PathBuf};

use super::Team;
use super::git::{Git, NotBack};
use super::naming::WORKTREES;

pub(crate) const ASIDE_PREFIX: &str = ".cm-task-aside.";
/// What nothing needs any more, while it is deleted: never put back.
pub(crate) const GONE_PREFIX: &str = ".cm-task-gone.";
/// What could not go back: never deleted.
pub(crate) const KEPT_PREFIX: &str = ".cm-task-kept.";
/// Folders set aside looked at in one repository at once.
const MAX_ASIDES: usize = 64;

/// A folder beside a worktree that holds, or is to hold, its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Aside {
    /// On this computer.
    pub(crate) path: PathBuf,
    /// The worktree it belongs to, on this computer.
    pub(crate) worktree: PathBuf,
}

impl Aside {
    /// A new place for `worktree`'s files.
    pub(crate) fn new(worktree: &Path) -> Option<Self> {
        let name = worktree.file_name()?.to_str()?;
        Some(Self {
            path: worktree.with_file_name(format!("{ASIDE_PREFIX}{name}.{}", suffix())),
            worktree: worktree.to_owned(),
        })
    }

    /// The folder named `name` in `folder` (a repository's `.claude/worktrees`), if it is one.
    fn of(folder: &Path, name: &str) -> Option<Self> {
        let worktree = worktree_of(name)?;
        Some(Self {
            path: folder.join(name),
            worktree: folder.join(worktree),
        })
    }

    /// The file in it that says it is being deleted, as `git_aside::CLEAR_AWAY` makes it.
    fn mark(&self) -> Option<PathBuf> {
        let name = self.path.file_name()?.to_str()?;
        let (_, random) = name.rsplit_once('.')?;
        Some(self.path.join(format!("{GONE_PREFIX}{random}")))
    }

    /// The name it takes when not everything goes back.
    pub(crate) fn kept(&self) -> PathBuf {
        let name = self
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix(ASIDE_PREFIX))
            .unwrap_or_default();
        self.path.with_file_name(format!("{KEPT_PREFIX}{name}"))
    }
}

/// The worktree folder of a folder set aside: `cm-lucky-t7k2a` of
/// `.cm-task-aside.cm-lucky-t7k2a.0a1b2c3d4e5f`. Worktree names have no dots.
fn worktree_of(name: &str) -> Option<&str> {
    worktree_in(name, ASIDE_PREFIX)
}

fn worktree_in<'a>(name: &'a str, prefix: &str) -> Option<&'a str> {
    let (worktree, suffix) = name.strip_prefix(prefix)?.rsplit_once('.')?;
    let is_plain = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    };
    (worktree.starts_with("cm-") && is_plain(worktree) && is_plain(suffix)).then_some(worktree)
}

fn suffix() -> String {
    let mut bytes = [0_u8; 6];
    if getrandom::fill(&mut bytes).is_err() {
        let now = jiff::Timestamp::now().as_nanosecond().to_le_bytes();
        bytes.copy_from_slice(&now[..6]);
    }
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What a folder set aside holds, as this computer sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Holds {
    Nothing,
    Files,
    /// Marked as being deleted: never put back.
    Deleting,
}

/// The folders set aside in `repository`, read on this computer (no git runs here); only
/// `worktree`'s, when given.
async fn asides_in(repository: &Path, worktree: Option<&Path>) -> Vec<(Aside, Holds)> {
    let folder = repository.join(WORKTREES);
    let wanted = worktree.map(Path::to_owned);
    tokio::task::spawn_blocking(move || {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            return Vec::new();
        };
        entries
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .filter_map(|entry| Aside::of(&folder, entry.file_name().to_str()?))
            .filter(|aside| {
                wanted
                    .as_ref()
                    .is_none_or(|wanted| aside.worktree == *wanted)
            })
            .take(MAX_ASIDES)
            .map(|aside| {
                let holds = holds(&aside);
                (aside, holds)
            })
            .collect()
    })
    .await
    .unwrap_or_default()
}

/// Blocking.
fn holds(aside: &Aside) -> Holds {
    if aside
        .mark()
        .is_some_and(|mark| std::fs::symlink_metadata(mark).is_ok())
    {
        return Holds::Deleting;
    }
    // What cannot be read may hold anything.
    let is_empty = std::fs::read_dir(&aside.path).is_ok_and(|mut entries| entries.next().is_none());
    if is_empty {
        Holds::Nothing
    } else {
        Holds::Files
    }
}

/// Removes the folder at `path` (on this computer) if it is empty; whether it was. One that
/// cannot be removed yet (a program on Windows has it open) holds nothing all the same.
async fn remove_if_empty(path: &Path) -> bool {
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || {
        let is_folder = std::fs::symlink_metadata(&path).is_ok_and(|about| about.is_dir());
        let is_empty =
            is_folder && std::fs::read_dir(&path).is_ok_and(|mut entries| entries.next().is_none());
        if is_empty && let Err(error) = std::fs::remove_dir(&path) {
            tracing::info!(%error, "an emptied folder of a clean-up stays for now");
        }
        is_empty
    })
    .await
    .unwrap_or(false)
}

/// The folders in `repository`'s worktrees named `<prefix><worktree>.<random>`, of `worktree` when
/// given; an error when that cannot be read.
async fn named(
    repository: &Path,
    prefix: &'static str,
    worktree: Option<&Path>,
) -> std::io::Result<Vec<PathBuf>> {
    let folder = repository.join(WORKTREES);
    let wanted = worktree
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .map(str::to_owned);
    let read = tokio::task::spawn_blocking(move || {
        let entries = match std::fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut found = Vec::new();
        for entry in entries {
            let name = entry?.file_name();
            let of = name.to_str().and_then(|name| worktree_in(name, prefix));
            if of.is_some_and(|of| wanted.as_deref().is_none_or(|wanted| wanted == of)) {
                found.push(folder.join(name));
            }
        }
        Ok(found)
    });
    read.await.map_err(std::io::Error::other)?
}

fn guest(path: &Path) -> Option<String> {
    cm_instance::guest_path(path)
}

impl Team {
    /// What an earlier clean-up set aside of `worktree` is back in it, or why it is not.
    /// Nothing may read the worktree as its task's work before, and a worktree made again at
    /// its place is never given the files of the one before (GQQ0YZN0).
    pub(crate) async fn restore_worktree(
        &self,
        git: &Git<'_>,
        repository: &Path,
        worktree: &Path,
    ) -> Result<(), String> {
        let unread = |_| "the folder of its worktree could not be read on this computer".to_owned();
        let name = worktree.file_name().unwrap_or_default().to_string_lossy();
        let asides = named(repository, ASIDE_PREFIX, Some(worktree));
        if !asides.await.map_err(unread)?.is_empty() {
            let _turn = self.worktrees.cleanup(repository).await;
            self.recover_asides(git, repository, Some(worktree)).await?;
            let left = asides_in(repository, Some(worktree)).await;
            if let Some((aside, _)) = left.iter().find(|(_, holds)| *holds == Holds::Files) {
                return Err(
                    if git.find_worktree(repository, worktree).await?.is_some() {
                        format!(
                            "a clean-up of {name} was cut short, and its files could not be put back yet; try again in a moment"
                        )
                    } else {
                        format!(
                            "a clean-up of {name} was cut short, and what it set aside in {WORKTREES}/{} could not be deleted: delete that folder, then try again",
                            aside.path.file_name().unwrap_or_default().to_string_lossy()
                        )
                    },
                );
            }
        }
        let kept = named(repository, KEPT_PREFIX, Some(worktree));
        for kept in kept.await.map_err(unread)? {
            if !remove_if_empty(&kept).await {
                return Err(format!(
                    "a clean-up of {name} was cut short, and some of its files are in {WORKTREES}/{}: put them back and remove that folder, then try again",
                    kept.file_name().unwrap_or_default().to_string_lossy()
                ));
            }
        }
        Ok(())
    }

    /// With the repository's clean-up turn held: puts back the files of every folder set
    /// aside whose worktree git still lists (only `worktree`'s, when given), and deletes the
    /// folders whose worktree it no longer lists, those marked as being deleted, and empty ones.
    /// An error is git's, when it could not say which worktrees it has.
    pub(in crate::team) async fn recover_asides(
        &self,
        git: &Git<'_>,
        repository: &Path,
        worktree: Option<&Path>,
    ) -> Result<(), String> {
        if worktree.is_none() {
            // Deleting them was cut short.
            let gone = named(repository, GONE_PREFIX, None)
                .await
                .unwrap_or_default();
            for place in gone.iter().take(MAX_ASIDES).filter_map(|path| guest(path)) {
                git.clear_away(repository, &place).await;
            }
        }
        let mut listed = None;
        for (aside, holds) in asides_in(repository, worktree).await {
            let (Some(place), Some(home)) = (guest(&aside.path), guest(&aside.worktree)) else {
                continue;
            };
            match holds {
                Holds::Nothing => {
                    remove_if_empty(&aside.path).await;
                    continue;
                }
                // Its deleting is taken up again with the repository's other leftovers.
                Holds::Deleting => {
                    if worktree.is_none() {
                        git.clear_away(repository, &place).await;
                    }
                    continue;
                }
                Holds::Files => {}
            }
            let listed = match listed {
                Some(ref listed) => listed,
                None => listed.insert(git.worktree_paths(repository).await?),
            };
            if !listed.contains(&home) {
                tracing::info!("deleting files set aside for a worktree git no longer lists");
                git.clear_away(repository, &place).await;
                continue;
            }
            let kept = aside.kept();
            let Some(kept_place) = guest(&kept) else {
                continue;
            };
            match git.put_back(repository, &place, &home, &kept_place).await {
                Ok(()) => {
                    tracing::info!("files a clean-up set aside were put back in their worktree");
                }
                Err(NotBack::Kept) => {
                    tracing::warn!("files a clean-up set aside could not all be put back");
                }
                Err(NotBack::Unran(problem)) => {
                    tracing::warn!(%problem, "files set aside could not be put back yet");
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "leftovers_tests.rs"]
mod tests;
