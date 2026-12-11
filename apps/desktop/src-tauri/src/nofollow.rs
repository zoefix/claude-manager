//! Opening a file the person dropped or pasted without going through a link: an account's
//! Linux can put one in a shared folder that points anywhere on this computer.

use std::fs::File;
use std::path::Path;
#[cfg(target_os = "macos")]
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OpenError {
    /// A link is somewhere along the path.
    Link,
    Other,
}

/// Opens to read, unless a link is anywhere along the path, macOS's own `/tmp`, `/var` and
/// `/etc` aside: the kernel checks as it opens, so none can be swapped in after a look. Nor
/// does it wait for a writer, should the path name a FIFO. Only the opening is hurried: reading
/// then waits as usual, as for a file iCloud has to fetch first.
#[cfg(target_os = "macos")]
pub(crate) fn open(path: &Path) -> Result<File, OpenError> {
    use std::os::unix::fs::OpenOptionsExt;

    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NONBLOCK | nix::libc::O_NOFOLLOW_ANY)
        .open(past_system_links(path))
        .map_err(|error| match error.raw_os_error() {
            Some(nix::libc::ELOOP) => OpenError::Link,
            _ => OpenError::Other,
        })?;
    nix::fcntl::fcntl(
        &file,
        nix::fcntl::FcntlArg::F_SETFL(nix::fcntl::OFlag::empty()),
    )
    .map_err(|_| OpenError::Other)?;
    Ok(file)
}

/// `path` past the links macOS itself starts some paths with, as a drop from a temporary
/// folder does.
#[cfg(target_os = "macos")]
fn past_system_links(path: &Path) -> PathBuf {
    for name in ["tmp", "var", "etc"] {
        if let Ok(rest) = path.strip_prefix(Path::new("/").join(name)) {
            return Path::new("/private").join(name).join(rest);
        }
    }
    path.to_owned()
}

/// Elsewhere the links are looked for first: one swapped in right after would slip by.
#[cfg(not(target_os = "macos"))]
pub(crate) fn open(path: &Path) -> Result<File, OpenError> {
    if goes_through_a_link(path) {
        return Err(OpenError::Link);
    }
    File::open(path).map_err(|_| OpenError::Other)
}

#[cfg(any(not(target_os = "macos"), test))]
fn goes_through_a_link(path: &Path) -> bool {
    path.ancestors()
        .any(|step| std::fs::symlink_metadata(step).is_ok_and(|found| found.is_symlink()))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn refuses_a_link_anywhere_along_the_path() {
        use std::os::unix::fs::symlink;

        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        std::fs::create_dir(root.join("keys")).unwrap();
        std::fs::write(root.join("keys/id_ed25519"), b"secret").unwrap();
        std::fs::create_dir(root.join("share")).unwrap();
        symlink(root.join("keys/id_ed25519"), root.join("share/build.log")).unwrap();
        symlink("../keys/id_ed25519", root.join("share/notes.md")).unwrap();
        symlink(root.join("keys"), root.join("share/logs")).unwrap();
        let real = root.canonicalize().unwrap();

        for name in ["share/build.log", "share/notes.md", "share/logs/id_ed25519"] {
            let refused = open(&root.join(name)).unwrap_err();
            assert_eq!(refused, OpenError::Link, "{name}");
            // What other systems look for before they open.
            assert!(goes_through_a_link(&real.join(name)), "{name}");
        }
        assert!(open(&root.join("keys/id_ed25519")).is_ok());
        assert!(!goes_through_a_link(&real.join("keys/id_ed25519")));
        assert_eq!(open(&root.join("gone")).unwrap_err(), OpenError::Other);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn follows_only_the_links_macos_itself_has() {
        for (given, opened) in [
            ("/tmp/a.txt", "/private/tmp/a.txt"),
            ("/var/folders/x/shot.png", "/private/var/folders/x/shot.png"),
            ("/etc/hosts", "/private/etc/hosts"),
            ("/Users/a/var/notes.txt", "/Users/a/var/notes.txt"),
            ("/variable/notes.txt", "/variable/notes.txt"),
        ] {
            assert_eq!(past_system_links(Path::new(given)), Path::new(opened));
        }
        let folder = tempfile::tempdir_in("/tmp").unwrap();
        let shot = folder.path().join("shot.png");
        std::fs::write(&shot, b"pixels").unwrap();
        assert!(shot.starts_with("/tmp"));
        assert!(open(&shot).is_ok());
    }
}
