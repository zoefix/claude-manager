//! Each command's link, and how Claude Manager tells its own links from anything else: by
//! where they point, never by their name alone.

use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use thiserror::Error;

use super::{remove_if_present, sibling};

/// The `cm` program links should point at, and where it was when the links were last made.
#[derive(Debug, Clone, Copy)]
pub struct LinkTarget<'a> {
    pub program: &'a Path,
    /// Recorded at install time; `None` when nothing was recorded.
    pub previous: Option<&'a Path>,
}

/// What sits at a command's place in the folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkStatus {
    Missing,
    /// A link to the program.
    Ours,
    /// Claude Manager's link that needs updating: it points at the recorded earlier place of
    /// the program, as after the app moved, or at the program while the program is missing.
    Stale,
    /// Anything else. Never replaced or removed.
    Foreign,
}

/// What [`install_link`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkChange {
    Unchanged,
    Created,
    Repaired,
}

#[derive(Debug, Error)]
pub enum LinkError {
    #[error("{} already exists and is not a Claude Manager link", path.display())]
    Conflict { path: PathBuf },
    #[error("could not change {}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

/// Classifies what is at `link`.
pub fn link_status(link: &Path, target: LinkTarget<'_>) -> LinkStatus {
    let points_at = match fs::read_link(link) {
        Ok(points_at) => points_at,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return LinkStatus::Missing,
        // Not a symbolic link at all, or unreadable.
        Err(_) => return LinkStatus::Foreign,
    };
    if refers_to(link, &points_at, target.program) {
        return if target.program.is_file() {
            LinkStatus::Ours
        } else {
            LinkStatus::Stale
        };
    }
    if target.previous == Some(points_at.as_path()) {
        return LinkStatus::Stale;
    }
    LinkStatus::Foreign
}

/// Whether a link at `link` pointing at `points_at` leads to `program`, directly or through
/// other links.
fn refers_to(link: &Path, points_at: &Path, program: &Path) -> bool {
    if points_at == program {
        return true;
    }
    let absolute = match link.parent() {
        Some(dir) if points_at.is_relative() => dir.join(points_at),
        _ => points_at.to_owned(),
    };
    matches!(
        (fs::canonicalize(&absolute), fs::canonicalize(program)),
        (Ok(real), Ok(program)) if real == program
    )
}

/// Points `link` at the program, creating it or updating a stale one. Anything else at that
/// place is a conflict and stays as it is.
pub fn install_link(link: &Path, target: LinkTarget<'_>) -> Result<LinkChange, LinkError> {
    let failed = |source| LinkError::Io {
        path: link.to_owned(),
        source,
    };
    match link_status(link, target) {
        LinkStatus::Ours => Ok(LinkChange::Unchanged),
        LinkStatus::Foreign => Err(LinkError::Conflict {
            path: link.to_owned(),
        }),
        LinkStatus::Missing => match symlink(target.program, link) {
            Ok(()) => Ok(LinkChange::Created),
            // Something appeared since the check; leave it alone.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                Err(LinkError::Conflict {
                    path: link.to_owned(),
                })
            }
            Err(error) => Err(failed(error)),
        },
        LinkStatus::Stale => {
            // Swap in a fresh link with a rename, so the name never disappears in between.
            let temporary = sibling(link, "new");
            remove_if_present(&temporary).map_err(failed)?;
            symlink(target.program, &temporary).map_err(failed)?;
            if let Err(error) = fs::rename(&temporary, link) {
                let _ = fs::remove_file(&temporary);
                return Err(failed(error));
            }
            Ok(LinkChange::Repaired)
        }
    }
}

/// Removes `link` if Claude Manager made it; reports whether anything was removed.
pub fn remove_link(link: &Path, target: LinkTarget<'_>) -> Result<bool, LinkError> {
    match link_status(link, target) {
        LinkStatus::Ours | LinkStatus::Stale => match fs::remove_file(link) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(source) => Err(LinkError::Io {
                path: link.to_owned(),
                source,
            }),
        },
        LinkStatus::Missing | LinkStatus::Foreign => Ok(false),
    }
}

/// Names in `dir` that look like Claude Manager commands (`cm`, `claude-manager`, `claudeN`,
/// `codexN`), whatever they are. Lets cleanups find links for accounts that no longer exist.
pub fn command_names_in(dir: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir)? {
        let Ok(name) = entry?.file_name().into_string() else {
            continue;
        };
        // Its links are lowercase; one spelled otherwise was renamed by the user.
        let is_account_command =
            cm_model::is_command_name(&name) && !name.contains(char::is_uppercase);
        if is_account_command || name == "cm" || name == "claude-manager" {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Setup {
        _dir: tempfile::TempDir,
        bin: PathBuf,
        program: PathBuf,
    }

    impl Setup {
        fn target(&self) -> LinkTarget<'_> {
            LinkTarget {
                program: &self.program,
                previous: Some(Path::new(OLD_PLACE)),
            }
        }
    }

    /// Where the program was recorded before the app moved.
    const OLD_PLACE: &str = "/Applications/Old Place.app/Contents/MacOS/cm";

    fn setup() -> Setup {
        let dir = tempfile::TempDir::new().unwrap();
        let app = dir.path().join("app");
        let bin = dir.path().join("bin");
        fs::create_dir(&app).unwrap();
        fs::create_dir(&bin).unwrap();
        let program = app.join("cm");
        fs::write(&program, "#!/bin/sh\n").unwrap();
        Setup {
            bin,
            program,
            _dir: dir,
        }
    }

    #[test]
    fn classifies_what_is_in_place() {
        let setup = setup();
        let target = setup.target();
        let status = |name: &str| link_status(&setup.bin.join(name), target);
        assert_eq!(status("claude1"), LinkStatus::Missing);
        symlink(&setup.program, setup.bin.join("claude1")).unwrap();
        assert_eq!(status("claude1"), LinkStatus::Ours);
        symlink("../app/cm", setup.bin.join("claude2")).unwrap();
        assert_eq!(status("claude2"), LinkStatus::Ours, "a relative link");
        symlink(OLD_PLACE, setup.bin.join("claude3")).unwrap();
        assert_eq!(
            status("claude3"),
            LinkStatus::Stale,
            "left behind by a move"
        );
        symlink(
            "/Applications/Other.app/Contents/MacOS/cm",
            setup.bin.join("claude4"),
        )
        .unwrap();
        assert_eq!(
            status("claude4"),
            LinkStatus::Foreign,
            "a dangling cm that was never recorded"
        );
        symlink("/bin/sh", setup.bin.join("claude5")).unwrap();
        assert_eq!(status("claude5"), LinkStatus::Foreign);
        fs::write(setup.bin.join("claude6"), "#!/bin/sh\necho old tool\n").unwrap();
        assert_eq!(status("claude6"), LinkStatus::Foreign);
        let unrecorded = LinkTarget {
            previous: None,
            ..target
        };
        assert_eq!(
            link_status(&setup.bin.join("claude3"), unrecorded),
            LinkStatus::Foreign
        );
    }

    #[test]
    fn a_link_to_a_missing_program_needs_repair() {
        let setup = setup();
        let link = setup.bin.join("claude1");
        symlink(&setup.program, &link).unwrap();
        fs::remove_file(&setup.program).unwrap();
        assert_eq!(link_status(&link, setup.target()), LinkStatus::Stale);
    }

    #[test]
    fn installs_and_repairs_but_never_replaces_other_files() {
        let setup = setup();
        let target = setup.target();
        let link = setup.bin.join("claude1");
        assert_eq!(install_link(&link, target).unwrap(), LinkChange::Created);
        assert_eq!(install_link(&link, target).unwrap(), LinkChange::Unchanged);
        assert_eq!(fs::read_link(&link).unwrap(), setup.program);

        let moved = setup.bin.join("claude2");
        symlink(OLD_PLACE, &moved).unwrap();
        assert_eq!(install_link(&moved, target).unwrap(), LinkChange::Repaired);
        assert_eq!(fs::read_link(&moved).unwrap(), setup.program);

        let file = setup.bin.join("claude3");
        fs::write(&file, "mine").unwrap();
        assert!(matches!(
            install_link(&file, target),
            Err(LinkError::Conflict { .. })
        ));
        assert_eq!(fs::read(&file).unwrap(), b"mine");
        let leftovers: Vec<_> = fs::read_dir(&setup.bin)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().starts_with('.'))
            .collect();
        assert!(leftovers.is_empty(), "no temporary files are left behind");
    }

    #[test]
    fn removes_only_its_own_links() {
        let setup = setup();
        let target = setup.target();
        let ours = setup.bin.join("claude1");
        install_link(&ours, target).unwrap();
        let stale = setup.bin.join("claude2");
        symlink(OLD_PLACE, &stale).unwrap();
        let foreign = setup.bin.join("claude3");
        symlink("/bin/sh", &foreign).unwrap();
        let someone_elses = setup.bin.join("cm");
        symlink("/nowhere/venv/bin/cm", &someone_elses).unwrap();

        assert!(remove_link(&ours, target).unwrap());
        assert!(remove_link(&stale, target).unwrap());
        assert!(!remove_link(&foreign, target).unwrap());
        assert!(!remove_link(&someone_elses, target).unwrap());
        assert!(!remove_link(&setup.bin.join("claude9"), target).unwrap());
        assert!(fs::symlink_metadata(&foreign).is_ok());
        assert!(fs::symlink_metadata(&someone_elses).is_ok());
        assert!(fs::symlink_metadata(&ours).is_err());
    }

    #[test]
    fn finds_command_names_only() {
        let setup = setup();
        for name in [
            "cm",
            "claude-manager",
            "claude1",
            "claude12",
            "claude",
            "claudex",
            "Claude3",
            "codex2",
            "codex",
            "codexy",
            "tool",
        ] {
            fs::write(setup.bin.join(name), "").unwrap();
        }
        assert_eq!(
            command_names_in(&setup.bin).unwrap(),
            ["claude-manager", "claude1", "claude12", "cm", "codex2"]
        );
    }
}
