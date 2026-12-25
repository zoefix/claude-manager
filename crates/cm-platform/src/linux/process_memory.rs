//! How much memory this computer has and how much a process uses, from `/proc`.

use std::fs;
use std::io;

use crate::linux::processes::{status, status_field};

/// The installed memory in bytes.
pub fn physical_memory_bytes() -> io::Result<u64> {
    memory("MemTotal")
}

/// Memory this computer can hand out now without swapping anything.
pub fn available_memory_bytes() -> io::Result<u64> {
    memory("MemAvailable")
}

fn memory(name: &str) -> io::Result<u64> {
    bytes(&fs::read_to_string("/proc/meminfo")?, name)
        .ok_or_else(|| io::Error::other(format!("/proc/meminfo has no {name}")))
}

/// What only `pid` keeps in memory or swapped out, the nearest to macOS's physical footprint;
/// `None` once the process is gone.
pub fn process_footprint(pid: u32) -> io::Result<Option<u64>> {
    let pid = libc::pid_t::try_from(pid)
        .ok()
        .filter(|pid| *pid > 0)
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let is_zombie = |status: &str| {
        status_field(status, "State").is_some_and(|state| state.starts_with(['Z', 'X']))
    };
    Ok(status(pid)?
        .filter(|status| !is_zombie(status))
        .map(|status| {
            ["RssAnon", "RssShmem", "VmSwap"]
                .iter()
                .filter_map(|name| bytes(&status, name))
                .sum()
        }))
}

fn bytes(text: &str, name: &str) -> Option<u64> {
    let kibibytes = status_field(text, name)?.strip_suffix("kB")?;
    kibibytes.trim().parse::<u64>().ok()?.checked_mul(1024)
}

#[cfg(test)]
#[path = "../process_memory/tests.rs"]
mod tests;
