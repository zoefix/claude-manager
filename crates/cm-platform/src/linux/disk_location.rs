//! Linux's part, for the tests: any of this computer's own disks will do.

use std::fs::{self, File, Permissions};
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use nix::fcntl::{AT_FDCWD, OFlag, OpenHow, ResolveFlag, openat2};
use nix::unistd::{AccessFlags, access, geteuid};

use super::{DiskFolderRefusal, not_writable};
use crate::folder::{classify, kernel_path};
use crate::linux::volumes::volume_at;
pub(super) use crate::linux::volumes::{Volume as Disk, volume_of as volume};
use crate::overrides::program_path;

/// The longest location in bytes; an account's folder and files go below.
const MAX_LOCATION: usize = 900;
/// File systems of other computers.
const NETWORK: [&str; 5] = ["nfs", "nfs4", "cifs", "smb3", "9p"];

/// Finds the volume an open folder is on; tests put another in its place.
pub(super) type Volumes<'a> = &'a dyn Fn(&File) -> io::Result<Disk>;

/// A chosen folder on a disk that can hold accounts' disks.
pub(super) struct Folder {
    /// As the system spells it.
    pub path: PathBuf,
    pub disk: Disk,
}

/// The disk `folder` is on, which may be any.
pub(super) fn disk(folder: &Path) -> io::Result<Disk> {
    if !folder.is_absolute() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    volume_at(folder)
}

pub(super) fn open(chosen: &Path, volumes: Volumes<'_>) -> Result<Folder, DiskFolderRefusal> {
    let path = chosen.to_owned();
    if !chosen.is_absolute() {
        return Err(DiskFolderRefusal::NotLocalPath { path });
    }
    let is_plain = |text: &str| !text.chars().any(char::is_control);
    if !chosen.to_str().is_some_and(is_plain) {
        return Err(DiskFolderRefusal::UnusableName { path });
    }
    let refuse = |error| refused(chosen, error);
    let folder = open_folder(chosen).map_err(refuse)?;
    let disk = volumes(&folder).map_err(refuse)?;
    let mount_point = disk.mount_point.clone();
    if NETWORK.contains(&disk.file_system.as_str()) {
        return Err(DiskFolderRefusal::Network { path: mount_point });
    }
    if disk.is_read_only {
        return Err(DiskFolderRefusal::ReadOnly { path: mount_point });
    }
    let path = kernel_path(&folder).map_err(refuse)?;
    Ok(Folder { path, disk })
}

/// Opens the folder at `path`, unless a link is anywhere along it.
pub(super) fn open_folder(path: &Path) -> io::Result<File> {
    let how = OpenHow::new()
        .flags(OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_CLOEXEC)
        .resolve(ResolveFlag::RESOLVE_NO_SYMLINKS);
    Ok(openat2(AT_FDCWD, path, how)?.into())
}

/// Fails unless the file or folder is this user's.
pub(super) fn check_owner(file: &File) -> io::Result<()> {
    if file.metadata()?.uid() == geteuid().as_raw() {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "it belongs to another user",
        ))
    }
}

/// Refuses a location whose files would have longer paths than the system takes.
pub(super) fn check_path(root: &Path) -> Result<(), DiskFolderRefusal> {
    if root.as_os_str().len() <= MAX_LOCATION {
        Ok(())
    } else {
        Err(DiskFolderRefusal::PathTooLong {
            path: root.to_owned(),
        })
    }
}

/// Whether a folder can be made in `folder`.
pub(super) fn check_writable(folder: &Path) -> Result<(), DiskFolderRefusal> {
    access(folder, AccessFlags::W_OK | AccessFlags::X_OK)
        .map_err(|error| not_writable(refused(folder, error.into())))
}

pub(super) fn refused(path: &Path, error: io::Error) -> DiskFolderRefusal {
    let at = path.to_owned();
    match error.raw_os_error() {
        Some(libc::ELOOP) => DiskFolderRefusal::Link {
            path: first_link(path).unwrap_or(at),
        },
        Some(libc::ENAMETOOLONG) => DiskFolderRefusal::PathTooLong { path: at },
        Some(libc::EROFS) => DiskFolderRefusal::ReadOnly { path: at },
        _ => classify(path, error).into(),
    }
}

fn first_link(path: &Path) -> Option<PathBuf> {
    let mut above: Vec<&Path> = path.ancestors().collect();
    above.reverse();
    let is_link = |at: &&Path| fs::symlink_metadata(at).is_ok_and(|found| found.is_symlink());
    above.into_iter().find(is_link).map(Path::to_owned)
}

/// Closes a location to everyone but its owner.
pub(super) fn protect(root: &Path) -> io::Result<()> {
    let folder = open_folder(root)?;
    check_owner(&folder)?;
    folder.set_permissions(Permissions::from_mode(0o700))
}

/// Whether a disk can be unplugged, and whether it is encrypted: nothing here asks.
pub(super) fn notices(_disk: &Disk) -> (bool, Option<bool>) {
    (false, None)
}

/// Whether other people who use this computer can read a disk past its folders' permissions.
pub(super) fn is_open_to_others(_disk: &Disk, _is_external: bool) -> bool {
    false
}

/// The folder this program is in.
pub(super) fn program_folders() -> Vec<PathBuf> {
    let program = program_path();
    let folder = program.as_deref().and_then(Path::parent);
    folder.map(Path::to_owned).into_iter().collect()
}
