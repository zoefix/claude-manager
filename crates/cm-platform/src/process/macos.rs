//! Processes as macOS's `libproc` tells of them.
#![allow(unsafe_code)]

use std::ffi::OsString;
use std::io;
use std::mem::{self, MaybeUninit};
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;

/// `SZOMB` from `<sys/proc.h>`: exited but not yet reaped.
pub(crate) const ZOMBIE: u32 = 5;
/// More children than a daemon ever has: one helper per account plus a few tools.
const MAX_CHILDREN: usize = 4096;

/// The numbers of the children of `parent`, those not yet reaped included.
pub(crate) fn child_pids(parent: u32) -> io::Result<Vec<u32>> {
    let Ok(raw_parent) = libc::pid_t::try_from(parent) else {
        return Ok(Vec::new());
    };
    let mut pids: Vec<libc::pid_t> = vec![0; MAX_CHILDREN];
    let size = libc::c_int::try_from(pids.len() * mem::size_of::<libc::pid_t>())
        .map_err(io::Error::other)?;
    // SAFETY: the buffer is valid for `size` bytes and proc_listchildpids writes at most that
    // many; it returns how many pids it wrote.
    let count = unsafe { libc::proc_listchildpids(raw_parent, pids.as_mut_ptr().cast(), size) };
    let Ok(count) = usize::try_from(count) else {
        return Err(io::Error::last_os_error());
    };
    pids.truncate(count.min(MAX_CHILDREN));
    Ok(pids
        .into_iter()
        .filter_map(|pid| u32::try_from(pid).ok())
        .collect())
}

/// When a process started, in microseconds since the Unix epoch.
pub(crate) fn start_time_us(info: &libc::proc_bsdinfo) -> u64 {
    info.pbi_start_tvsec
        .saturating_mul(1_000_000)
        .saturating_add(info.pbi_start_tvusec)
}

pub(crate) fn bsd_info(pid: libc::c_int) -> io::Result<Option<libc::proc_bsdinfo>> {
    let size = mem::size_of::<libc::proc_bsdinfo>();
    let mut info = MaybeUninit::<libc::proc_bsdinfo>::zeroed();
    // SAFETY: the buffer is valid for `size` bytes and proc_pidinfo writes at most that many.
    let written = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            size as libc::c_int,
        )
    };
    if written <= 0 {
        let error = io::Error::last_os_error();
        return match error.raw_os_error() {
            Some(libc::ESRCH) | Some(0) => Ok(None),
            _ => Err(error),
        };
    }
    if written as usize != size {
        return Err(io::Error::other("proc_pidinfo returned a short record"));
    }
    // SAFETY: proc_pidinfo filled the whole record, and every bit pattern is a valid value.
    Ok(Some(unsafe { info.assume_init() }))
}

pub(super) fn executable_path(pid: libc::c_int) -> io::Result<Option<PathBuf>> {
    let mut buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer is valid for its full length, which is passed along.
    let len = unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
    if len <= 0 {
        let error = io::Error::last_os_error();
        return match error.raw_os_error() {
            Some(libc::ESRCH) | Some(0) => Ok(None),
            _ => Err(error),
        };
    }
    buffer.truncate(len as usize);
    Ok(Some(PathBuf::from(OsString::from_vec(buffer))))
}
