//! What a recorded process costs this computer right now.

use std::io;
use std::time::Duration;

use crate::linux::processes::cpu_time;
use crate::{ProcessIdentity, process_footprint};

/// One reading of a process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessUsage {
    /// User and system time it used since it started, on all its threads.
    pub cpu_time: Duration,
    /// Memory in bytes, as [`process_footprint`] counts it.
    pub memory: u64,
}

/// The reading of `identity`; `None` once it exited or its pid belongs to another program.
pub fn process_usage(identity: &ProcessIdentity) -> io::Result<Option<ProcessUsage>> {
    let Some(pid) = libc::pid_t::try_from(identity.pid)
        .ok()
        .filter(|pid| *pid > 0)
    else {
        return Ok(None);
    };
    let (Some(cpu_time), Some(memory)) = (cpu_time(pid)?, process_footprint(identity.pid)?) else {
        return Ok(None);
    };
    // Checked after reading: a pid that changed hands before the read fails here too.
    let is_same =
        ProcessIdentity::of(identity.pid)?.is_some_and(|current| current.is_same_process(identity));
    Ok(is_same.then_some(ProcessUsage { cpu_time, memory }))
}

#[cfg(test)]
#[path = "../process_usage/tests.rs"]
mod tests;
