//! A watched file stays inside the goal's folders: no `..`, and no link that leads out of them,
//! also when one is put there while it is read. Accounts cannot see this computer beyond what
//! is shared with them, and a watch must not tell them of it.

use std::fs::File;
use std::path::{Component, Path, PathBuf};

use cm_proto::ApiError;

use crate::crew::directory::validate::invalid;

/// What is at a watched path now.
pub(in crate::crew) enum Looked {
    /// Not there (yet).
    Missing,
    NotAFile,
    /// It leads out of the folders.
    Outside,
    File(File),
}

/// `text` as a path of this computer: under `base` when relative, without `..`.
pub(in crate::crew) fn absolute(text: &str, base: &Path) -> Result<PathBuf, ApiError> {
    let path = on_this_computer(text);
    let joined = if path.is_absolute() {
        path
    } else {
        base.join(path)
    };
    if joined
        .components()
        .any(|component| component == Component::ParentDir)
    {
        return Err(invalid("path", "path", "the path may not have .. in it"));
    }
    Ok(joined
        .components()
        .filter(|component| *component != Component::CurDir)
        .collect())
}

/// Accounts name this computer's folders as their Linux sees them.
fn on_this_computer(text: &str) -> PathBuf {
    #[cfg(windows)]
    if let Some(path) = cm_model::windows_host_path(text) {
        return PathBuf::from(path);
    }
    PathBuf::from(text)
}

/// Whether `path`, there or not yet, lies in one of `roots` with its links followed.
pub(in crate::crew) fn is_inside(path: &Path, roots: &[PathBuf]) -> bool {
    real(path).is_some_and(|found| standing(roots).any(|root| found.starts_with(root)))
}

/// The roots that are still themselves. An account can put a link where a folder below a shared
/// one was, and it would lead anywhere on this computer.
fn standing(roots: &[PathBuf]) -> impl Iterator<Item = PathBuf> + '_ {
    let plain = cm_platform::without_verbatim_prefix;
    roots.iter().filter_map(move |root| {
        let found = root.canonicalize().ok()?;
        (plain(&found) == plain(root)).then_some(found)
    })
}

/// `path` with the links of what exists of it followed. `None` for a link that leads nowhere
/// now: taking it would tell whether what it names exists.
pub(in crate::crew) fn real(path: &Path) -> Option<PathBuf> {
    let mut existing = path;
    let mut rest = Vec::new();
    loop {
        if let Ok(found) = existing.canonicalize() {
            return Some(rest.iter().rev().fold(found, |path, name| path.join(name)));
        }
        if existing.symlink_metadata().is_ok_and(|at| at.is_symlink()) {
            return None;
        }
        rest.push(existing.file_name()?);
        existing = existing.parent()?;
    }
}

/// The regular file at `path` as it is now, opened without ever leaving `roots`.
pub(in crate::crew) fn look(path: &Path, roots: &[PathBuf]) -> Looked {
    // Also for what is not there: a link that leads out looks the same with and without it.
    let Some(found) = real(path) else {
        return Looked::Outside;
    };
    for root in standing(roots) {
        if let Ok(rest) = found.strip_prefix(&root) {
            return open_beneath(&root, rest);
        }
    }
    Looked::Outside
}

/// Not even a folder above the root may have become a link when it is opened.
#[cfg(target_os = "macos")]
const NO_LINKS: i32 = libc::O_NOFOLLOW_ANY;
#[cfg(all(unix, not(target_os = "macos")))]
const NO_LINKS: i32 = libc::O_NOFOLLOW;

/// Opens `root/rest` one name at a time, following no link.
#[cfg(unix)]
fn open_beneath(root: &Path, rest: &Path) -> Looked {
    use std::os::unix::fs::OpenOptionsExt;

    use nix::errno::Errno;
    use nix::fcntl::{OFlag, openat};
    use nix::sys::stat::Mode;

    let opened = File::options()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | NO_LINKS | libc::O_CLOEXEC)
        .open(root);
    let Ok(mut at) = opened else {
        return Looked::Missing;
    };
    let mut names = rest.components().peekable();
    while let Some(component) = names.next() {
        let Component::Normal(name) = component else {
            return Looked::Outside;
        };
        let kind = if names.peek().is_some() {
            OFlag::O_DIRECTORY
        } else {
            // Never waits on a pipe.
            OFlag::O_NONBLOCK
        };
        let flags = OFlag::O_RDONLY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC | kind;
        at = match openat(&at, name, flags, Mode::empty()) {
            Ok(opened) => File::from(opened),
            // A link put there since the path was resolved.
            Err(Errno::ELOOP) => return Looked::Outside,
            Err(_) => return Looked::Missing,
        };
    }
    match at.metadata() {
        Ok(metadata) if metadata.is_file() => Looked::File(at),
        Ok(_) => Looked::NotAFile,
        Err(_) => Looked::Missing,
    }
}

#[cfg(not(unix))]
fn open_beneath(root: &Path, rest: &Path) -> Looked {
    match cm_platform::open_without_links(&root.join(rest)) {
        Ok(file) => Looked::File(file),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Looked::Missing,
        Err(_) => Looked::NotAFile,
    }
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::fs;
    use std::os::unix::fs::symlink;

    use super::*;

    fn seen(path: &Path, roots: &[PathBuf]) -> (bool, &'static str) {
        let looked = match look(path, roots) {
            Looked::Missing => "missing",
            Looked::NotAFile => "not a file",
            Looked::Outside => "outside",
            Looked::File(_) => "file",
        };
        (is_inside(path, roots), looked)
    }

    #[test]
    fn a_folder_that_a_link_replaced_shows_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let (above, away) = (base.join("shared/project"), base.join("away"));
        let root = above.join("tree");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(away.join("tree")).unwrap();
        fs::write(away.join("secret"), "").unwrap();
        fs::write(away.join("tree/secret"), "").unwrap();
        let roots = vec![root.clone()];
        let secret = root.join("secret");
        assert_eq!(seen(&secret, &roots), (true, "missing"));

        // The folder itself.
        fs::remove_dir(&root).unwrap();
        symlink(&away, &root).unwrap();
        assert_eq!(seen(&secret, &roots), (false, "outside"));

        // A folder above it.
        fs::remove_file(&root).unwrap();
        fs::remove_dir(&above).unwrap();
        symlink(&away, &above).unwrap();
        assert_eq!(seen(&secret, &roots), (false, "outside"));
    }

    #[test]
    fn a_link_that_leads_out_tells_nothing_of_what_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let (root, away) = (base.join("root"), base.join("away"));
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&away).unwrap();
        fs::write(away.join("there"), "").unwrap();
        symlink(away.join("there"), root.join("a")).unwrap();
        symlink(away.join("not-there"), root.join("b")).unwrap();
        let roots = vec![root.clone()];
        for name in ["a", "b", "a/x", "b/x"] {
            assert_eq!(seen(&root.join(name), &roots), (false, "outside"), "{name}");
        }
        assert_eq!(seen(&root.join("new/file"), &roots), (true, "missing"));
        fs::write(root.join("file"), "").unwrap();
        assert_eq!(seen(&root.join("file"), &roots), (true, "file"));
    }
}
