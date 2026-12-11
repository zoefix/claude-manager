//! A repository's local branches and the one its folder is on, read from git's own files on this
//! computer: no git runs and no account starts, so they are there at once for a goal to start
//! from (`docs/crew.md`〈git〉).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_proto::{CrewBranches, MAX_CREW_BRANCHES};

use super::{LinuxRepos, plain};
use crate::team::folders;
use crate::team::integration::commands::is_branch_name;

/// Most entries of `refs/heads` looked at.
const MAX_ENTRIES: usize = 20_000;
const MAX_DEPTH: usize = 16;
/// How long reading them may take.
const LIMIT: Duration = Duration::from_secs(10);

impl LinuxRepos {
    /// `Ok(None)` when git's files cannot be read that way; an error when `folder` is in no
    /// repository of the project.
    pub(super) async fn branches_of(
        &self,
        folder: String,
        folders: Vec<String>,
    ) -> Result<Option<CrewBranches>, String> {
        let shared = self
            .store
            .call(|store| store.list_folders())
            .await
            .map_err(|_| "Claude Manager could not read its shared folders".to_owned())?;
        let read = tokio::task::spawn_blocking(move || {
            let repository = folders::team_place(Path::new(&folder), &shared, &folders)?;
            Ok(on_disk(&repository))
        });
        match tokio::time::timeout(LIMIT, read).await {
            Ok(Ok(found)) => found,
            Ok(Err(_)) => Err("the folder's repository could not be looked at".into()),
            Err(_) => Ok(None),
        }
    }
}

/// `None` for files git keeps another way (reftable), or more than can be gone through.
/// Blocking.
pub(super) fn on_disk(repository: &Path) -> Option<CrewBranches> {
    let (own, common) = git_folders(repository)?;
    if common.join("reftable").exists() {
        return None;
    }
    let mut names = BTreeSet::new();
    let mut seen = 0;
    loose(
        &common.join("refs").join("heads"),
        "",
        0,
        &mut names,
        &mut seen,
    )?;
    packed(&common.join("packed-refs"), &mut names);
    let current = plain::read(&own.join("HEAD")).and_then(|head| {
        let head = String::from_utf8(head).ok()?;
        let name = head.trim().strip_prefix("ref: refs/heads/")?;
        is_branch_name(name).then(|| name.to_owned())
    });
    Some(CrewBranches {
        current,
        branches: names.into_iter().take(MAX_CREW_BRANCHES).collect(),
    })
}

/// The repository's own git folder, and the one its branches are in: another for a linked
/// worktree.
fn git_folders(repository: &Path) -> Option<(PathBuf, PathBuf)> {
    let dot = repository.join(".git");
    let about = std::fs::symlink_metadata(&dot).ok()?;
    let own = if about.is_dir() {
        dot
    } else {
        let link = String::from_utf8(plain::read(&dot)?).ok()?;
        repository.join(link.trim().strip_prefix("gitdir:")?.trim())
    };
    let common = match plain::read(&own.join("commondir")) {
        Some(common) => own.join(String::from_utf8(common).ok()?.trim()),
        None => own.clone(),
    };
    Some((own, common))
}

/// The branches of `folder` and below, a file each; `None` past the limits.
fn loose(
    folder: &Path,
    prefix: &str,
    depth: usize,
    names: &mut BTreeSet<String>,
    seen: &mut usize,
) -> Option<()> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Some(());
    };
    for entry in entries {
        let entry = entry.ok()?;
        *seen += 1;
        if *seen > MAX_ENTRIES {
            return None;
        }
        let Ok(part) = entry.file_name().into_string() else {
            continue;
        };
        let name = format!("{prefix}{part}");
        // Nothing is followed: a link is no branch of git's.
        let Ok(about) = std::fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if about.is_dir() {
            if depth >= MAX_DEPTH {
                return None;
            }
            loose(&entry.path(), &format!("{name}/"), depth + 1, names, seen)?;
        } else if about.is_file() && is_branch_name(&name) {
            names.insert(name);
        }
    }
    Some(())
}

/// The branches `packed-refs` names. Its local branches come near its start, which is all that
/// is read of a large one.
fn packed(file: &Path, names: &mut BTreeSet<String>) {
    let Some(bytes) = plain::read(file) else {
        return;
    };
    let is_whole = u64::try_from(bytes.len()).is_ok_and(|read| read < plain::MAX_READ);
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<&str> = text.lines().collect();
    if !is_whole {
        lines.pop();
    }
    for line in lines {
        let Some((_, reference)) = line.split_once(' ') else {
            continue;
        };
        if let Some(name) = reference.strip_prefix("refs/heads/")
            && is_branch_name(name)
        {
            names.insert(name.to_owned());
        }
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn names(found: &CrewBranches) -> Vec<&str> {
        found.branches.iter().map(String::as_str).collect()
    }

    #[test]
    fn loose_and_packed_branches_are_read_and_nothing_is_followed() {
        let dir = tempfile::tempdir().unwrap();
        let repository = dir.path().canonicalize().unwrap();
        let heads = repository.join(".git/refs/heads");
        std::fs::create_dir_all(heads.join("feature")).unwrap();
        std::fs::write(heads.join("main"), "0123\n").unwrap();
        std::fs::write(heads.join("feature/login"), "0123\n").unwrap();
        std::fs::write(heads.join("main.lock"), "0123\n").unwrap();
        std::os::unix::fs::symlink("/etc/hosts", heads.join("linked")).unwrap();
        std::fs::write(
            repository.join(".git/packed-refs"),
            "# pack-refs with: peeled fully-peeled sorted\n\
             0123 refs/heads/release\n\
             0123 refs/remotes/origin/main\n\
             0123 refs/tags/v1\n\
             ^4567\n",
        )
        .unwrap();
        std::fs::write(
            repository.join(".git/HEAD"),
            "ref: refs/heads/feature/login\n",
        )
        .unwrap();
        let found = on_disk(&repository).unwrap();
        assert_eq!(names(&found), ["feature/login", "main", "release"]);
        assert_eq!(found.current.as_deref(), Some("feature/login"));

        std::fs::write(repository.join(".git/HEAD"), "0123456789abcdef\n").unwrap();
        assert_eq!(on_disk(&repository).unwrap().current, None);
    }

    #[test]
    fn a_linked_worktree_reads_the_branches_of_its_repository() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let main = root.join("main/.git");
        std::fs::create_dir_all(main.join("refs/heads")).unwrap();
        std::fs::write(main.join("refs/heads/main"), "0123\n").unwrap();
        let admin = main.join("worktrees/other");
        std::fs::create_dir_all(&admin).unwrap();
        std::fs::write(admin.join("commondir"), "../..\n").unwrap();
        std::fs::write(admin.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        let other = root.join("other");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
        let found = on_disk(&other).unwrap();
        assert_eq!(names(&found), ["main"]);
        assert_eq!(found.current.as_deref(), Some("main"));
    }

    #[test]
    fn files_git_keeps_another_way_are_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let repository = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(repository.join(".git/reftable")).unwrap();
        assert_eq!(on_disk(&repository), None);
        assert_eq!(on_disk(&repository.join("nowhere")), None);
    }
}
