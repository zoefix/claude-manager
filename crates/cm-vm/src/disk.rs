//! Per-instance root disks: a copy-on-write clone of the base image, grown in place, and copied
//! to another place with a check that the copy holds the same.
//!
//! All functions block; call them from `spawn_blocking`.

mod contents;
mod files;
mod hold;
#[cfg(target_os = "macos")]
mod macos;
mod positional;
mod ranges;
mod reader;
#[cfg(test)]
mod samples;
mod target;
mod transfer;
#[cfg(windows)]
mod windows;

use std::fs::{File, OpenOptions};
use std::io;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::sys;

pub use contents::Contents;
pub use files::{clone_file, create_copy, open_uncached};
pub use hold::{DiskHold, hold_disk};
pub use reader::Step;
pub use transfer::{copy_contents, read_contents};

pub const DEFAULT_DISK_SIZE: u64 = 32 << 30;
const SECTOR_SIZE: u64 = 512;

#[derive(Debug, thiserror::Error)]
pub enum DiskError {
    #[error("{0} already exists")]
    AlreadyExists(PathBuf),
    #[error("disks only grow: {requested} bytes is smaller than the current {current}")]
    Shrink { requested: u64, current: u64 },
    #[error("disk size {0} is not a positive multiple of 512 bytes")]
    InvalidSize(u64),
    #[error("I/O error while {context}")]
    Io {
        context: &'static str,
        #[source]
        source: io::Error,
    },
}

fn io_error(context: &'static str) -> impl FnOnce(io::Error) -> DiskError {
    move |source| DiskError::Io { context, source }
}

/// How the base image was duplicated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloneMethod {
    /// APFS clone: instant, shares blocks until either side writes.
    CopyOnWrite,
    /// Byte copy that skips holes, for file systems without cloning.
    SparseCopy,
}

/// Creates a new, empty sparse disk and keeps its handle open for identity checks.
pub fn create_sparse_disk(destination: &Path, size: u64) -> Result<File, DiskError> {
    validate_size(size)?;
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options
        .open(destination)
        .map_err(io_error("creating the sparse disk"))?;
    #[cfg(windows)]
    crate::qemu::windows::mark_sparse(&file)
        .map_err(io_error("enabling sparse disk allocation"))?;
    file.set_len(size)
        .map_err(io_error("sizing the sparse disk"))?;
    file.sync_all()
        .map_err(io_error("flushing the sparse disk"))?;
    Ok(file)
}

/// Creates `destination` from `base` and grows it to `size` bytes.
/// The result only appears at `destination` once it is complete.
pub fn create_instance_disk(
    base: &Path,
    destination: &Path,
    size: u64,
) -> Result<CloneMethod, DiskError> {
    validate_size(size)?;
    if destination
        .try_exists()
        .map_err(io_error("checking the instance disk"))?
    {
        return Err(DiskError::AlreadyExists(destination.to_owned()));
    }
    let partial = partial_path(destination);
    remove_if_present(&partial)?;
    let method = match sys::clone_file(base, &partial) {
        Ok(()) => CloneMethod::CopyOnWrite,
        Err(error) if is_clone_unsupported(&error) => {
            sparse_copy(base, &partial).map_err(io_error("copying the base disk"))?;
            CloneMethod::SparseCopy
        }
        Err(error) => return Err(io_error("cloning the base disk")(error)),
    };
    let result = finish_disk(&partial, size).and_then(|()| {
        std::fs::rename(&partial, destination).map_err(io_error("installing the instance disk"))
    });
    if result.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    result.map(|()| method)
}

/// Bytes `file` takes on its volume: for a sparse disk, only the ranges written.
pub fn allocated_bytes(file: &File) -> io::Result<u64> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(file.metadata()?.blocks().saturating_mul(512))
    }
    #[cfg(windows)]
    crate::qemu::windows::allocated_bytes(file)
}

/// Whether [`create_instance_disk`] copies `base` into `folder` as a clone, which takes no room
/// until either side changes: on a Mac, within one volume. Elsewhere it copies the data.
pub fn clones_for_free(base: &Path, folder: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::MetadataExt;
        matches!(
            (std::fs::metadata(base), std::fs::metadata(folder)),
            (Ok(base), Ok(folder)) if base.dev() == folder.dev()
        )
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (base, folder);
        false
    }
}

/// Grows an existing disk to `size` bytes. The guest grows its file system on next boot.
pub fn grow_disk(path: &Path, size: u64) -> Result<(), DiskError> {
    validate_size(size)?;
    let file = OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(io_error("opening the instance disk"))?;
    resize(&file, size)
}

fn finish_disk(path: &Path, size: u64) -> Result<(), DiskError> {
    // The clone inherits the base image's read-only mode.
    #[cfg(unix)]
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        .map_err(io_error("setting disk permissions"))?;
    #[cfg(windows)]
    {
        let mut permissions = std::fs::metadata(path)
            .map_err(io_error("reading disk permissions"))?
            .permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        // Windows clears a DOS attribute; Unix uses mode 0600 above.
        permissions.set_readonly(false);
        std::fs::set_permissions(path, permissions)
            .map_err(io_error("setting disk permissions"))?;
    }
    let file = OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(io_error("opening the new disk"))?;
    resize(&file, size)
}

fn resize(file: &File, size: u64) -> Result<(), DiskError> {
    let current = file
        .metadata()
        .map_err(io_error("inspecting the disk"))?
        .len();
    if size < current {
        return Err(DiskError::Shrink {
            requested: size,
            current,
        });
    }
    if size > current {
        file.set_len(size).map_err(io_error("growing the disk"))?;
        file.sync_all().map_err(io_error("flushing the disk"))?;
    }
    Ok(())
}

fn validate_size(size: u64) -> Result<(), DiskError> {
    if size == 0 || !size.is_multiple_of(SECTOR_SIZE) {
        return Err(DiskError::InvalidSize(size));
    }
    Ok(())
}

fn partial_path(destination: &Path) -> PathBuf {
    let mut name = destination.file_name().unwrap_or_default().to_owned();
    name.push(".partial");
    destination.with_file_name(name)
}

fn remove_if_present(path: &Path) -> Result<(), DiskError> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            Err(io_error("removing a stale partial disk")(error))
        }
        _ => Ok(()),
    }
}

// Two of the numbers are one on Linux.
#[cfg_attr(target_os = "linux", allow(unreachable_patterns))]
pub(crate) fn is_clone_unsupported(error: &io::Error) -> bool {
    if error.kind() == io::ErrorKind::Unsupported {
        return true;
    }
    #[cfg(unix)]
    return matches!(
        error.raw_os_error(),
        Some(libc::ENOTSUP | libc::EXDEV | libc::EOPNOTSUPP)
    );
    #[cfg(not(unix))]
    false
}

/// Copies only the data of `source`, preserving holes.
pub(crate) fn sparse_copy(source: &Path, destination: &Path) -> io::Result<()> {
    let input = File::open(source)?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    // A copy of a seed holds a private key, so it is private from the first byte.
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let output = options.open(destination)?;
    transfer::copy_unchecked(&input, &output)
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::{FileExt, MetadataExt};

    use super::*;
    use crate::sparse::{self, SparseWriter};

    #[test]
    fn fresh_sparse_disk_is_private_zeroed_and_not_fully_allocated() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("empty.img");
        let file = create_sparse_disk(&path, 32 << 20).unwrap();
        let metadata = file.metadata().unwrap();
        assert_eq!(metadata.len(), 32 << 20);
        assert_eq!(metadata.mode() & 0o777, 0o600);
        assert!(metadata.blocks() * 512 < 1 << 20);
        let mut block = [1u8; 512];
        file.read_exact_at(&mut block, (32 << 20) - 512).unwrap();
        assert_eq!(block, [0u8; 512]);
    }

    #[test]
    fn fresh_sparse_disk_refuses_existing_paths_and_invalid_sizes() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("existing.img");
        std::fs::write(&path, b"preserve existing data").unwrap();
        assert!(create_sparse_disk(&path, 32 << 20).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"preserve existing data");
        let alias = directory.path().join("alias.img");
        std::os::unix::fs::symlink(&path, &alias).unwrap();
        assert!(create_sparse_disk(&alias, 32 << 20).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"preserve existing data");
        let invalid = directory.path().join("invalid.img");
        assert!(create_sparse_disk(&invalid, 513).is_err());
        assert!(!invalid.exists());
    }

    /// 96 MiB with data at both ends of a large hole, which APFS keeps.
    #[allow(clippy::unwrap_used)] // Fixed test image fixture.
    fn sparse_base(directory: &Path) -> (PathBuf, Vec<u8>) {
        let path = directory.join("base.raw");
        let mut content = vec![0u8; 96 << 20];
        content[0..4].copy_from_slice(b"EFI!");
        content[(64 << 20)..(64 << 20) + 3].copy_from_slice(b"mid");
        let mut writer =
            SparseWriter::new(File::create_new(&path).unwrap(), content.len() as u64).unwrap();
        for block in content.chunks(sparse::BLOCK_SIZE) {
            writer.write_block(block).unwrap();
        }
        writer.finish().unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).unwrap();
        (path, content)
    }

    #[test]
    fn clones_and_grows_an_instance_disk() {
        let directory = tempfile::tempdir().unwrap();
        let (base, content) = sparse_base(directory.path());
        let disk = directory.path().join("disk.img");

        create_instance_disk(&base, &disk, 128 << 20).unwrap();

        let metadata = std::fs::metadata(&disk).unwrap();
        assert_eq!(metadata.len(), 128 << 20);
        assert_eq!(metadata.mode() & 0o777, 0o600);
        let data = std::fs::read(&disk).unwrap();
        assert_eq!(&data[..content.len()], &content[..]);
        assert!(data[content.len()..].iter().all(|byte| *byte == 0));
        assert!(!partial_path(&disk).exists());
        assert_eq!(std::fs::read(&base).unwrap(), content);
    }

    #[test]
    fn refuses_to_overwrite_or_shrink() {
        let directory = tempfile::tempdir().unwrap();
        let (base, _) = sparse_base(directory.path());
        let disk = directory.path().join("disk.img");
        create_instance_disk(&base, &disk, 96 << 20).unwrap();

        assert!(matches!(
            create_instance_disk(&base, &disk, 96 << 20),
            Err(DiskError::AlreadyExists(_))
        ));
        assert!(matches!(
            grow_disk(&disk, 64 << 20),
            Err(DiskError::Shrink { .. })
        ));
        assert!(matches!(
            grow_disk(&disk, 1000),
            Err(DiskError::InvalidSize(1000))
        ));
        grow_disk(&disk, 160 << 20).unwrap();
        assert_eq!(std::fs::metadata(&disk).unwrap().len(), 160 << 20);
    }

    #[test]
    fn shrinking_below_the_base_leaves_nothing_behind() {
        let directory = tempfile::tempdir().unwrap();
        let (base, _) = sparse_base(directory.path());
        let disk = directory.path().join("disk.img");
        assert!(matches!(
            create_instance_disk(&base, &disk, 1 << 20),
            Err(DiskError::Shrink { .. })
        ));
        assert!(!disk.exists());
        assert!(!partial_path(&disk).exists());
    }

    #[test]
    fn sparse_copy_preserves_content_and_holes() {
        let directory = tempfile::tempdir().unwrap();
        let (base, content) = sparse_base(directory.path());
        let copy = directory.path().join("copy.raw");

        sparse_copy(&base, &copy).unwrap();

        assert_eq!(std::fs::read(&copy).unwrap(), content);
        let metadata = std::fs::metadata(&copy).unwrap();
        assert!(metadata.blocks() * 512 < 8 << 20);
    }

    #[test]
    fn allocated_bytes_count_only_written_ranges() {
        let directory = tempfile::tempdir().unwrap();
        let (base, _) = sparse_base(directory.path());
        let allocated = allocated_bytes(&File::open(&base).unwrap()).unwrap();
        assert!(allocated > 0);
        assert!(allocated < 8 << 20, "{allocated}");
    }

    #[test]
    fn clones_cost_nothing_only_within_one_mac_volume() {
        let directory = tempfile::tempdir().unwrap();
        let (base, _) = sparse_base(directory.path());
        assert_eq!(
            clones_for_free(&base, directory.path()),
            cfg!(target_os = "macos")
        );
        assert!(!clones_for_free(
            &directory.path().join("missing"),
            directory.path()
        ));
    }
}
