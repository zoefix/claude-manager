//! How many files the whole Mac has open against the most it allows at once (`kern.num_files`,
//! `kern.maxfiles`), and which of this user's programs hold the most. Only reads: it asks for
//! no privileges, and a program it may not look into is left out.
#![allow(unsafe_code)]

use std::ffi::CStr;
use std::io;
use std::mem::size_of;
use std::ptr;

/// The open files of every program on this Mac, and the most it allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenFileCount {
    pub open: u64,
    pub limit: u64,
}

/// One program and how many files it has open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenFileHolder {
    pub pid: u32,
    /// The name the kernel keeps for it (at most 32 bytes), never its path.
    pub name: String,
    pub open: u64,
}

/// `PROC_UID_ONLY` from `<sys/proc_info.h>`: the processes whose effective user is the one given.
const PROC_UID_ONLY: u32 = 4;
/// Room for processes that start between sizing the list and reading it.
const PID_HEADROOM: usize = 64;
/// More processes than one user ever runs.
const MAX_PIDS: usize = 1 << 16;
/// Room for descriptors opened between sizing a list and reading it.
const FD_HEADROOM: usize = 32;
const EMPTY_FD: libc::proc_fdinfo = libc::proc_fdinfo {
    proc_fd: 0,
    proc_fdtype: 0,
};

/// The whole Mac's open files and its limit, by `sysctl`.
pub fn open_file_count() -> io::Result<OpenFileCount> {
    let open = sysctl_count(c"kern.num_files")?;
    let limit = sysctl_count(c"kern.maxfiles")?;
    if limit == 0 {
        return Err(io::Error::other("kern.maxfiles is zero"));
    }
    Ok(OpenFileCount { open, limit })
}

/// This user's `count` programs with the most open files, the most first.
pub fn open_file_holders(count: usize) -> io::Result<Vec<OpenFileHolder>> {
    // SAFETY: geteuid takes no arguments and cannot fail.
    let user = unsafe { libc::geteuid() };
    let mut descriptors = Vec::new();
    let mut holders: Vec<OpenFileHolder> = user_pids(user)?
        .into_iter()
        .filter_map(|pid| holder(pid, user, &mut descriptors))
        .collect();
    holders.sort_by(|first, second| {
        second
            .open
            .cmp(&first.open)
            .then_with(|| first.pid.cmp(&second.pid))
    });
    holders.truncate(count);
    Ok(holders)
}

/// `None` for a process that is gone, belongs to someone else, or cannot be looked into.
fn holder(
    pid: libc::pid_t,
    user: libc::uid_t,
    descriptors: &mut Vec<libc::proc_fdinfo>,
) -> Option<OpenFileHolder> {
    let info = crate::process::bsd_info(pid).ok().flatten()?;
    if info.pbi_uid != user || info.pbi_status == crate::process::ZOMBIE {
        return None;
    }
    let open = open_descriptors(pid, descriptors)?;
    let full = name(&info.pbi_name);
    Some(OpenFileHolder {
        pid: u32::try_from(pid).ok()?,
        name: if full.is_empty() {
            name(&info.pbi_comm)
        } else {
            full
        },
        open,
    })
}

/// The NUL-terminated name, with anything that would break a log line replaced.
fn name(chars: &[libc::c_char]) -> String {
    let bytes: Vec<u8> = chars
        .iter()
        .take_while(|char| **char != 0)
        .map(|char| *char as u8)
        .collect();
    String::from_utf8_lossy(&bytes)
        .chars()
        .map(|char| if char.is_control() { '?' } else { char })
        .collect()
}

fn user_pids(user: libc::uid_t) -> io::Result<Vec<libc::pid_t>> {
    // SAFETY: a null buffer of size 0 only asks for the size the list needs now.
    let needed = unsafe { libc::proc_listpids(PROC_UID_ONLY, user, ptr::null_mut(), 0) };
    let needed = usize::try_from(needed)
        .ok()
        .filter(|needed| *needed > 0)
        .ok_or_else(io::Error::last_os_error)?;
    let capacity = (needed / size_of::<libc::pid_t>() + PID_HEADROOM).min(MAX_PIDS);
    let mut pids: Vec<libc::pid_t> = vec![0; capacity];
    let size =
        libc::c_int::try_from(capacity * size_of::<libc::pid_t>()).map_err(io::Error::other)?;
    // SAFETY: the buffer is valid for `size` bytes, and proc_listpids writes at most that many;
    // it returns how many bytes it wrote.
    let written =
        unsafe { libc::proc_listpids(PROC_UID_ONLY, user, pids.as_mut_ptr().cast(), size) };
    let written = usize::try_from(written)
        .ok()
        .filter(|written| *written > 0)
        .ok_or_else(io::Error::last_os_error)?;
    pids.truncate((written / size_of::<libc::pid_t>()).min(capacity));
    pids.retain(|pid| *pid > 0);
    Ok(pids)
}

/// How many descriptors `pid` has open; `None` when it cannot be read or has none.
fn open_descriptors(pid: libc::pid_t, entries: &mut Vec<libc::proc_fdinfo>) -> Option<u64> {
    // SAFETY: a null buffer of size 0 only asks for the size the list needs now.
    let needed = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, ptr::null_mut(), 0) };
    let needed = usize::try_from(needed).ok().filter(|needed| *needed > 0)?;
    let slots = needed / size_of::<libc::proc_fdinfo>() + FD_HEADROOM;
    entries.clear();
    entries.resize(slots, EMPTY_FD);
    let size = libc::c_int::try_from(slots * size_of::<libc::proc_fdinfo>()).ok()?;
    // SAFETY: the buffer is valid for `size` bytes, and proc_pidinfo writes at most that many;
    // it returns how many bytes it wrote.
    let written = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDLISTFDS,
            0,
            entries.as_mut_ptr().cast(),
            size,
        )
    };
    let written = usize::try_from(written)
        .ok()
        .filter(|written| *written > 0)?;
    u64::try_from(written / size_of::<libc::proc_fdinfo>()).ok()
}

/// A count the kernel keeps as an `int` (or, on some releases, a 64-bit value).
fn sysctl_count(name: &CStr) -> io::Result<u64> {
    let mut value = [0u8; 8];
    let mut len = value.len();
    // SAFETY: the name is NUL-terminated, `value` is valid for writes of `len` bytes, and no new
    // value is passed.
    let result = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            value.as_mut_ptr().cast(),
            &mut len,
            ptr::null_mut(),
            0,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    let count = match len {
        4 => i64::from(i32::from_ne_bytes([value[0], value[1], value[2], value[3]])),
        8 => i64::from_ne_bytes(value),
        _ => return Err(io::Error::other("the count has an unexpected size")),
    };
    u64::try_from(count).map_err(|_| io::Error::other("the count is negative"))
}

#[cfg(test)]
mod tests;
