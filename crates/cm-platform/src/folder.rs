//! What a folder path really refers to: its canonical spelling and its identity.
#![allow(unsafe_code)]

#[cfg(target_os = "macos")]
use std::ffi::OsString;
use std::fs::{File, Metadata};
use std::io;
use std::os::fd::AsRawFd;
#[cfg(target_os = "macos")]
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use cm_model::FolderIdentity;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderInfo {
    /// Absolute path with symbolic links resolved, spelled exactly as stored on disk.
    pub path: String,
    pub identity: FolderIdentity,
}

#[derive(Debug, Error)]
pub enum FolderError {
    #[error("{} does not exist", path.display())]
    Missing {
        path: PathBuf,
        /// The disk the path is on is not connected, rather than the folder gone from it.
        is_disk_missing: bool,
    },
    #[error("{} is not a folder", path.display())]
    NotADirectory { path: PathBuf },
    #[error("access to {} was denied ({})", path.display(), os_error_code(source))]
    AccessDenied {
        path: PathBuf,
        denial: Denial,
        #[source]
        source: io::Error,
    },
    #[error("{} is not valid UTF-8", path.display())]
    NotUtf8 { path: PathBuf },
    #[error("could not inspect {}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

/// Why the system kept this program out of a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Denial {
    /// `EPERM`: macOS refused this program whatever the folder's permissions say, as a privacy
    /// setting, security software or a passing refusal does.
    Refused,
    /// `EACCES`: the folder's own permissions keep this user out.
    NoPermission,
}

impl FolderError {
    /// The system's error behind the failure, when there was one.
    pub fn os_error(&self) -> Option<&io::Error> {
        match self {
            Self::AccessDenied { source, .. } | Self::Io { source, .. } => Some(source),
            Self::Missing { .. } | Self::NotADirectory { .. } | Self::NotUtf8 { .. } => None,
        }
    }
}

/// `error`'s name as the system's headers spell it, such as `EPERM`.
pub fn os_error_code(error: &io::Error) -> String {
    let Some(code) = error.raw_os_error() else {
        return format!("{:?}", error.kind());
    };
    match nix::errno::Errno::from_raw(code) {
        nix::errno::Errno::UnknownErrno => format!("errno {code}"),
        known => format!("{known:?}"),
    }
}

/// Opens `path` and describes what was opened. The canonical path and the identity both come
/// from the same open descriptor, so they always describe the same folder.
pub fn inspect_folder(path: &Path) -> Result<FolderInfo, FolderError> {
    let file = File::open(path).map_err(|error| classify(path, error))?;
    let metadata = file.metadata().map_err(|error| classify(path, error))?;
    if !metadata.is_dir() {
        return Err(FolderError::NotADirectory {
            path: path.to_owned(),
        });
    }
    let canonical = kernel_path(&file).map_err(|error| classify(path, error))?;
    let canonical = canonical
        .into_os_string()
        .into_string()
        .map_err(|raw| FolderError::NotUtf8 { path: raw.into() })?;
    Ok(FolderInfo {
        path: canonical,
        identity: identity(&metadata),
    })
}

pub(crate) fn classify(path: &Path, error: io::Error) -> FolderError {
    let path = path.to_owned();
    match error.kind() {
        io::ErrorKind::NotFound => FolderError::Missing {
            is_disk_missing: is_on_missing_volume(&path),
            path,
        },
        io::ErrorKind::NotADirectory => FolderError::NotADirectory { path },
        io::ErrorKind::PermissionDenied => FolderError::AccessDenied {
            path,
            denial: denial(&error),
            source: error,
        },
        _ => FolderError::Io {
            path,
            source: error,
        },
    }
}

fn denial(error: &io::Error) -> Denial {
    match error.raw_os_error() {
        Some(libc::EACCES) => Denial::NoPermission,
        _ => Denial::Refused,
    }
}

/// Where macOS mounts every disk but the startup disk.
const VOLUMES: &str = "/Volumes";

/// Whether `path` belongs on a disk besides the startup disk that is not connected.
pub(crate) fn is_on_missing_volume(path: &Path) -> bool {
    is_on_missing_disk(Path::new(VOLUMES), path)
}

/// Whether `path` lies under `volumes` on a disk that is not there: its mount point is gone, or
/// is a plain folder left on the disk `volumes` is on.
fn is_on_missing_disk(volumes: &Path, path: &Path) -> bool {
    let Ok(inside) = path.strip_prefix(volumes) else {
        return false;
    };
    let Some(Component::Normal(name)) = inside.components().next() else {
        return false;
    };
    match std::fs::symlink_metadata(volumes.join(name)) {
        Err(error) => error.kind() == io::ErrorKind::NotFound,
        Ok(mount) => {
            mount.is_dir()
                && std::fs::symlink_metadata(volumes)
                    .is_ok_and(|parent| parent.dev() == mount.dev())
        }
    }
}

fn identity(metadata: &Metadata) -> FolderIdentity {
    FolderIdentity {
        file_id: metadata.ino(),
        // Volumes without creation times are compared by inode alone.
        birth_ns: metadata.created().map_or(0, nanos_since_epoch),
    }
}

fn nanos_since_epoch(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_nanos()).unwrap_or(i64::MAX),
        Err(before) => i64::try_from(before.duration().as_nanos()).map_or(i64::MIN, |n| -n),
    }
}

/// The nearest folder at or above `path` that contains `.git`.
pub fn repository_root(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .find(|folder| folder.join(".git").exists())
        .map(Path::to_path_buf)
}

/// The path the kernel has for an open file (`F_GETPATH`).
#[cfg(target_os = "macos")]
pub(crate) fn kernel_path(file: &File) -> io::Result<PathBuf> {
    let mut buffer = vec![0u8; libc::MAXPATHLEN as usize];
    // SAFETY: F_GETPATH writes a NUL-terminated path of at most MAXPATHLEN bytes into the
    // buffer, which is that long and outlives the call.
    let result = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, buffer.as_mut_ptr()) };
    if result == -1 {
        return Err(io::Error::last_os_error());
    }
    let len = buffer
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(buffer.len());
    buffer.truncate(len);
    Ok(PathBuf::from(OsString::from_vec(buffer)))
}

/// The path the kernel has for an open file.
#[cfg(target_os = "linux")]
pub(crate) fn kernel_path(file: &File) -> io::Result<PathBuf> {
    if file.metadata()?.nlink() == 0 {
        return Err(io::Error::from_raw_os_error(libc::ENOENT));
    }
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;

    #[test]
    fn resolves_links_and_reports_identity() {
        let dir = tempfile::TempDir::new().unwrap();
        let real = dir.path().join("Project");
        std::fs::create_dir(&real).unwrap();
        let link = dir.path().join("link");
        symlink(&real, &link).unwrap();

        let through_link = inspect_folder(&link).unwrap();
        let direct = inspect_folder(&real).unwrap();
        assert_eq!(through_link, direct);
        assert!(direct.path.ends_with("/Project"));
        assert!(direct.path.starts_with('/'));
        assert_ne!(direct.identity.birth_ns, 0);
    }

    #[test]
    fn spells_paths_as_stored() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::create_dir(dir.path().join("MixedCase")).unwrap();
        let lower = dir.path().join("mixedcase");
        // Only meaningful on case-insensitive volumes, the macOS default.
        if lower.exists() {
            assert!(inspect_folder(&lower).unwrap().path.ends_with("/MixedCase"));
        }
    }

    #[test]
    fn replacing_a_folder_changes_its_identity() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("work");
        std::fs::create_dir(&path).unwrap();
        let before = inspect_folder(&path).unwrap();
        std::fs::rename(&path, dir.path().join("old")).unwrap();
        std::fs::create_dir(&path).unwrap();
        let after = inspect_folder(&path).unwrap();
        assert_eq!(before.path, after.path);
        assert_ne!(before.identity, after.identity);
    }

    #[test]
    fn finds_the_enclosing_repository() {
        let dir = tempfile::TempDir::new().unwrap();
        let nested = dir.path().join("repo/src/module");
        std::fs::create_dir_all(&nested).unwrap();
        assert_eq!(repository_root(&nested), None);
        std::fs::create_dir(dir.path().join("repo/.git")).unwrap();
        assert_eq!(repository_root(&nested), Some(dir.path().join("repo")));
    }

    #[test]
    fn classifies_failures() {
        let dir = tempfile::TempDir::new().unwrap();
        assert!(matches!(
            inspect_folder(&dir.path().join("missing")),
            Err(FolderError::Missing {
                is_disk_missing: false,
                ..
            })
        ));
        let file = dir.path().join("file");
        std::fs::write(&file, b"x").unwrap();
        assert!(matches!(
            inspect_folder(&file),
            Err(FolderError::NotADirectory { .. })
        ));
    }

    #[test]
    fn tells_a_refusal_from_missing_permissions() {
        let path = Path::new("/Volumes/Disk/app");
        let refused = classify(path, io::Error::from_raw_os_error(libc::EPERM));
        assert!(matches!(
            refused,
            FolderError::AccessDenied {
                denial: Denial::Refused,
                ..
            }
        ));
        assert_eq!(
            refused.os_error().map(os_error_code).as_deref(),
            Some("EPERM")
        );
        assert_eq!(
            refused.to_string(),
            "access to /Volumes/Disk/app was denied (EPERM)"
        );
        let locked = classify(path, io::Error::from_raw_os_error(libc::EACCES));
        assert!(matches!(
            locked,
            FolderError::AccessDenied {
                denial: Denial::NoPermission,
                ..
            }
        ));
        assert_eq!(
            locked.os_error().map(os_error_code).as_deref(),
            Some("EACCES")
        );
        let failed = classify(path, io::Error::from_raw_os_error(libc::EIO));
        assert!(matches!(failed, FolderError::Io { .. }));
        assert_eq!(failed.os_error().map(os_error_code).as_deref(), Some("EIO"));
    }

    #[test]
    fn a_folder_without_read_permission_is_no_permission() {
        let dir = tempfile::TempDir::new().unwrap();
        let locked = dir.path().join("locked");
        std::fs::create_dir(&locked).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        let result = inspect_folder(&locked);
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(
            matches!(
                result,
                Err(FolderError::AccessDenied {
                    denial: Denial::NoPermission,
                    ..
                })
            ),
            "{result:?}"
        );
    }

    #[test]
    fn names_errors_without_a_number_by_kind() {
        assert_eq!(
            os_error_code(&io::ErrorKind::PermissionDenied.into()),
            "PermissionDenied"
        );
        assert_eq!(
            os_error_code(&io::Error::from_raw_os_error(100_000)),
            "errno 100000"
        );
    }

    #[test]
    fn a_folder_on_a_disk_that_is_not_mounted_is_on_a_missing_disk() {
        let dir = tempfile::TempDir::new().unwrap();
        let volumes = dir.path();
        assert!(is_on_missing_disk(volumes, &volumes.join("Gone/app")));
        // Left behind when a disk was not unmounted cleanly: a plain folder, no disk.
        std::fs::create_dir(volumes.join("Stale")).unwrap();
        assert!(is_on_missing_disk(volumes, &volumes.join("Stale/app")));
        assert!(!is_on_missing_disk(volumes, Path::new("/Users/me/app")));
        assert!(!is_on_missing_disk(volumes, volumes));
    }

    #[test]
    fn a_folder_on_a_mounted_disk_is_not_on_a_missing_disk() {
        // `/dev` is a file system of its own mounted on the startup disk.
        assert!(!is_on_missing_disk(
            Path::new("/"),
            Path::new("/dev/missing")
        ));
    }
}
