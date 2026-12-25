//! Paths as the worktree follower reads them (`worktree/worktreeSession.ts`): this computer's
//! folders as Linux names them, and the managed worktrees under a repository's root.

use std::time::Duration;

use super::launch::is_worktree_name;

const MANAGED_FOLDER: &str = "/.claude/worktrees/";
/// How long a folder may take to say whether a worktree is still there.
const LOOK_WAIT: Duration = Duration::from_secs(2);

/// `isInWorktree`.
pub(super) fn is_in(path: &str, folder: &str) -> bool {
    let folder = folder.trim_end_matches('/');
    path == folder
        || path
            .strip_prefix(folder)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// `launchedWorktree`: `<root>/.claude/worktrees/<name>` of a root that holds the tab's folder,
/// the innermost one, with the launch's own name when it gave one.
pub(super) fn launched_worktree(
    cwd: &str,
    folder: &str,
    name: Option<&str>,
) -> Option<(String, String)> {
    let mut found = None;
    for (at, _) in cwd.match_indices(MANAGED_FOLDER).filter(|(at, _)| *at > 0) {
        let root = &cwd[..at];
        let below = cwd[at + MANAGED_FOLDER.len()..]
            .split('/')
            .next()
            .unwrap_or_default();
        let is_held = folder == root || folder.starts_with(&format!("{root}/"));
        let is_named = is_worktree_name(below) && name.is_none_or(|name| name == below);
        if is_held && is_named {
            found = Some((format!("{root}{MANAGED_FOLDER}{below}"), below.to_owned()));
        }
    }
    found
}

/// Whether a worktree is still at `path`, as Linux names it, and not just what a removal left of
/// its folder. Blocking.
pub(super) fn is_worktree(path: &str) -> bool {
    cm_model::host_path(path).is_some_and(|folder| folder.join(".git").symlink_metadata().is_ok())
}

/// The same, for certain: a folder that takes too long to answer says nothing.
pub(super) async fn is_surely_worktree(path: String) -> bool {
    let look = tokio::task::spawn_blocking(move || is_worktree(&path));
    matches!(tokio::time::timeout(LOOK_WAIT, look).await, Ok(Ok(true)))
}

/// `guestFolder`: a folder of this computer as Linux names it, the root of a drive too.
pub(crate) fn guest_folder(host_path: &str) -> Option<String> {
    if host_path.starts_with('/') {
        return Some(host_path.to_owned());
    }
    let rest = host_path.strip_prefix(r"\\?\").unwrap_or(host_path);
    let mut chars = rest.chars();
    let drive = chars.next().filter(char::is_ascii_alphabetic)?;
    let path = chars.as_str().strip_prefix(r":\")?;
    let root = format!("/mnt/cm-host/{}", drive.to_ascii_lowercase());
    if path.is_empty() {
        return Some(root);
    }
    let parts: Vec<&str> = path.split('\\').collect();
    let is_plain = parts.iter().all(|part| {
        !part.is_empty()
            && *part != "."
            && *part != ".."
            && !part.contains([':', '/'])
            && !part.chars().any(char::is_control)
    });
    is_plain.then(|| format!("{root}/{}", parts.join("/")))
}

/// `guestPath`: `target` as an absolute Linux path, `.` and `..` worked out against the
/// session's folder; none for the Linux user's home or a path that climbs past the root.
pub(super) fn guest_path(target: &str, cwd: &str) -> Option<String> {
    if target.starts_with('~') {
        return None;
    }
    let base = if target.starts_with('/') {
        String::new()
    } else {
        guest_folder(cwd)?
    };
    let mut parts: Vec<&str> = Vec::new();
    let joined = format!("{base}/{target}");
    for segment in joined.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            segment => parts.push(segment),
        }
    }
    Some(format!("/{}", parts.join("/")))
}
