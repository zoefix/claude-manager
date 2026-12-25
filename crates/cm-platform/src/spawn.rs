//! Starting a background process that outlives its parent.

use std::fmt;
use std::sync::{Mutex, MutexGuard, PoisonError};

use nix::sys::signal::Signal;
use nix::sys::wait::WaitStatus;

#[cfg(target_os = "linux")]
#[path = "linux/spawn.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "spawn/macos.rs"]
mod system;

pub use system::spawn_detached;

/// How a child that [`reap_in_background`] collected ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChildExit {
    /// It exited with this code.
    Code(i32),
    /// This signal ended it.
    Signal(i32),
}

impl fmt::Display for ChildExit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Code(code) => write!(formatter, "{code}"),
            Self::Signal(number) => match Signal::try_from(number) {
                Ok(signal) => write!(formatter, "signal {number} ({})", signal.as_str()),
                Err(_) => write!(formatter, "signal {number}"),
            },
        }
    }
}

/// A child [`reap_in_background`] waits for: still running, or how it ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReapedChild {
    Running,
    Ended(ChildExit),
}

/// The children being waited for, and the last few that ended, oldest first.
static CHILDREN: Mutex<Vec<(u32, ReapedChild)>> = Mutex::new(Vec::new());
/// Ended children kept for whoever asks how they ended; older ones are forgotten.
const ENDED_KEPT: usize = 8;

/// Collects the exit status of a detached child on a background thread, so it never lingers
/// as a zombie in a long-running parent. How it ended stays readable with [`reaped_child`].
pub fn reap_in_background(pid: u32) {
    note(pid, ReapedChild::Running);
    let spawned = std::thread::Builder::new()
        .name("cm-reaper".to_owned())
        .spawn(move || {
            let child = nix::unistd::Pid::from_raw(pid as i32);
            let status = loop {
                match nix::sys::wait::waitpid(child, None) {
                    Err(nix::errno::Errno::EINTR) => {}
                    status => break status,
                }
            };
            match status {
                Ok(WaitStatus::Exited(_, code)) => {
                    note(pid, ReapedChild::Ended(ChildExit::Code(code)));
                }
                Ok(WaitStatus::Signaled(_, signal, _)) => {
                    note(pid, ReapedChild::Ended(ChildExit::Signal(signal as i32)));
                }
                _ => forget(pid),
            }
        });
    if let Err(error) = spawned {
        forget(pid);
        tracing::warn!(pid, %error, "could not start a thread to reap a child process");
    }
}

/// What became of `pid`, when it is a child [`reap_in_background`] waits for. `None` for any
/// other process, and for a child that ended long enough ago to be forgotten: a process id
/// remembered as ended may belong to another process by now.
pub fn reaped_child(pid: u32) -> Option<ReapedChild> {
    children()
        .iter()
        .find(|(child, _)| *child == pid)
        .map(|(_, state)| *state)
}

fn note(pid: u32, state: ReapedChild) {
    remember(&mut children(), pid, state);
}

/// Records `state` for `pid`, forgetting the oldest ended children beyond [`ENDED_KEPT`].
fn remember(children: &mut Vec<(u32, ReapedChild)>, pid: u32, state: ReapedChild) {
    children.retain(|(child, _)| *child != pid);
    children.push((pid, state));
    let ended = |state: &ReapedChild| matches!(state, ReapedChild::Ended(_));
    let mut forgotten = children
        .iter()
        .filter(|(_, state)| ended(state))
        .count()
        .saturating_sub(ENDED_KEPT);
    children.retain(|(_, state)| {
        let forgets = forgotten > 0 && ended(state);
        forgotten -= usize::from(forgets);
        !forgets
    });
}

fn forget(pid: u32) {
    children().retain(|(child, _)| *child != pid);
}

fn children() -> MutexGuard<'static, Vec<(u32, ReapedChild)>> {
    // Every critical section leaves the list consistent, so a panic elsewhere can't corrupt it.
    CHILDREN.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::io;
    use std::path::Path;
    use std::time::{Duration, Instant};

    use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};
    use nix::unistd::{Pid, getsid};

    use super::*;

    #[test]
    fn child_runs_in_its_own_session_with_quiet_stdio() {
        let dir = tempfile::TempDir::new().unwrap();
        let marker = dir.path().join("marker");
        let script = format!("echo noise; echo $PPID > '{}'", marker.display());
        let args = [OsStr::new("-c"), OsStr::new(&script)];
        let pid = spawn_detached(Path::new("/bin/sh"), &args, |key| key == "PATH").unwrap();
        let child = Pid::from_raw(pid as i32);
        let session = getsid(Some(child));

        let deadline = Instant::now() + Duration::from_secs(5);
        let status = loop {
            match waitpid(child, Some(WaitPidFlag::WNOHANG)).unwrap() {
                WaitStatus::StillAlive if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                status => break status,
            }
        };
        assert_eq!(status, WaitStatus::Exited(child, 0));
        assert!(marker.exists());
        if let Ok(session) = session {
            assert_eq!(session, child, "the child leads its own session");
        }
    }

    #[test]
    fn reports_a_missing_program() {
        let error = spawn_detached(Path::new("/nonexistent/program"), &[], |_| true).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }

    /// Starts `script` in `/bin/sh` the way the daemon starts, and returns how it ended.
    fn reaped_end_of(script: &str) -> ChildExit {
        reaped_end_in(Path::new("/bin/sh"), script)
    }

    fn reaped_end_in(shell: &Path, script: &str) -> ChildExit {
        let args = [OsStr::new("-c"), OsStr::new(script)];
        let pid = spawn_detached(shell, &args, |_| false).unwrap();
        reap_in_background(pid);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match reaped_child(pid) {
                Some(ReapedChild::Ended(exit)) => return exit,
                Some(ReapedChild::Running) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                other => panic!("{script}: {other:?}"),
            }
        }
    }

    #[test]
    fn keeps_how_a_reaped_child_ended() {
        assert_eq!(reaped_end_of("exit 3"), ChildExit::Code(3));
        assert_eq!(reaped_end_of("kill -KILL $$"), ChildExit::Signal(9));
        assert_eq!(reaped_child(u32::MAX), None, "not a child");
    }

    #[test]
    fn a_child_does_not_stay_in_the_folder_it_was_started_from() {
        let script = "[ \"$(/bin/pwd -P)\" = / ]";
        assert_eq!(reaped_end_of(script), ChildExit::Code(0));
    }

    #[test]
    fn a_program_given_from_the_callers_folder_is_found() {
        let here = std::env::current_dir().unwrap();
        // By way of this folder's own name, so that it leads nowhere from the root folder.
        let mut shell = Path::new("..").join(here.file_name().unwrap());
        shell.extend(here.components().skip(1).map(|_| ".."));
        shell.push("bin/sh");
        assert_eq!(reaped_end_in(&shell, "exit 3"), ChildExit::Code(3));
    }

    #[test]
    fn running_children_stay_and_only_the_last_ended_ones_are_kept() {
        let mut children = Vec::new();
        remember(&mut children, 1, ReapedChild::Running);
        for pid in 2..=12 {
            remember(&mut children, pid, ReapedChild::Ended(ChildExit::Code(0)));
        }
        let pids: Vec<u32> = children.iter().map(|(pid, _)| *pid).collect();
        assert_eq!(pids, [1, 5, 6, 7, 8, 9, 10, 11, 12]);
        remember(&mut children, 1, ReapedChild::Ended(ChildExit::Signal(9)));
        assert_eq!(children.len(), ENDED_KEPT);
        assert_eq!(
            children.last(),
            Some(&(1, ReapedChild::Ended(ChildExit::Signal(9))))
        );
    }

    #[test]
    fn says_how_a_child_ended() {
        assert_eq!(ChildExit::Code(1).to_string(), "1");
        assert_eq!(ChildExit::Signal(9).to_string(), "signal 9 (SIGKILL)");
        assert_eq!(ChildExit::Signal(999).to_string(), "signal 999");
    }
}
