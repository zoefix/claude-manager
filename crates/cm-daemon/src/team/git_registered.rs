//! Which worktrees git has registered in a repository, read on this computer from git's own files
//! (`.git/worktrees/<id>/{gitdir,HEAD,locked}`) the way `git worktree list` reads them. Through a
//! shared folder git reads every worktree's files to list them, a round trip each: a repository
//! with hundreds of them ran out of the files Linux may open at once (2147D2GJ), and a merge
//! listed them all four or five times (JAG18CWA). Nothing here runs git, follows a link or reads
//! more than a few KiB of a file; what the files do not say for sure is left to git in Linux.

use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

use super::Listed;
use crate::team::integration::commands::is_branch_name;

/// Folders of git's looked through; a repository with more is left to git.
const MAX_ENTRIES: usize = 4000;
/// As much of one of git's files as is read: a path, a ref or a reason.
const MAX_READ: u64 = 4096;
const MAX_NAME_BYTES: usize = 255;

/// A worktree git has registered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Registered {
    /// Where it is, as git in Linux wrote it.
    pub(crate) path: String,
    /// Its folder of git's, `.git/worktrees/<id>`, on this computer.
    admin: PathBuf,
}

/// One of git's files.
enum Content {
    Missing,
    Text(String),
    /// A link, a folder, too long, or not to be read.
    Unsure,
}

/// Every worktree git has registered in `repository` (on this computer) besides the repository's
/// own; `None` when git's files do not say for sure. Blocking.
pub(crate) fn registered(repository: &Path) -> Option<Vec<Registered>> {
    let Some(admins) = admin_folder(repository)? else {
        return Some(Vec::new());
    };
    let mut found = Vec::new();
    for (count, entry) in std::fs::read_dir(&admins).ok()?.enumerate() {
        if count >= MAX_ENTRIES {
            return None;
        }
        let entry = entry.ok()?;
        let kind = entry.file_type().ok()?;
        // Git would follow it.
        if kind.is_symlink() {
            return None;
        }
        // Git lists nothing for it: there is no `gitdir` in a file.
        if !kind.is_dir() {
            continue;
        }
        let admin = admins.join(entry.file_name());
        if let Some(path) = path_of(&admin)? {
            found.push(Registered { path, admin });
        }
    }
    Some(found)
}

/// What git lists of the worktree at `worktree` (on this computer): `Some(None)` when it has none
/// there; `None` when its files do not say for sure. Blocking.
pub(crate) fn registered_at(repository: &Path, worktree: &Path) -> Option<Option<Listed>> {
    let place = cm_instance::guest_path(worktree)?;
    let place = place.trim_end_matches('/');
    // The repository's own worktree is not among them.
    if cm_instance::guest_path(repository)?.trim_end_matches('/') == place {
        return None;
    }
    let is_there = |found: &Registered| found.path.trim_end_matches('/') == place;
    // Its `.git` names its folder of git's: three files read instead of all of them.
    if let Some(found) = named_by_link(repository, worktree).filter(is_there) {
        return listed_of(&found, worktree).map(Some);
    }
    let all = registered(repository)?;
    let mut there = all.iter().filter(|found| is_there(found));
    match (there.next(), there.next()) {
        (None, _) => Some(None),
        (Some(found), None) => listed_of(found, worktree).map(Some),
        // Which of them git takes is git's to say.
        (Some(_), Some(_)) => None,
    }
}

/// What `git worktree list --porcelain` says of `found`, whose folder is `worktree` on this
/// computer; `None` when git's files do not say for sure. Its commit only when it is on no
/// branch. Blocking.
fn listed_of(found: &Registered, worktree: &Path) -> Option<Listed> {
    let lock = match read(&found.admin.join("locked")) {
        Content::Missing => None,
        Content::Text(reason) => Some(reason.trim_matches(is_space).to_owned()),
        Content::Unsure => return None,
    };
    let Content::Text(head) = read(&found.admin.join("HEAD")) else {
        return None;
    };
    let head = head.trim_matches(is_space);
    let (branch, head) = match head.strip_prefix("ref:") {
        Some(target) => {
            let branch = target
                .trim_start_matches(is_space)
                .strip_prefix("refs/heads/")?;
            (
                Some(is_branch_name(branch).then(|| branch.to_owned())?),
                None,
            )
        }
        None => (None, Some(is_commit(head).then(|| head.to_owned())?)),
    };
    // As git has it: gone once its `.git` is, unless it is locked.
    let is_prunable = match std::fs::symlink_metadata(worktree.join(".git")) {
        Ok(_) => false,
        Err(error) if error.kind() == ErrorKind::NotFound => lock.is_none(),
        Err(_) => return None,
    };
    Some(Listed {
        branch,
        lock,
        head,
        is_prunable,
    })
}

fn is_commit(head: &str) -> bool {
    matches!(head.len(), 40 | 64)
        && head
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// `.git/worktrees` of `repository`: `Some(None)` when there is none.
fn admin_folder(repository: &Path) -> Option<Option<PathBuf>> {
    let git = repository.join(".git");
    // A `.git` file: the repository's git folder is elsewhere.
    if !std::fs::symlink_metadata(&git).ok()?.is_dir() {
        return None;
    }
    let admins = git.join("worktrees");
    match std::fs::symlink_metadata(&admins) {
        Ok(about) if about.is_dir() => Some(Some(admins)),
        Ok(_) => None,
        Err(error) if error.kind() == ErrorKind::NotFound => Some(None),
        Err(_) => None,
    }
}

/// Where the worktree of git's folder `admin` is, as git reads its `gitdir`: `Some(None)` when
/// git lists none there.
fn path_of(admin: &Path) -> Option<Option<String>> {
    let text = match read(&admin.join("gitdir")) {
        Content::Missing => return Some(None),
        Content::Text(text) if text.is_empty() => return Some(None),
        Content::Text(text) => text,
        Content::Unsure => return None,
    };
    let path = text.trim_end_matches(is_space).strip_suffix("/.git")?;
    // A relative one is read by each version of git its own way. A Windows path (as Git for
    // Windows writes it) is no path in Linux, and none of the worktrees Linux makes.
    (path.starts_with('/') || is_windows_path(path)).then(|| Some(path.to_owned()))
}

fn is_windows_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'/' | b'\\')
}

/// The folder of git's that the `.git` file of `worktree` names, with where it says that
/// worktree is.
fn named_by_link(repository: &Path, worktree: &Path) -> Option<Registered> {
    let Content::Text(link) = read(&worktree.join(".git")) else {
        return None;
    };
    let link = link.strip_prefix("gitdir:")?.trim_matches(is_space);
    // Only its name counts: where it points is the member's to write.
    let name = link.rsplit(['/', '\\']).next()?;
    if matches!(name, "" | "." | "..") || name.len() > MAX_NAME_BYTES {
        return None;
    }
    let admin = admin_folder(repository)??.join(name);
    if !std::fs::symlink_metadata(&admin).ok()?.is_dir() {
        return None;
    }
    let path = path_of(&admin)??;
    Some(Registered { path, admin })
}

/// As git trims: ASCII white space.
fn is_space(character: char) -> bool {
    matches!(character, ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c')
}

/// The start of a file that is a file itself, not followed if it is a link.
fn read(path: &Path) -> Content {
    let file = match cm_platform::open_without_links(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Content::Missing,
        Err(_) => return Content::Unsure,
    };
    let mut bytes = Vec::new();
    if file.take(MAX_READ + 1).read_to_end(&mut bytes).is_err()
        || u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_READ
    {
        return Content::Unsure;
    }
    String::from_utf8(bytes).map_or(Content::Unsure, Content::Text)
}

#[cfg(test)]
#[cfg(unix)]
#[path = "git_registered_tests.rs"]
mod tests;
