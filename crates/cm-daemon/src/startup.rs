//! Housekeeping before the daemon serves anything. Blocking.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_platform::Paths;
#[cfg(unix)]
use cm_platform::raise_open_file_limit;

use crate::children::ChildRegistry;
use crate::errors::Chain;
use crate::handlers::instances::erase;
use crate::mcp::{BUILD_SLOTS, BUILD_SLOTS_DIR};
use crate::state_file::{self, DaemonState};

/// How long a leftover process from a crashed daemon gets to exit after SIGTERM.
const ORPHAN_GRACE: Duration = Duration::from_secs(3);

/// Returns how the previous daemon ended. Marks this run as not yet shut down cleanly, stops
/// processes the previous daemon left behind, and clears `run/` (except the lock and the build
/// slots).
pub(crate) fn prepare(paths: &Paths) -> io::Result<DaemonState> {
    #[cfg(unix)]
    match raise_open_file_limit() {
        Ok(limit) => tracing::debug!(limit, "raised the open file limit"),
        Err(error) => tracing::warn!(error = %Chain(&error), "could not raise the open file limit"),
    }
    let previous = state_file::previous_run(&paths.daemon_state());
    if !previous.clean_shutdown {
        tracing::warn!("the previous daemon stopped unexpectedly");
    } else if previous.stopped_for_update {
        tracing::info!("the previous daemon stopped its accounts for an update");
    }
    state_file::write(&paths.daemon_state(), DaemonState::default())?;
    ChildRegistry::new(paths.pids_dir()).stop_all(ORPHAN_GRACE);
    clear_run_dir(paths)?;
    std::fs::write(paths.pid_file(), format!("{}\n", std::process::id()))?;
    Ok(previous)
}

/// A link in place of the build slots' folder goes like anything else, and is not followed.
fn clear_run_dir(paths: &Paths) -> io::Result<()> {
    let lock = paths.lock_file();
    let build_slots = paths.run_dir().join(BUILD_SLOTS_DIR);
    for entry in std::fs::read_dir(paths.run_dir())? {
        let entry = entry?;
        let path = entry.path();
        if path == lock {
            continue;
        }
        let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        let removed = if is_folder && path == build_slots {
            tidy_build_slots(&path)
        } else if path.is_dir() {
            std::fs::remove_dir_all(&path)
                .and_then(|()| cm_platform::create_private_dir(&path).map_err(io::Error::other))
        } else {
            std::fs::remove_file(&path)
        };
        if let Err(error) = removed {
            tracing::warn!(path = %path.display(), error = %Chain(&error), "could not clear a runtime file");
        }
    }
    Ok(())
}

/// Leaves the files the build slots consist of: a detached build runs on while the daemon
/// restarts and holds the lock of its slot, which would look free in a new file.
fn tidy_build_slots(folder: &Path) -> io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let is_file = entry.file_type()?.is_file();
        let path = entry.path();
        if is_file && entry.file_name().to_str().is_some_and(is_build_slot_file) {
            continue;
        }
        if path.is_dir() {
            std::fs::remove_dir_all(&path)?;
        } else {
            std::fs::remove_file(&path)?;
        }
    }
    cm_platform::create_private_dir(folder).map_err(io::Error::other)
}

/// The names cm-hostctl uses there (its `build_slots/queue.rs`).
fn is_build_slot_file(name: &str) -> bool {
    let numbered = |prefix: &str| {
        let (number, extension) = name.strip_prefix(prefix)?.split_once('.')?;
        let number = number.parse::<u64>().ok()?;
        matches!(extension, "lock" | "json").then_some(number)
    };
    matches!(name, "queue.lock" | "next-ticket")
        || numbered("slot-").is_some_and(|slot| (1..=u64::from(BUILD_SLOTS)).contains(&slot))
        || numbered("ticket-").is_some()
}

/// Erases everything in the trash but `kept`.
pub(crate) fn purge_trash(trash: &Path, kept: &[PathBuf]) {
    let Ok(entries) = std::fs::read_dir(trash) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if kept.contains(&path) {
            continue;
        }
        if path.is_dir() {
            erase(&path);
        } else if let Err(error) = std::fs::remove_file(&path) {
            tracing::warn!(path = %path.display(), error = %Chain(&error), "could not erase a trashed file");
        }
    }
}

#[cfg(test)]
#[path = "startup_tests.rs"]
mod tests;
