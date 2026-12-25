//! How many files this computer has open against the most it allows at once, and which of this
//! user's programs hold the most, from `/proc`.

use std::fs;
use std::io;

use crate::linux::processes::pids;
use crate::process::{ZOMBIE, bsd_info};

/// The open files of every program on this computer, and the most it allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenFileCount {
    pub open: u64,
    pub limit: u64,
}

/// One program and how many files it has open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenFileHolder {
    pub pid: u32,
    /// The name the kernel keeps for it (at most 15 bytes), never its path.
    pub name: String,
    pub open: u64,
}

pub fn open_file_count() -> io::Result<OpenFileCount> {
    let text = fs::read_to_string("/proc/sys/fs/file-nr")?;
    let counts: Vec<u64> = text
        .split_whitespace()
        .filter_map(|count| count.parse().ok())
        .collect();
    let [allocated, unused, limit] = counts[..] else {
        return Err(io::Error::other("file-nr does not hold three counts"));
    };
    Ok(OpenFileCount {
        open: allocated.saturating_sub(unused),
        limit,
    })
}

/// This user's `count` programs with the most open files, the most first.
pub fn open_file_holders(count: usize) -> io::Result<Vec<OpenFileHolder>> {
    let user = nix::unistd::geteuid().as_raw();
    let mut holders: Vec<OpenFileHolder> = pids()?
        .into_iter()
        .filter_map(|pid| holder(pid, user))
        .collect();
    holders.sort_by_key(|holder| (std::cmp::Reverse(holder.open), holder.pid));
    holders.truncate(count);
    Ok(holders)
}

/// `None` for a process that is gone, belongs to someone else, or cannot be looked into.
fn holder(pid: libc::pid_t, user: u32) -> Option<OpenFileHolder> {
    let info = bsd_info(pid).ok().flatten()?;
    if info.pbi_uid != user || info.pbi_status == ZOMBIE {
        return None;
    }
    let open = fs::read_dir(format!("/proc/{pid}/fd")).ok()?.count();
    let name = fs::read(format!("/proc/{pid}/comm")).ok()?;
    Some(OpenFileHolder {
        pid: u32::try_from(pid).ok()?,
        name: String::from_utf8_lossy(name.trim_ascii_end()).replace(char::is_control, "?"),
        open: u64::try_from(open).ok().filter(|open| *open > 0)?,
    })
}

#[cfg(test)]
#[path = "../open_files/tests.rs"]
mod tests;
