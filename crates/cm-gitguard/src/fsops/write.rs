//! Writing beside a file and renaming into place, and moving things out of the way.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use nix::errno::Errno;
#[cfg(target_os = "macos")]
use nix::fcntl::openat;
use nix::fcntl::{AtFlags, OFlag, renameat};
use nix::sys::stat::{Mode, fchmod, fstatat};
use nix::unistd::{UnlinkatFlags, linkat, symlinkat, unlinkat};

#[cfg(target_os = "linux")]
use super::openat;
use super::{
    Contents, Kind, Meta, TEMP_PREFIX, is_missing, no_links, open_dir, open_parent, read_at, split,
};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Permission bits only: no set-user-id, set-group-id, or sticky bit survives a rewrite.
fn permissions(mode: u32) -> Mode {
    Mode::from_bits_truncate(libc::mode_t::try_from(mode & 0o777).unwrap_or(0o600))
}

fn temp_name() -> OsString {
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.subsec_nanos());
    OsString::from(format!(
        "{TEMP_PREFIX}{}-{count}-{nanos:x}",
        std::process::id()
    ))
}

/// Writes a finished temporary copy beside `name` and returns its name.
fn write_temp(dir: &OwnedFd, contents: &[u8], mode: u32) -> io::Result<OsString> {
    let temp = temp_name();
    let flags = OFlag::O_WRONLY | OFlag::O_CREAT | OFlag::O_EXCL | no_links();
    let fd = openat(
        dir,
        temp.as_os_str(),
        flags,
        Mode::from_bits_truncate(0o600),
    )?;
    let mut file = File::from(fd);
    let written = file
        .write_all(contents)
        .and_then(|()| Ok(fchmod(&file, permissions(mode))?))
        .and_then(|()| file.sync_all());
    if let Err(error) = written {
        let _ = unlinkat(dir, temp.as_os_str(), UnlinkatFlags::NoRemoveDir);
        return Err(error);
    }
    Ok(temp)
}

/// Replaces `path` (whatever is there, including a link) with a regular file.
pub(crate) fn replace(path: &Path, contents: &[u8], mode: u32) -> io::Result<()> {
    let (parent, name) = split(path)?;
    let dir = open_dir(parent)?;
    let temp = write_temp(&dir, contents, mode)?;
    if let Err(error) = renameat(&dir, temp.as_os_str(), &dir, name) {
        let _ = unlinkat(&dir, temp.as_os_str(), UnlinkatFlags::NoRemoveDir);
        return Err(error.into());
    }
    Ok(())
}

/// Creates a regular file at `path` only if nothing is there; `false` if something is.
pub(crate) fn place(path: &Path, contents: &[u8], mode: u32) -> io::Result<bool> {
    let (parent, name) = split(path)?;
    let dir = open_dir(parent)?;
    let temp = write_temp(&dir, contents, mode)?;
    let linked = linkat(&dir, temp.as_os_str(), &dir, name, AtFlags::empty());
    let _ = unlinkat(&dir, temp.as_os_str(), UnlinkatFlags::NoRemoveDir);
    match linked {
        Ok(()) => Ok(true),
        Err(Errno::EEXIST) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

/// Creates a symbolic link at `path` only if nothing is there; `false` if something is.
pub(crate) fn place_link(path: &Path, target: &[u8]) -> io::Result<bool> {
    let (parent, name) = split(path)?;
    let dir = open_dir(parent)?;
    match symlinkat(OsStr::from_bytes(target), &dir, name) {
        Ok(()) => Ok(true),
        Err(Errno::EEXIST) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

/// Moves what is at `path` out of the way and returns it: a file's bytes (up to `limit`) or
/// a link's target. Renaming first means whatever was there at that instant is what gets
/// taken, even if it keeps changing. Folders and special files are left in place.
pub(crate) fn take(path: &Path, limit: u64) -> io::Result<Contents> {
    let Some((dir, name)) = open_parent(path)? else {
        return Ok(Contents::Missing);
    };
    if let Some(meta) = match fstatat(&dir, name, AtFlags::AT_SYMLINK_NOFOLLOW) {
        Ok(stat) => Some(Meta::of(&stat)),
        Err(error) if is_missing(error) => return Ok(Contents::Missing),
        Err(error) => return Err(error.into()),
    } && matches!(meta.kind, Kind::Directory | Kind::Other)
    {
        return Ok(Contents::Other(meta));
    }
    let staged = temp_name();
    match renameat(&dir, name, &dir, staged.as_os_str()) {
        Ok(()) => {}
        Err(error) if is_missing(error) => return Ok(Contents::Missing),
        Err(error) => return Err(error.into()),
    }
    let contents = read_at(&dir, staged.as_os_str(), limit)?;
    match contents {
        Contents::Other(meta) => {
            // It turned into a folder in the meantime: put it back where it was.
            if let Err(error) = renameat(&dir, staged.as_os_str(), &dir, name) {
                tracing::warn!(error = %error, "could not put back an entry that changed while being moved");
            }
            Ok(Contents::Other(meta))
        }
        taken => {
            unlinkat(&dir, staged.as_os_str(), UnlinkatFlags::NoRemoveDir)?;
            Ok(taken)
        }
    }
}
