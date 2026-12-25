//! A detached build outlives the control program that queued for it, so the process around it
//! (`shell::wrapper`) holds the slot from its start, and the system frees it when that process
//! ends, however it does. The two systems tie a file lock to different things:
//!
//! - Unix: `flock` belongs to the open file, not to a process. The other process gets our open
//!   file as its standard input, and with it the lock.
//! - Windows: `LockFileEx` belongs to the process that asked for it, and goes when that one
//!   ends, whoever else has the file open. The other process has to ask for itself: we let go
//!   of the lock once it is ready to, and nobody else gets a turn until it has it. A lock that
//!   is free for another reason, such as our own end, is not meant for it, so we write in a
//!   file that the slot is given. It starts the build only once it has taken that file away;
//!   when that takes too long we take it back, and only one side can. While something else keeps
//!   the file open, neither can: then the build is refused, and the other process, which may
//!   still get the file and begin, is ended all the same.

use std::io;

#[cfg(any(windows, test))]
use {
    super::queue,
    std::fs,
    std::path::{Path, PathBuf},
    std::time::{Duration, Instant},
};

use super::Slot;

/// How long the other process may take to get ready: PowerShell starts slowly on a busy computer.
#[cfg(any(windows, test))]
const READY_WITHIN: Duration = Duration::from_secs(60);
/// How long it may take to take the lock once it can. The line stands still meanwhile, so this
/// is well below what makes a waiter lose its place.
#[cfg(any(windows, test))]
const TAKEN_WITHIN: Duration = Duration::from_secs(5);
#[cfg(any(windows, test))]
const PAUSE: Duration = Duration::from_millis(10);
/// What tells the other process that the lock was let go for it.
#[cfg(any(windows, test))]
pub(crate) const GIVEN: &str = "given";

impl Slot {
    /// The lock as the standard input of the process that is to hold the slot; [`Self::leave`]
    /// it to that one once it runs.
    #[cfg(unix)]
    pub(crate) fn as_stdin(&self) -> io::Result<std::process::Stdio> {
        Ok(self.lock.try_clone()?.into())
    }

    /// Another process holds the slot now, until it ends.
    #[cfg(unix)]
    pub(crate) fn leave(mut self) {
        self.is_handed_over = true;
    }

    /// The file the other process has to lock.
    #[cfg(any(windows, test))]
    pub(crate) fn lock_path(&self) -> PathBuf {
        self.note.with_extension("lock")
    }

    /// Passes the slot to another process, which makes the file `asking` when it is ready to
    /// lock [`Self::lock_path`], and moves it away once it has and reads [`GIVEN`] there. Fails,
    /// giving the slot back, when that process ends or takes too long; the caller ends it then.
    #[cfg(any(windows, test))]
    pub(crate) fn hand_over(
        mut self,
        asking: &Path,
        mut is_running: impl FnMut() -> bool,
    ) -> io::Result<()> {
        let folder = self.note.parent().unwrap_or(Path::new("."));
        let mut line = None;
        let mut wait =
            |limit, is_so: &mut dyn FnMut() -> bool| until(limit, &mut is_running, is_so);
        let is_ready = wait(READY_WITHIN, &mut || asking.exists())
            && wait(TAKEN_WITHIN, &mut || {
                line = queue::lock_queue(folder).ok().flatten();
                line.is_some()
            });
        if !is_ready {
            return Err(not_taken_over());
        }
        // On Windows not while the other process still has it open.
        let is_taken = wait(TAKEN_WITHIN, &mut || fs::write(asking, GIVEN).is_ok())
            && self.lock.unlock().is_ok()
            && wait(TAKEN_WITHIN, &mut || {
                matches!(asking.try_exists(), Ok(false))
            });
        let is_refused = !is_taken && take_back(asking);
        if is_refused {
            // While nobody else can take the slot, and with it write a note of its own.
            let _ = fs::remove_file(&self.note);
        }
        self.is_handed_over = true;
        drop(line);
        if is_refused {
            Err(not_taken_over())
        } else {
            Ok(())
        }
    }
}

#[cfg(any(windows, test))]
fn not_taken_over() -> io::Error {
    io::Error::other(
        "the build was not started: the process around it did not take over its build slot",
    )
}

/// Takes the file `asking` back; false when the other process was first, and has the slot.
#[cfg(any(windows, test))]
pub(super) fn take_back(asking: &Path) -> bool {
    let started = Instant::now();
    loop {
        match fs::remove_file(asking) {
            Ok(()) => return true,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return false,
            // On Windows not while anything has it open.
            Err(_) if started.elapsed() < TAKEN_WITHIN => std::thread::sleep(PAUSE),
            Err(error) => {
                tracing::warn!(%error, "could not take a build slot back");
                return true;
            }
        }
    }
}

/// Waits until `is_so`, which may still come true in the moment the other process ends.
#[cfg(any(windows, test))]
fn until(
    limit: Duration,
    is_running: &mut impl FnMut() -> bool,
    is_so: &mut dyn FnMut() -> bool,
) -> bool {
    let started = Instant::now();
    loop {
        let is_over = !is_running() || started.elapsed() >= limit;
        if is_so() {
            return true;
        }
        if is_over {
            return false;
        }
        std::thread::sleep(PAUSE);
    }
}
