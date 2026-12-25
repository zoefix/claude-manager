//! Whether a shared folder is still the one chosen.
//!
//! The daemon checks too; this is the last check before a folder reaches the helper,
//! so it is deliberately strict. A project's path is never re-resolved here: it must
//! be exactly the canonical path the daemon gave, and still the same folder. A folder
//! swapped for a symbolic link (or another folder) under that name is refused.
//! What touches the disk blocks; `folder_checks` runs it once at a time per folder.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

#[cfg(target_os = "macos")]
use nix::fcntl::{FcntlArg, fcntl};
use nix::fcntl::{OFlag, open};
use nix::sys::stat::Mode;

use crate::folder_rules::FolderRules;
use crate::spec::FolderIdentity;

#[derive(Debug, thiserror::Error)]
pub enum Rejection {
    #[error("the path is not valid UTF-8")]
    NotUtf8,
    #[error("the path contains control characters")]
    ControlCharacter,
    #[error("the path is not absolute")]
    Relative,
    #[error("the folder cannot be opened")]
    Unavailable(#[source] io::Error),
    #[error("the folder has no place in Linux")]
    NoLinuxPath,
    #[error("this is one of Claude Manager's own folders, which Linux must never see")]
    Protected,
    /// Only for a running Linux: the folder inside was not known when it started.
    #[error("Claude Manager's own folder inside it can be hidden only once Linux restarts")]
    NeedsRestart,
    #[error("inside Linux the folder would cover Linux's own {0}")]
    CoversLinux(String),
    #[error("the folder is no longer at this exact path (moved, renamed or replaced by a link)")]
    Changed,
    #[error("another folder now has this path")]
    Replaced,
    #[error("the folder did not respond in time")]
    Unresponsive,
    #[error("the folder overlaps {}, which is also shared", .0.display())]
    Overlaps(PathBuf),
}

/// Whether the folder at `path` may be shared at all. A forbidden one is refused by its path
/// alone, without touching the disk.
pub(crate) fn check_allowed(path: &Path, rules: &FolderRules) -> Result<(), Rejection> {
    check_text(path)?;
    if !path.is_absolute() {
        return Err(Rejection::Relative);
    }
    rules.check(path)
}

/// Blocks. Which folder is at exactly this path.
pub(crate) fn find(path: &Path) -> Result<FolderIdentity, Rejection> {
    let folder = open_dir(path)?;
    // The kernel's path for what was opened differs if any component is now a link.
    if kernel_path(&folder)? != *path {
        return Err(Rejection::Changed);
    }
    FolderIdentity::of_file(&folder).map_err(Rejection::Unavailable)
}

/// Blocks. Resolves symlinks and letter case. `realpath` and `F_GETPATH` on the
/// opened folder must agree, which also proves it is a directory. Only for
/// folders the daemon names (conversations); projects use [`find`].
pub(crate) fn canonical_dir(path: &Path) -> Result<PathBuf, Rejection> {
    let resolved = std::fs::canonicalize(path).map_err(Rejection::Unavailable)?;
    check_text(&resolved)?;
    let folder = open_dir(&resolved)?;
    if kernel_path(&folder)? != resolved {
        return Err(Rejection::Changed);
    }
    Ok(resolved)
}

fn open_dir(path: &Path) -> Result<File, Rejection> {
    let descriptor = open(
        path,
        OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_CLOEXEC,
        Mode::empty(),
    )
    .map_err(|errno| Rejection::Unavailable(errno.into()))?;
    Ok(File::from(descriptor))
}

#[cfg(target_os = "macos")]
fn kernel_path(folder: &File) -> Result<PathBuf, Rejection> {
    let mut actual = PathBuf::new();
    fcntl(folder, FcntlArg::F_GETPATH(&mut actual))
        .map_err(|errno| Rejection::Unavailable(errno.into()))?;
    Ok(actual)
}

#[cfg(target_os = "linux")]
fn kernel_path(folder: &File) -> Result<PathBuf, Rejection> {
    let descriptor = std::os::fd::AsRawFd::as_raw_fd(folder);
    std::fs::read_link(format!("/proc/self/fd/{descriptor}")).map_err(Rejection::Unavailable)
}

fn check_text(path: &Path) -> Result<(), Rejection> {
    let text = path.to_str().ok_or(Rejection::NotUtf8)?;
    // Mount tables and shell scripts cannot carry these safely.
    if text.chars().any(char::is_control) {
        return Err(Rejection::ControlCharacter);
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::spec::Project;

    /// The parts of a project's check, in the order `folder_checks` runs them.
    fn verify_project(project: &Project, rules: &FolderRules) -> Result<PathBuf, Rejection> {
        check_allowed(&project.path, rules)?;
        crate::folder_checks::compare(project, &find(&project.path)?)
    }

    /// A scratch folder in the workspace's build directory.
    pub(crate) fn scratch_dir(prefix: &str) -> (tempfile::TempDir, PathBuf) {
        let parent = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/unit-tmp");
        std::fs::create_dir_all(&parent).unwrap();
        let directory = tempfile::Builder::new()
            .prefix(prefix)
            .tempdir_in(parent)
            .unwrap();
        let root = std::fs::canonicalize(directory.path()).unwrap();
        (directory, root)
    }

    struct Scratch {
        _directory: tempfile::TempDir,
        root: PathBuf,
        rules: FolderRules,
    }

    fn scratch() -> Scratch {
        let (directory, root) = scratch_dir("project-path-");
        Scratch {
            _directory: directory,
            rules: FolderRules::default(),
            root,
        }
    }

    fn project(path: &Path) -> Project {
        Project {
            path: path.to_owned(),
            read_only: false,
            identity: FolderIdentity::of(path).unwrap(),
        }
    }

    #[test]
    fn accepts_the_folder_the_daemon_resolved() {
        let scratch = scratch();
        let folder = scratch.root.join("Mixed Case 專案");
        std::fs::create_dir(&folder).unwrap();
        let project = project(&folder);
        assert_eq!(verify_project(&project, &scratch.rules).unwrap(), folder);
    }

    #[test]
    fn refuses_a_folder_swapped_for_a_link() {
        let scratch = scratch();
        let folder = scratch.root.join("app");
        let elsewhere = scratch.root.join("elsewhere");
        std::fs::create_dir(&folder).unwrap();
        std::fs::create_dir(&elsewhere).unwrap();
        let project = project(&folder);
        std::fs::remove_dir(&folder).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &folder).unwrap();
        assert!(matches!(
            verify_project(&project, &scratch.rules),
            Err(Rejection::Changed)
        ));
        // A link higher up the path is caught the same way.
        let nested = scratch.root.join("real/inner");
        std::fs::create_dir_all(&nested).unwrap();
        let through_link = scratch.root.join("linked");
        std::os::unix::fs::symlink(scratch.root.join("real"), &through_link).unwrap();
        let mut linked = project.clone();
        linked.path = through_link.join("inner");
        linked.identity = FolderIdentity::of(&nested).unwrap();
        assert!(matches!(
            verify_project(&linked, &scratch.rules),
            Err(Rejection::Changed)
        ));
    }

    #[test]
    fn refuses_another_folder_under_the_same_name() {
        let scratch = scratch();
        let folder = scratch.root.join("app");
        std::fs::create_dir(&folder).unwrap();
        let project = project(&folder);
        std::fs::rename(&folder, scratch.root.join("app-old")).unwrap();
        std::fs::create_dir(&folder).unwrap();
        assert!(matches!(
            verify_project(&project, &scratch.rules),
            Err(Rejection::Replaced)
        ));
    }

    #[test]
    fn refuses_paths_that_are_not_exactly_canonical() {
        let scratch = scratch();
        let folder = scratch.root.join("App");
        std::fs::create_dir(&folder).unwrap();
        let mut project = project(&folder);
        // Linux tells the two apart, so there it is no folder at all.
        if cfg!(not(target_os = "linux")) {
            project.path = scratch.root.join("app");
            assert!(matches!(
                verify_project(&project, &scratch.rules),
                Err(Rejection::Changed)
            ));
        }
        project.path = scratch.root.join("x/../App");
        assert!(verify_project(&project, &scratch.rules).is_err());
    }

    #[test]
    fn rejects_unsafe_text_before_touching_the_disk() {
        let scratch = scratch();
        let mut project = Project {
            path: PathBuf::from("/Users/me/a\nb"),
            read_only: false,
            identity: FolderIdentity {
                file_id: 1,
                birth_ns: 0,
            },
        };
        assert!(matches!(
            verify_project(&project, &scratch.rules),
            Err(Rejection::ControlCharacter)
        ));
        project.path = PathBuf::from("relative/dir");
        assert!(matches!(
            verify_project(&project, &scratch.rules),
            Err(Rejection::Relative)
        ));
    }

    #[test]
    fn canonicalizes_daemon_folders() {
        let directory = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(directory.path()).unwrap();
        let real = root.join("Mixed Case 專案");
        std::fs::create_dir(&real).unwrap();
        std::os::unix::fs::symlink(&real, root.join("link")).unwrap();
        assert_eq!(canonical_dir(&root.join("link")).unwrap(), real);
        // Linux tells upper case from lower.
        if cfg!(not(target_os = "linux")) {
            assert_eq!(canonical_dir(&root.join("mixed case 專案")).unwrap(), real);
        }
    }

    #[test]
    fn rejects_files_and_missing_folders() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("file");
        std::fs::write(&file, b"x").unwrap();
        assert!(matches!(
            canonical_dir(&file),
            Err(Rejection::Unavailable(_))
        ));
        assert!(matches!(
            canonical_dir(&directory.path().join("missing")),
            Err(Rejection::Unavailable(_))
        ));
    }
}
