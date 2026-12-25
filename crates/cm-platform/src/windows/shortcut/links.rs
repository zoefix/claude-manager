//! Each command's file, a copy of the `cm` program, and how Claude Manager tells its own
//! copies from anything else: by their bytes, never by their name alone.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

use super::{content, files};
use crate::{COMMAND_MARKER, file_identity, is_reparse, open_without_links, path_list};

/// The `cm` program the commands are copies of, and where it was when they were last made.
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
    /// A copy of the program.
    Ours,
    /// Claude Manager's copy that needs updating: an earlier `cm` that carries
    /// [`COMMAND_MARKER`], or a copy of the program's recorded earlier place.
    Stale,
    /// Anything else, including every reparse point and folder. Never replaced or removed.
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
    #[error("{} already exists and is not a Claude Manager command", path.display())]
    Conflict { path: PathBuf },
    #[error("could not change {}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

/// Classifies what is at `link`, without following reparse points.
pub fn link_status(link: &Path, target: LinkTarget<'_>) -> LinkStatus {
    match fs::symlink_metadata(link) {
        Ok(metadata) if metadata.is_file() && !is_reparse(&metadata) => {}
        Ok(_) => return LinkStatus::Foreign,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return LinkStatus::Missing,
        Err(_) => return LinkStatus::Foreign,
    }
    // Checked again on the handle: the name may have changed hands since.
    open_without_links(link)
        .and_then(|file| classify(&file, target))
        .unwrap_or(LinkStatus::Foreign)
}

fn classify(file: &File, target: LinkTarget<'_>) -> io::Result<LinkStatus> {
    // The program itself, as when the app's own folder holds the commands, is never touched.
    let identity = file_identity(file)?;
    let is_itself = |program: &Path| {
        File::open(program)
            .and_then(|program| file_identity(&program))
            .is_ok_and(|program| program == identity)
    };
    if is_itself(target.program) || target.previous.is_some_and(is_itself) {
        return Ok(LinkStatus::Foreign);
    }
    if target.program.is_file() && content::is_copy_of(file, target.program)? {
        return Ok(LinkStatus::Ours);
    }
    if content::contains(file, COMMAND_MARKER)? {
        return Ok(LinkStatus::Stale);
    }
    if let Some(previous) = target.previous
        && previous != target.program
        && previous.is_file()
        && content::is_copy_of(file, previous)?
    {
        return Ok(LinkStatus::Stale);
    }
    Ok(LinkStatus::Foreign)
}

/// Puts a copy of the program at `link`, creating it or updating a stale one. Anything else
/// at that place is a conflict and stays as it is.
pub fn install_link(link: &Path, target: LinkTarget<'_>) -> Result<LinkChange, LinkError> {
    let failed = |source| LinkError::Io {
        path: link.to_owned(),
        source,
    };
    let status = link_status(link, target);
    match status {
        LinkStatus::Ours => return Ok(LinkChange::Unchanged),
        LinkStatus::Foreign => {
            return Err(LinkError::Conflict {
                path: link.to_owned(),
            });
        }
        LinkStatus::Missing | LinkStatus::Stale => {}
    }
    let temporary = files::write_copy(link, target.program).map_err(failed)?;
    let placed = if status == LinkStatus::Missing {
        files::put_in_place(&temporary, link)
    } else {
        files::replace(&temporary, link)
    };
    match placed {
        Ok(()) if status == LinkStatus::Missing => Ok(LinkChange::Created),
        Ok(()) => Ok(LinkChange::Repaired),
        Err(error) => {
            let _ = fs::remove_file(&temporary);
            // Something appeared since the check; leave it alone.
            if status == LinkStatus::Missing && error.kind() == io::ErrorKind::AlreadyExists {
                Err(LinkError::Conflict {
                    path: link.to_owned(),
                })
            } else {
                Err(failed(error))
            }
        }
    }
}

/// Removes `link` if Claude Manager made it; reports whether anything was removed.
pub fn remove_link(link: &Path, target: LinkTarget<'_>) -> Result<bool, LinkError> {
    match link_status(link, target) {
        LinkStatus::Ours | LinkStatus::Stale => {
            files::delete(link).map_err(|source| LinkError::Io {
                path: link.to_owned(),
                source,
            })
        }
        LinkStatus::Missing | LinkStatus::Foreign => Ok(false),
    }
}

/// Commands in `dir` whose files look like Claude Manager's (`cm.exe`, `claude-manager.exe`,
/// `claudeN.exe`, `codexN.exe`, in any case), whatever they hold: lowercase, without `.exe`,
/// sorted. Lets cleanups find copies for accounts that no longer exist.
pub fn command_names_in(dir: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        if let Some(name) = entry.file_name().to_str().and_then(path_list::command_name) {
            names.push(name);
        }
    }
    names.sort();
    // Folders can be made case-sensitive.
    names.dedup();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Setup {
        _dir: tempfile::TempDir,
        bin: PathBuf,
        program: PathBuf,
        previous: PathBuf,
    }

    impl Setup {
        fn target(&self) -> LinkTarget<'_> {
            LinkTarget {
                program: &self.program,
                previous: Some(&self.previous),
            }
        }
    }

    fn setup() -> Setup {
        let dir = tempfile::TempDir::new().unwrap();
        let app = dir.path().join("app");
        let old = dir.path().join("old");
        let bin = dir.path().join("bin");
        for folder in [&app, &old, &bin] {
            fs::create_dir(folder).unwrap();
        }
        let program = app.join("cm.exe");
        let mut current = b"MZ cm 2 ".to_vec();
        current.extend_from_slice(COMMAND_MARKER);
        fs::write(&program, current).unwrap();
        // Built before the marker existed.
        let previous = old.join("cm.exe");
        fs::write(&previous, b"MZ cm 1").unwrap();
        Setup {
            bin,
            program,
            previous,
            _dir: dir,
        }
    }

    #[test]
    fn classifies_what_is_in_place() {
        let setup = setup();
        let target = setup.target();
        let status = |name: &str| link_status(&setup.bin.join(name), target);
        assert_eq!(status("claude1.exe"), LinkStatus::Missing);
        fs::copy(&setup.program, setup.bin.join("claude1.exe")).unwrap();
        assert_eq!(status("claude1.exe"), LinkStatus::Ours);
        let mut older = b"MZ cm 1.5 ".to_vec();
        older.extend_from_slice(COMMAND_MARKER);
        fs::write(setup.bin.join("claude2.exe"), older).unwrap();
        assert_eq!(status("claude2.exe"), LinkStatus::Stale, "an older cm");
        fs::copy(&setup.previous, setup.bin.join("claude3.exe")).unwrap();
        assert_eq!(
            status("claude3.exe"),
            LinkStatus::Stale,
            "left behind by a move"
        );
        fs::write(setup.bin.join("claude4.exe"), b"MZ another tool").unwrap();
        assert_eq!(status("claude4.exe"), LinkStatus::Foreign);
        fs::create_dir(setup.bin.join("claude5.exe")).unwrap();
        assert_eq!(status("claude5.exe"), LinkStatus::Foreign);
        let unrecorded = LinkTarget {
            previous: None,
            ..target
        };
        assert_eq!(
            link_status(&setup.bin.join("claude3.exe"), unrecorded),
            LinkStatus::Foreign
        );
        assert_eq!(
            link_status(&setup.program, target),
            LinkStatus::Foreign,
            "the program itself"
        );
        assert_eq!(link_status(&setup.previous, target), LinkStatus::Foreign);
        fs::hard_link(&setup.program, setup.bin.join("cm.exe")).unwrap();
        assert_eq!(status("cm.exe"), LinkStatus::Foreign, "another name of it");
        assert!(!remove_link(&setup.program, target).unwrap());
        assert!(setup.program.is_file());
    }

    #[test]
    fn a_copy_of_a_missing_program_needs_repair() {
        let setup = setup();
        let link = setup.bin.join("claude1.exe");
        fs::copy(&setup.program, &link).unwrap();
        fs::remove_file(&setup.program).unwrap();
        assert_eq!(link_status(&link, setup.target()), LinkStatus::Stale);
    }

    #[test]
    fn never_follows_links_to_the_program() {
        let setup = setup();
        let link = setup.bin.join("claude1.exe");
        if std::os::windows::fs::symlink_file(&setup.program, &link).is_err() {
            // Creating symbolic links needs Developer Mode or an administrator.
            return;
        }
        assert_eq!(link_status(&link, setup.target()), LinkStatus::Foreign);
        assert!(matches!(
            install_link(&link, setup.target()),
            Err(LinkError::Conflict { .. })
        ));
        assert!(!remove_link(&link, setup.target()).unwrap());
        assert!(fs::symlink_metadata(&link).is_ok());
        assert!(setup.program.is_file());
    }

    #[test]
    fn installs_and_repairs_but_never_replaces_other_files() {
        let setup = setup();
        let target = setup.target();
        let link = setup.bin.join("claude1.exe");
        assert_eq!(install_link(&link, target).unwrap(), LinkChange::Created);
        assert_eq!(install_link(&link, target).unwrap(), LinkChange::Unchanged);
        assert_eq!(fs::read(&link).unwrap(), fs::read(&setup.program).unwrap());

        let moved = setup.bin.join("claude2.exe");
        fs::copy(&setup.previous, &moved).unwrap();
        assert_eq!(install_link(&moved, target).unwrap(), LinkChange::Repaired);
        assert_eq!(link_status(&moved, target), LinkStatus::Ours);

        let file = setup.bin.join("claude3.exe");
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
    fn removes_only_its_own_copies() {
        let setup = setup();
        let target = setup.target();
        let ours = setup.bin.join("claude1.exe");
        install_link(&ours, target).unwrap();
        let stale = setup.bin.join("claude2.exe");
        fs::copy(&setup.previous, &stale).unwrap();
        let foreign = setup.bin.join("cm.exe");
        fs::write(&foreign, b"MZ someone else's cm").unwrap();

        assert!(remove_link(&ours, target).unwrap());
        assert!(remove_link(&stale, target).unwrap());
        assert!(!remove_link(&foreign, target).unwrap());
        assert!(!remove_link(&setup.bin.join("claude9.exe"), target).unwrap());
        assert!(foreign.is_file());
        assert!(!ours.exists());
        assert!(!stale.exists());
    }

    #[test]
    fn finds_command_names_only() {
        let setup = setup();
        for name in [
            "cm.exe",
            "Claude-Manager.EXE",
            "claude1.exe",
            "CLAUDE12.exe",
            "claude.exe",
            "claudex.exe",
            "claude3",
            "Codex2.exe",
            "codex.exe",
            "tool.exe",
        ] {
            fs::write(setup.bin.join(name), "").unwrap();
        }
        fs::create_dir(setup.bin.join("claude4.exe")).unwrap();
        assert_eq!(
            command_names_in(&setup.bin).unwrap(),
            ["claude-manager", "claude1", "claude12", "cm", "codex2"]
        );
    }
}
