//! File operations on folders that a VM can change underneath us. Nothing here follows a
//! symbolic link anywhere in a path, opening a FIFO never blocks, and files are replaced by
//! renaming a finished copy over them.

#[cfg(target_os = "linux")]
use super::linux::{open, openat};
use super::{Contents, Kind, Meta, TEMP_PREFIX};
use crate::paths;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use nix::dir::{Dir, Type};
use nix::errno::Errno;
use nix::fcntl::{AtFlags, OFlag, readlinkat};
#[cfg(target_os = "macos")]
use nix::fcntl::{open, openat};
use nix::sys::stat::{FileStat, Mode, SFlag, fstat, fstatat, lstat};

impl Meta {
    pub(super) fn of(stat: &FileStat) -> Self {
        let format = SFlag::from_bits_truncate(stat.st_mode & SFlag::S_IFMT.bits());
        let kind = match format {
            SFlag::S_IFREG => Kind::File,
            SFlag::S_IFDIR => Kind::Directory,
            SFlag::S_IFLNK => Kind::Symlink,
            _ => Kind::Other,
        };
        Self {
            kind,
            mode: u32::from(stat.st_mode) & 0o7777,
            size: u64::try_from(stat.st_size).unwrap_or(0),
            changed: system_time(stat.st_ctime, stat.st_ctime_nsec),
        }
    }
}

fn system_time(seconds: i64, nanoseconds: i64) -> SystemTime {
    let nanoseconds = u32::try_from(nanoseconds.clamp(0, 999_999_999)).unwrap_or(0);
    match u64::try_from(seconds) {
        Ok(seconds) => UNIX_EPOCH + Duration::new(seconds, nanoseconds),
        Err(_) => UNIX_EPOCH,
    }
}

/// No link anywhere in the path, the last part included. (macOS refuses `O_NOFOLLOW`
/// together with this, which covers it.)
#[cfg(target_os = "macos")]
pub(super) fn no_links() -> OFlag {
    OFlag::from_bits_retain(libc::O_NOFOLLOW_ANY) | OFlag::O_CLOEXEC
}

/// [`open`] and [`openat`] follow none here.
#[cfg(target_os = "linux")]
pub(super) fn no_links() -> OFlag {
    OFlag::O_CLOEXEC
}

pub(super) fn is_missing(error: Errno) -> bool {
    matches!(error, Errno::ENOENT | Errno::ENOTDIR)
}

pub(super) fn split(path: &Path) -> io::Result<(&Path, &OsStr)> {
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => Ok((parent, name)),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the path has no parent folder",
        )),
    }
}

/// Opens a folder; fails with `ELOOP` when any part of the path is a link.
pub(crate) fn open_dir(path: &Path) -> io::Result<OwnedFd> {
    Ok(open(
        path,
        OFlag::O_RDONLY | OFlag::O_DIRECTORY | no_links(),
        Mode::empty(),
    )?)
}

/// The parent folder, or `None` when it does not exist.
pub(super) fn open_parent(path: &Path) -> io::Result<Option<(OwnedFd, &OsStr)>> {
    let (parent, name) = split(path)?;
    match open_dir(parent) {
        Ok(dir) => Ok(Some((dir, name))),
        Err(error)
            if error
                .raw_os_error()
                .is_some_and(|code| is_missing(Errno::from_raw(code))) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

/// What is at `path`, without following a link there.
pub(crate) fn inspect(path: &Path) -> io::Result<Option<Meta>> {
    let Some((dir, name)) = open_parent(path)? else {
        return Ok(None);
    };
    match fstatat(&dir, name, AtFlags::AT_SYMLINK_NOFOLLOW) {
        Ok(stat) => Ok(Some(Meta::of(&stat))),
        Err(error) if is_missing(error) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Reads what is at `path`: a file's bytes (at most `limit`) or where a link points.
pub(crate) fn read(path: &Path, limit: u64) -> io::Result<Contents> {
    let Some((dir, name)) = open_parent(path)? else {
        return Ok(Contents::Missing);
    };
    read_at(&dir, name, limit)
}

pub(super) fn read_at(dir: &OwnedFd, name: &OsStr, limit: u64) -> io::Result<Contents> {
    let meta = match fstatat(dir, name, AtFlags::AT_SYMLINK_NOFOLLOW) {
        Ok(stat) => Meta::of(&stat),
        Err(error) if is_missing(error) => return Ok(Contents::Missing),
        Err(error) => return Err(error.into()),
    };
    match meta.kind {
        Kind::Symlink => match readlinkat(dir, name) {
            Ok(target) => Ok(Contents::Link {
                target: target.as_bytes().to_vec(),
                meta,
            }),
            Err(error) if is_missing(error) => Ok(Contents::Missing),
            Err(error) => Err(error.into()),
        },
        Kind::File => {
            let flags = OFlag::O_RDONLY | OFlag::O_NONBLOCK | no_links();
            let fd = match openat(dir, name, flags, Mode::empty()) {
                Ok(fd) => fd,
                Err(error) if is_missing(error) => return Ok(Contents::Missing),
                // Swapped for a link since the check; that change brings its own event.
                Err(Errno::ELOOP) => return Ok(Contents::Other(meta)),
                Err(error) => return Err(error.into()),
            };
            let meta = Meta::of(&fstat(&fd)?);
            if meta.kind != Kind::File {
                return Ok(Contents::Other(meta));
            }
            if meta.size > limit {
                return Ok(Contents::TooLarge(meta));
            }
            let mut bytes = Vec::new();
            File::from(fd).take(limit + 1).read_to_end(&mut bytes)?;
            if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit {
                return Ok(Contents::TooLarge(meta));
            }
            Ok(Contents::File { bytes, meta })
        }
        Kind::Directory | Kind::Other => Ok(Contents::Other(meta)),
    }
}

/// Entries of a folder with their kinds; `None` when it does not exist (or is a link).
pub(crate) fn list(path: &Path) -> io::Result<Option<Vec<(OsString, Kind)>>> {
    let fd = match open_dir(path) {
        Ok(fd) => fd,
        Err(error)
            if error.raw_os_error().is_some_and(|code| {
                let error = Errno::from_raw(code);
                is_missing(error) || error == Errno::ELOOP
            }) =>
        {
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    let mut dir = Dir::from_fd(fd)?;
    let mut entries = Vec::new();
    for entry in dir.iter() {
        let entry = entry?;
        let name = OsStr::from_bytes(entry.file_name().to_bytes());
        if name == "." || name == ".." {
            continue;
        }
        let kind = match entry.file_type() {
            Some(Type::File) => Kind::File,
            Some(Type::Directory) => Kind::Directory,
            Some(Type::Symlink) => Kind::Symlink,
            Some(_) => Kind::Other,
            None => match lstat(&path.join(name)) {
                Ok(stat) => Meta::of(&stat).kind,
                Err(_) => Kind::Other,
            },
        };
        entries.push((name.to_owned(), kind));
    }
    Ok(Some(entries))
}

/// The latest change time of `path` and of the folders between it and `root`: moving a
/// folder into place changes the folder's time but not that of the files inside it.
pub(crate) fn last_change(path: &Path, root: &Path) -> io::Result<SystemTime> {
    let mut latest = UNIX_EPOCH;
    let mut current = Some(path);
    while let Some(here) = current {
        // As `paths::is_inside` compares: a path may name the root in another case.
        if paths::below(here, root).is_none_or(|parts| parts.is_empty()) {
            break;
        }
        match lstat(here) {
            Ok(stat) => latest = latest.max(Meta::of(&stat).changed),
            Err(error) if is_missing(error) => {}
            Err(error) => return Err(error.into()),
        }
        current = here.parent();
    }
    Ok(latest)
}

#[path = "write.rs"]
mod write;

pub(crate) use self::write::{place, place_link, replace, take};

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
