//! Keeping undeclared descriptors out of a child with one system call.
#![allow(unsafe_code)]

use super::{FIRST_UNDECLARED, mark_close_on_exec};

pub(super) struct Inventory {
    has_close_range: bool,
    /// One past the highest descriptor this process can have.
    limit: libc::c_int,
}

impl Inventory {
    pub(super) fn new() -> Self {
        Self {
            has_close_range: true,
            ..Self::without_list()
        }
    }

    /// Checks every slot up to the limit; slow when the limit is high.
    pub(super) fn without_list() -> Self {
        Self {
            has_close_range: false,
            // SAFETY: getdtablesize takes no arguments and only reads process limits.
            limit: unsafe { libc::getdtablesize() },
        }
    }

    /// Marks every descriptor from 3 up close-on-exec. Runs in the child after `fork`: only
    /// system calls, no allocation, no locks.
    pub(super) fn seal(&mut self) {
        // SAFETY: it takes three numbers and only changes the flags of this process's descriptors.
        let is_done = self.has_close_range
            && unsafe {
                libc::syscall(
                    libc::SYS_close_range,
                    FIRST_UNDECLARED,
                    libc::c_uint::MAX,
                    libc::CLOSE_RANGE_CLOEXEC,
                )
            } == 0;
        // Before Linux 5.11 there is no such call.
        if !is_done {
            (FIRST_UNDECLARED..self.limit).for_each(mark_close_on_exec);
        }
    }
}
