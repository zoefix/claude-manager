//! Everything a child of this process started in turn, followed while it runs: also what moved to
//! a session or group of its own, which ending the child's group does not reach. Only what was
//! seen is signalled, and only while it is still the process seen (number and start time). On
//! Windows a child's job object covers this.
#![cfg_attr(target_os = "macos", allow(unsafe_code))]

#[cfg(target_os = "macos")]
use std::mem::size_of;

use nix::sys::signal::{Signal, kill, killpg};
use nix::unistd::{Pid, getpgrp, getsid};
use serde::{Deserialize, Serialize};

#[cfg(target_os = "linux")]
use crate::linux::processes::{group_pids, has_only_ended};
use crate::process::{ZOMBIE, bsd_info, child_pids, start_time_us};

/// `PROC_PGRP_ONLY` from `<sys/proc_info.h>`: the processes of the group given.
#[cfg(target_os = "macos")]
const PROC_PGRP_ONLY: u32 = 2;
/// Most processes followed; far more than one command runs at once.
const MAX_PROCESSES: usize = 512;
/// Most times it is all frozen and looked at again before it is killed.
const FREEZE_ROUNDS: usize = 8;
/// launchd, which takes over a process whose parent ended.
const LAUNCHD: u32 = 1;

/// A process as it can be told again later: its number alone is reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessMark {
    pub pid: u32,
    /// Microseconds since the Unix epoch.
    pub start_us: u64,
}

impl ProcessMark {
    /// The live process `pid`.
    pub fn of(pid: u32) -> Option<Self> {
        live(pid).map(|found| found.mark)
    }

    pub fn is_running(self) -> bool {
        Self::of(self.pid) == Some(self)
    }

    /// Whether it went on as a service of its own, as a daemon does: it is in the first group of
    /// a session begun after what started it (`setsid`, once or with a fork after it), and
    /// launchd took it over as its parent ended. Such as the agent or server a command starts
    /// once for all that come after it (`gpg-agent`, a `tmux` server, an SSH ControlMaster),
    /// which serves the person from then on. What a shell puts in the background stays in the
    /// shell's session, whatever becomes of its parent.
    pub fn is_service(self) -> bool {
        let Some(found) = live(self.pid).filter(|found| found.mark == self) else {
            return false;
        };
        let session = raw(self.pid).and_then(|pid| getsid(Some(pid)).ok());
        found.parent == LAUNCHD
            && session.is_some_and(|session| u32::try_from(session.as_raw()) == Ok(found.group))
            // Still the process looked at, and not another that took its number meanwhile.
            && self.is_running()
    }
}

struct Live {
    mark: ProcessMark,
    group: u32,
    parent: u32,
}

fn live(pid: u32) -> Option<Live> {
    let info = bsd_info(libc::c_int::try_from(pid).ok()?)
        .ok()
        .flatten()
        .filter(|info| info.pbi_status != ZOMBIE)?;
    Some(Live {
        mark: ProcessMark {
            pid,
            start_us: start_time_us(&info),
        },
        group: info.pbi_pgid,
        parent: info.pbi_ppid,
    })
}

#[derive(Debug, Default)]
pub struct ProcessTree {
    /// The child itself, when it leads a group of its own: what is in that group is its too.
    leader: Option<ProcessMark>,
    seen: Vec<ProcessMark>,
    /// What went on as a service of its own ([`ProcessMark::is_service`]) is let go.
    lets_services_go: bool,
}

impl ProcessTree {
    /// Follows `child`, a child of this process that has not been waited for.
    pub fn of(child: u32) -> Self {
        let found = live(child);
        let leader = found
            .as_ref()
            .filter(|found| found.group == child)
            .map(|found| found.mark);
        Self::noted(leader, found.map(|found| found.mark))
    }

    /// What was noted before as [`Self::leader`] and [`Self::marks`]. What ended since, or whose
    /// number another process took, is left out.
    pub fn noted(
        leader: Option<ProcessMark>,
        marks: impl IntoIterator<Item = ProcessMark>,
    ) -> Self {
        let mut tree = Self {
            leader,
            seen: Vec::new(),
            lets_services_go: false,
        };
        for mark in marks {
            tree.add(mark);
        }
        tree
    }

    /// Lets go of what went on as a service of its own ([`ProcessMark::is_service`]), now and at
    /// every look: it is not followed, counted or killed. For what runs on after its command,
    /// which must not end a service the person goes on using with it.
    pub fn letting_services_go(mut self) -> Self {
        self.lets_services_go = true;
        self.seen.retain(|mark| !mark.is_service());
        self
    }

    pub fn leader(&self) -> Option<ProcessMark> {
        self.leader
    }

    /// What was seen and still ran at the latest look.
    pub fn marks(&self) -> &[ProcessMark] {
        &self.seen
    }

    /// Looks again from everything seen that still runs, and in the leader's group while the
    /// leader runs; whether more was found.
    pub fn follow(&mut self) -> bool {
        let lets_services_go = self.lets_services_go;
        self.seen
            .retain(|mark| mark.is_running() && !(lets_services_go && mark.is_service()));
        let mut has_found = false;
        if let Some(leader) = self.leader.filter(|leader| leader.is_running()) {
            for pid in group_pids(leader.pid) {
                has_found |= ProcessMark::of(pid).is_some_and(|mark| self.add(mark));
            }
        }
        let mut next = 0;
        while let Some(parent) = self.seen.get(next).copied() {
            next += 1;
            for pid in child_pids(parent.pid).unwrap_or_default() {
                has_found |= ProcessMark::of(pid).is_some_and(|mark| self.add(mark));
            }
        }
        has_found
    }

    /// [`Self::follow`], and in the leader's group also once the leader ended. Only for a group
    /// looked at since it began: its number is another group's only after it was left empty.
    pub fn follow_in_group(&mut self) -> bool {
        let mut has_found = false;
        if let Some(leader) = self.leader {
            for pid in group_pids(leader.pid) {
                has_found |= ProcessMark::of(pid).is_some_and(|mark| self.add(mark));
            }
        }
        self.follow() || has_found
    }

    /// Kills all of it, and the leader's group. It is frozen first, so that nothing starts more
    /// past the last look.
    pub fn kill(&mut self) {
        let group = self.own_group();
        for _ in 0..FREEZE_ROUNDS {
            self.signal(group, Signal::SIGSTOP);
            if !self.follow() {
                break;
            }
        }
        self.signal(group, Signal::SIGKILL);
    }

    fn add(&mut self, mark: ProcessMark) -> bool {
        let is_new = self.seen.len() < MAX_PROCESSES
            && may_signal(mark.pid)
            && !self.seen.contains(&mark)
            && mark.is_running()
            && !(self.lets_services_go && mark.is_service());
        if is_new {
            self.seen.push(mark);
        }
        is_new
    }

    /// The leader's group, only while the leader or something seen is in it: otherwise its
    /// number may be another group's by now.
    fn own_group(&self) -> Option<u32> {
        let leader = self.leader?;
        let is_in_it = |mark: &ProcessMark| {
            live(mark.pid).is_some_and(|found| found.mark == *mark && found.group == leader.pid)
        };
        (is_in_it(&leader) || self.seen.iter().any(is_in_it))
            .then_some(leader.pid)
            .filter(|group| may_signal(*group))
    }

    fn signal(&self, group: Option<u32>, signal: Signal) {
        if let Some(group) = group.and_then(raw) {
            let _ = killpg(group, signal);
        }
        for mark in &self.seen {
            let Some(found) = live(mark.pid).filter(|found| found.mark == *mark) else {
                continue;
            };
            let Some(pid) = raw(mark.pid) else {
                continue;
            };
            // A group it leads goes with it.
            if found.group == mark.pid {
                let _ = killpg(pid, signal);
            }
            let _ = kill(pid, signal);
        }
    }
}

/// Whether anything still runs in the process group `group`.
pub fn group_exists(group: u32) -> bool {
    raw(group).is_some_and(|group| killpg(group, None).is_ok()) && !has_only_ended(group)
}

#[cfg(target_os = "macos")]
fn has_only_ended(_group: u32) -> bool {
    false
}

/// Never the system's first processes, this process or its group, whatever was noted.
fn may_signal(pid: u32) -> bool {
    pid > 1
        && pid != std::process::id()
        && u32::try_from(getpgrp().as_raw()).is_ok_and(|own| own != pid)
}

fn raw(pid: u32) -> Option<Pid> {
    i32::try_from(pid).ok().map(Pid::from_raw)
}

#[cfg(target_os = "macos")]
fn group_pids(group: u32) -> Vec<u32> {
    let mut pids: Vec<libc::pid_t> = vec![0; MAX_PROCESSES];
    let Ok(size) = libc::c_int::try_from(pids.len() * size_of::<libc::pid_t>()) else {
        return Vec::new();
    };
    // SAFETY: the buffer is valid for `size` bytes and proc_listpids writes at most that many;
    // it returns how many bytes it wrote.
    let written =
        unsafe { libc::proc_listpids(PROC_PGRP_ONLY, group, pids.as_mut_ptr().cast(), size) };
    let count = usize::try_from(written).unwrap_or(0) / size_of::<libc::pid_t>();
    pids.truncate(count);
    pids.into_iter()
        .filter_map(|pid| u32::try_from(pid).ok())
        .filter(|pid| *pid > 0)
        .collect()
}

#[cfg(test)]
#[path = "process_tree/tests.rs"]
mod tests;
