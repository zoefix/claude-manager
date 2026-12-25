//! Recognizing processes again later, so that a recorded child is only ever signalled while it
//! is still the same program. Process ids alone are reused.

use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use nix::errno::Errno;
use nix::sys::signal::{Signal, kill, killpg};
use nix::unistd::Pid;
use serde::{Deserialize, Serialize};

#[cfg(target_os = "linux")]
use crate::linux::processes as system;
#[cfg(target_os = "macos")]
#[path = "process/macos.rs"]
mod system;

use system::executable_path;
pub(crate) use system::{ZOMBIE, bsd_info, child_pids, start_time_us};

const POLL_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessIdentity {
    pub pid: u32,
    /// Microseconds since the Unix epoch.
    pub start_time_us: u64,
    pub executable: PathBuf,
    pub process_group: u32,
}

/// What [`terminate`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Termination {
    /// The process had already exited.
    AlreadyGone,
    /// The pid now belongs to a different program, which was left alone.
    NotOurs,
    /// The process exited after SIGTERM.
    Terminated,
    /// The process had to be killed.
    Killed,
}

impl ProcessIdentity {
    /// The identity of a live process, or `None` when there is none with this pid.
    pub fn of(pid: u32) -> io::Result<Option<Self>> {
        let Ok(raw_pid) = libc::c_int::try_from(pid) else {
            return Ok(None);
        };
        let Some(info) = bsd_info(raw_pid)? else {
            return Ok(None);
        };
        if info.pbi_status == ZOMBIE {
            return Ok(None);
        }
        let Some(executable) = executable_path(raw_pid)? else {
            return Ok(None);
        };
        Ok(Some(Self {
            pid,
            start_time_us: start_time_us(&info),
            executable,
            process_group: info.pbi_pgid,
        }))
    }

    /// Whether `other` is the same process: same pid, start time, and program.
    pub fn is_same_process(&self, other: &Self) -> bool {
        self.pid == other.pid
            && self.start_time_us == other.start_time_us
            && self.executable == other.executable
    }

    fn is_running(&self) -> bool {
        matches!(Self::of(self.pid), Ok(Some(current)) if current.is_same_process(self))
    }

    fn signal(&self, signal: Signal) -> io::Result<()> {
        let pid = Pid::from_raw(self.pid as i32);
        let result = if self.process_group == self.pid {
            killpg(pid, signal)
        } else {
            kill(pid, signal)
        };
        match result {
            Ok(()) | Err(Errno::ESRCH) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
}

/// Stops a recorded process (its whole group when it leads one): SIGTERM, then SIGKILL after
/// `grace`. Blocks while waiting.
pub fn terminate(recorded: &ProcessIdentity, grace: Duration) -> io::Result<Termination> {
    let Some(current) = ProcessIdentity::of(recorded.pid)? else {
        return Ok(Termination::AlreadyGone);
    };
    if !current.is_same_process(recorded) {
        return Ok(Termination::NotOurs);
    }
    current.signal(Signal::SIGTERM)?;
    let deadline = Instant::now() + grace;
    while Instant::now() < deadline {
        if !recorded.is_running() {
            return Ok(Termination::Terminated);
        }
        std::thread::sleep(POLL_INTERVAL);
    }
    current.signal(Signal::SIGKILL)?;
    Ok(Termination::Killed)
}

/// The live (not yet exited) children of `parent`. One that may not be looked at, as those that
/// run as root (`top`, `sudo`), is left out.
pub fn child_processes(parent: u32) -> io::Result<Vec<ProcessIdentity>> {
    Ok(child_pids(parent)?
        .into_iter()
        .filter_map(|pid| ProcessIdentity::of(pid).ok().flatten())
        .collect())
}

/// The effective and real user ids of a live process, or `None` when there is none.
pub(crate) fn process_users(pid: u32) -> io::Result<Option<(u32, u32)>> {
    let Ok(raw_pid) = libc::c_int::try_from(pid) else {
        return Ok(None);
    };
    Ok(bsd_info(raw_pid)?
        .filter(|info| info.pbi_status != ZOMBIE)
        .map(|info| (info.pbi_uid, info.pbi_ruid)))
}

/// The program file of a live process, as the kernel records it.
pub(crate) fn executable_path_of(pid: u32) -> io::Result<Option<PathBuf>> {
    match libc::c_int::try_from(pid) {
        Ok(raw_pid) => executable_path(raw_pid),
        Err(_) => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    use super::*;
    use crate::spawn_std_child;

    fn sleeper() -> std::process::Child {
        spawn_std_child(Command::new("/bin/sleep").arg("30")).unwrap()
    }

    #[test]
    fn identifies_the_current_process() {
        let me = ProcessIdentity::of(std::process::id()).unwrap().unwrap();
        assert_eq!(me.executable, std::env::current_exe().unwrap());
        assert!(me.start_time_us > 0);
        assert!(me.is_same_process(&ProcessIdentity::of(std::process::id()).unwrap().unwrap()));
    }

    #[test]
    fn lists_live_children_only() {
        let mut first = sleeper();
        let mut second = sleeper();
        let program = std::fs::canonicalize("/bin/sleep").unwrap();
        let children = child_processes(std::process::id()).unwrap();
        for child in [&first, &second] {
            let found = children.iter().find(|found| found.pid == child.id());
            assert_eq!(found.map(|found| &found.executable), Some(&program));
        }
        first.kill().unwrap();
        first.wait().unwrap();
        let children = child_processes(std::process::id()).unwrap();
        assert!(!children.iter().any(|found| found.pid == first.id()));
        assert!(children.iter().any(|found| found.pid == second.id()));
        second.kill().unwrap();
        second.wait().unwrap();
    }

    #[cfg_attr(target_os = "linux", ignore = "macOS only: its `top` runs as root")]
    #[test]
    fn a_child_that_may_not_be_looked_at_hides_no_other() {
        let mut as_root = Command::new("/usr/bin/top");
        as_root
            .args(["-l", "0", "-s", "3600"])
            .stdout(Stdio::null());
        let mut as_root = spawn_std_child(&mut as_root).unwrap();
        let mut plain = sleeper();
        let is_refused = ProcessIdentity::of(as_root.id()).is_err();
        let children = child_processes(std::process::id());
        for child in [&mut as_root, &mut plain] {
            child.kill().unwrap();
            child.wait().unwrap();
        }
        assert!(is_refused, "top runs as root");
        assert!(
            children
                .unwrap()
                .iter()
                .any(|found| found.pid == plain.id())
        );
    }

    #[test]
    fn missing_processes_have_no_identity() {
        assert_eq!(ProcessIdentity::of(999_999_999).unwrap(), None);
    }

    #[test]
    fn terminates_a_recorded_process_but_not_an_impostor() {
        let mut child = sleeper();
        let recorded = ProcessIdentity::of(child.id()).unwrap().unwrap();

        let impostor = ProcessIdentity {
            start_time_us: recorded.start_time_us - 1,
            ..recorded.clone()
        };
        assert_eq!(
            terminate(&impostor, Duration::ZERO).unwrap(),
            Termination::NotOurs
        );

        let outcome = terminate(&recorded, Duration::from_secs(3));
        child.wait().unwrap();
        assert!(matches!(
            outcome.unwrap(),
            Termination::Terminated | Termination::Killed
        ));
        assert_eq!(
            terminate(&recorded, Duration::ZERO).unwrap(),
            Termination::AlreadyGone
        );
    }
}
