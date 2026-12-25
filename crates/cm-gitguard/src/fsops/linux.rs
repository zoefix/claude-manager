//! Opening with no link anywhere in the path, as `O_NOFOLLOW_ANY` does on macOS.

use std::ffi::OsStr;
use std::os::fd::{AsFd, OwnedFd};
use std::path::Path;

use nix::fcntl::{AT_FDCWD, OFlag, OpenHow, ResolveFlag, openat2};
use nix::sys::stat::Mode;

pub(super) fn open(path: &Path, flags: OFlag, mode: Mode) -> nix::Result<OwnedFd> {
    openat(AT_FDCWD, path.as_os_str(), flags, mode)
}

pub(super) fn openat(
    dir: impl AsFd,
    path: &OsStr,
    flags: OFlag,
    mode: Mode,
) -> nix::Result<OwnedFd> {
    let how = OpenHow::new().flags(flags).mode(mode);
    openat2(dir, path, how.resolve(ResolveFlag::RESOLVE_NO_SYMLINKS))
}
