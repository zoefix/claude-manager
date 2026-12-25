//! How much memory this Mac has and how much a process uses, for the limits the daemon keeps on
//! the programs it starts.
#![allow(unsafe_code)]

use std::io;
use std::mem::{self, MaybeUninit};
use std::ptr;

/// The installed memory in bytes (`hw.memsize`).
pub fn physical_memory_bytes() -> io::Result<u64> {
    let mut value: u64 = 0;
    let mut len = mem::size_of::<u64>();
    // SAFETY: the name is NUL-terminated, `value` is valid for writes of `len` bytes, and no new
    // value is passed.
    let result = unsafe {
        libc::sysctlbyname(
            c"hw.memsize".as_ptr(),
            (&raw mut value).cast(),
            &mut len,
            ptr::null_mut(),
            0,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    if len != mem::size_of::<u64>() || value == 0 {
        return Err(io::Error::other("hw.memsize is not a byte count"));
    }
    Ok(value)
}

/// Memory this Mac can hand out now without compressing or swapping anything: free pages,
/// file-backed pages it can drop, and purgeable pages. Like Linux's `MemAvailable`, it leaves
/// out memory programs hold, which macOS frees only by compressing or swapping it.
pub fn available_memory_bytes() -> io::Result<u64> {
    let pages = [
        c"vm.page_free_count",
        c"vm.page_pageable_external_count",
        c"vm.page_purgeable_count",
    ]
    .into_iter()
    .map(sysctl_count)
    .try_fold(0u64, |sum, count| {
        count.map(|count| sum.saturating_add(count))
    })?;
    let page = sysctl_count(c"hw.pagesize")?;
    Ok(pages.saturating_mul(page).min(physical_memory_bytes()?))
}

/// A count `sysctl` gives as 32 or 64 bits.
fn sysctl_count(name: &std::ffi::CStr) -> io::Result<u64> {
    let mut value = [0u8; 8];
    let mut len = value.len();
    // SAFETY: the name is NUL-terminated, `value` is valid for writes of `len` bytes, and no new
    // value is passed.
    let result = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            (&raw mut value).cast(),
            &mut len,
            ptr::null_mut(),
            0,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    match len {
        4 => Ok(u32::from_ne_bytes([value[0], value[1], value[2], value[3]]).into()),
        8 => Ok(u64::from_ne_bytes(value)),
        _ => Err(io::Error::other(format!(
            "{} is not a count",
            name.to_string_lossy()
        ))),
    }
}

/// The physical footprint of `pid`, the figure Activity Monitor shows as its memory; `None` once
/// the process is gone.
pub fn process_footprint(pid: u32) -> io::Result<Option<u64>> {
    let pid = libc::pid_t::try_from(pid)
        .ok()
        .filter(|pid| *pid > 0)
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let mut usage = MaybeUninit::<libc::rusage_info_v4>::zeroed();
    // SAFETY: `usage` is valid for writes of one `rusage_info_v4`, the record the V4 flavor fills.
    let result =
        unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V4, usage.as_mut_ptr().cast()) };
    if result != 0 {
        let error = io::Error::last_os_error();
        return match error.raw_os_error() {
            Some(libc::ESRCH) => Ok(None),
            _ => Err(error),
        };
    }
    // SAFETY: the record started zeroed and the call filled it in; every bit pattern is valid.
    Ok(Some(unsafe { usage.assume_init() }.ri_phys_footprint))
}

#[cfg(test)]
mod tests;
