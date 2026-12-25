//! Where accounts' Linux disks may live outside the data folder: which folders qualify, and the
//! folder of its own that Claude Manager makes there, a location. Everything here blocks: on a
//! Mac the first look at another disk waits until the person has answered macOS's question.

#[cfg(target_os = "macos")]
#[path = "macos_cloud.rs"]
mod cloud;
#[cfg(windows)]
#[path = "windows_cloud.rs"]
mod cloud;
mod facts;
mod marker;
mod refusal;
#[cfg(target_os = "linux")]
#[path = "../linux/disk_location.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod system;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;
#[cfg(windows)]
mod windows_access;
#[cfg(windows)]
mod windows_notices;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod windows_path;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod windows_rules;

#[cfg(all(test, target_os = "macos"))]
mod macos_tests;
#[cfg(test)]
mod tests;
#[cfg(all(test, windows))]
mod windows_tests;

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError, mpsc};
use std::thread;
use std::time::Duration;

use cm_model::Profile;
use uuid::Uuid;

use crate::{FolderRules, Paths, is_reparse, without_verbatim_prefix};

pub use facts::{DiskFacts, disk_facts};
pub use marker::{DiskLocationMarker, read_disk_location};
pub use refusal::DiskFolderRefusal;

/// Kept free on a disk beyond what goes in at once: accounts' disks grow while they work.
pub const DISK_SPARE_BYTES: u64 = 1 << 30;

/// Held while a location is made: a second look would take a half-made one for one left behind.
static MAKING: Mutex<()> = Mutex::new(());

/// What a chosen folder is held against besides its disk.
#[derive(Debug, Clone)]
pub struct DiskFolderRules {
    /// Production and development never share a location.
    pub profile: Profile,
    /// Claude Manager's own folders, canonical; [`own_disk_folders`] lists most of them.
    pub own: Vec<PathBuf>,
    /// Every folder an account sees, canonical, those of stopped accounts too.
    pub shared: Vec<PathBuf>,
    /// What goes in at once, without [`DISK_SPARE_BYTES`]; `None` asks nothing of the free space.
    pub needed_bytes: Option<u64>,
}

/// A folder that qualifies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskFolder {
    /// The location in it, there already or not: canonical, valid Unicode and, on Windows,
    /// without `\\?\`.
    pub root: PathBuf,
    /// The location that is there already.
    pub existing: Option<Uuid>,
    /// Its volume, such as `/Volumes/T7` or `D:\`.
    pub mount_point: PathBuf,
    /// Spelled for people, such as `APFS`.
    pub file_system: String,
    pub available_bytes: u64,
    /// On a disk that can be unplugged. The one this computer started from does not count.
    pub is_external: bool,
    /// `None` when the system does not say.
    pub is_encrypted: Option<bool>,
    /// Others who use this computer can read the disk past its folders' permissions: on Windows
    /// any that can be unplugged, on a Mac one whose ownership macOS ignores.
    pub has_other_users: bool,
}

/// A location ready to hold accounts' disks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedDiskLocation {
    pub id: Uuid,
    /// As in [`DiskFolder::root`].
    pub root: PathBuf,
    /// Made just now, rather than found there.
    pub is_new: bool,
}

/// Whether accounts' disks can live in the folder `chosen`. Changes nothing.
pub fn check_disk_folder(
    chosen: &Path,
    rules: &DiskFolderRules,
) -> Result<DiskFolder, DiskFolderRefusal> {
    let place = inspect(chosen, rules, &system::volume)?;
    let disk = place.folder.disk;
    let (is_external, is_encrypted) = system::notices(&disk);
    Ok(DiskFolder {
        existing: match place.found {
            Found::Location(id) => Some(id),
            Found::Nothing | Found::Unfinished => None,
        },
        root: place.root,
        is_external,
        is_encrypted,
        has_other_users: system::is_open_to_others(&disk, is_external),
        mount_point: disk.mount_point,
        file_system: disk.file_system,
        available_bytes: disk.available_bytes,
    })
}

/// Checks `chosen` as [`check_disk_folder`] does, then makes the location in it. One that is
/// there already keeps its id, and is closed to others again if it was opened to them.
pub fn prepare_disk_location(
    chosen: &Path,
    rules: &DiskFolderRules,
) -> Result<PreparedDiskLocation, DiskFolderRefusal> {
    prepare(chosen, rules, &system::volume)
}

/// Claude Manager's data, logs, caches and program, as configured and as the system spells them.
/// The folder of the terminal commands is a setting, for the caller to add.
pub fn own_disk_folders(paths: &Paths) -> Vec<PathBuf> {
    let mut folders = vec![
        paths.data_dir().to_owned(),
        paths.log_dir().to_owned(),
        paths.cache_dir().to_owned(),
    ];
    folders.extend(system::program_folders());
    let canonical: Vec<PathBuf> = folders
        .iter()
        .filter_map(|folder| fs::canonicalize(folder).ok())
        .map(|folder| without_verbatim_prefix(&folder))
        .collect();
    folders.extend(canonical);
    folders
}

/// The folder Claude Manager makes in the chosen one.
fn folder_name(profile: Profile) -> &'static str {
    match profile {
        Profile::Prod => "Claude Manager Linux",
        Profile::Dev => "Claude Manager Linux (dev)",
    }
}

/// A chosen folder that passed, and what is in it.
struct Place {
    /// Keeps the folder what it was when it passed, as far as the system allows that.
    folder: system::Folder,
    root: PathBuf,
    found: Found,
}

enum Found {
    Nothing,
    /// A location whose making was cut short: no marker yet, and nothing else in it.
    Unfinished,
    Location(Uuid),
}

fn inspect(
    chosen: &Path,
    rules: &DiskFolderRules,
    volumes: system::Volumes<'_>,
) -> Result<Place, DiskFolderRefusal> {
    let name = folder_name(rules.profile);
    let folder = open_around(chosen, name, volumes)?;
    if let Some(own) = rules
        .own
        .iter()
        .find(|own| lies_in(&folder.path, own))
        .map(PathBuf::as_path)
        .or_else(|| folder.path.ancestors().find(|above| is_location(above)))
    {
        return Err(DiskFolderRefusal::OwnFolder {
            path: own.to_owned(),
        });
    }
    let root = folder.path.join(name);
    system::check_path(&root)?;
    if let Some(shared) = rules
        .shared
        .iter()
        .find(|shared| lies_in(&root, shared) || lies_in(shared, &root))
    {
        return Err(DiskFolderRefusal::Shared {
            path: shared.clone(),
        });
    }
    let found = look(&root, rules.profile)?;
    if !matches!(found, Found::Location(_)) {
        system::check_writable(&folder.path)?;
    }
    if let Some(needed) = rules.needed_bytes {
        let needed = needed.saturating_add(DISK_SPARE_BYTES);
        if folder.disk.available_bytes < needed {
            return Err(DiskFolderRefusal::NotEnoughSpace {
                path: folder.disk.mount_point,
                needed,
                available: folder.disk.available_bytes,
            });
        }
    }
    Ok(Place {
        folder,
        root,
        found,
    })
}

/// Opens the folder a location named `name` goes in: `chosen`, or the one around it when that is
/// the location itself.
fn open_around(
    chosen: &Path,
    name: &str,
    volumes: system::Volumes<'_>,
) -> Result<system::Folder, DiskFolderRefusal> {
    // On Windows a location that was copied may be open to others, which rules out a folder around
    // one but not the location: it is closed again.
    if cfg!(windows)
        && is_named(chosen, name)
        && let Some(parent) = chosen.parent()
    {
        return system::open(parent, volumes);
    }
    let folder = system::open(chosen, volumes)?;
    match folder.path.parent() {
        // A disk can have that name too.
        Some(parent) if is_named(&folder.path, name) && folder.path != folder.disk.mount_point => {
            system::open(parent, volumes)
        }
        _ => Ok(folder),
    }
}

fn is_named(path: &Path, name: &str) -> bool {
    path.file_name()
        .and_then(OsStr::to_str)
        .is_some_and(|found| found.eq_ignore_ascii_case(name))
}

/// Whether `path` is `folder` or inside it, compared as for sharing.
fn lies_in(path: &Path, folder: &Path) -> bool {
    FolderRules::new(PathBuf::new(), [folder.to_owned()])
        .protected_holding(path)
        .is_some()
}

/// What `work` answers within `limit`. It runs on a thread of its own, which is left behind when
/// the system keeps it waiting for longer.
fn within<T: Send + 'static>(
    limit: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (sender, answer) = mpsc::channel();
    thread::Builder::new()
        .name("cm-disk-location".to_owned())
        .spawn(move || {
            let _ = sender.send(work());
        })
        .ok()?;
    answer.recv_timeout(limit).ok()
}

/// Whether `path` is a location, of either build, be it one whose marker nobody can read now:
/// what is made in an account's folder there goes with that account.
fn is_location(path: &Path) -> bool {
    [Profile::Prod, Profile::Dev]
        .into_iter()
        .any(|profile| is_named(path, folder_name(profile)))
        && marker::may_be_in(path)
}

/// What is at `root`, where the location goes.
fn look(root: &Path, profile: Profile) -> Result<Found, DiskFolderRefusal> {
    let path = root.to_owned();
    match fs::symlink_metadata(root) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Found::Nothing),
        // It is the chosen folder that keeps this user from looking.
        Err(error) => return Err(system::refused(root.parent().unwrap_or(root), error)),
        Ok(metadata) if is_reparse(&metadata) => return Err(DiskFolderRefusal::Link { path }),
        Ok(metadata) if !metadata.is_dir() => return Err(DiskFolderRefusal::Taken { path }),
        Ok(_) => {}
    }
    let folder = system::open_folder(root).map_err(|error| refused_inside(root, error))?;
    system::check_owner(&folder).map_err(|error| refused_inside(root, error))?;
    #[cfg(windows)]
    system::check_attributes(root, &folder)?;
    match marker::read(root, system::check_owner) {
        Ok(marker) if marker.profile == profile => Ok(Found::Location(marker.id)),
        Ok(_) => Err(DiskFolderRefusal::Taken { path }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            match marker::is_unfinished(root) {
                Ok(true) => Ok(Found::Unfinished),
                Ok(false) => Err(DiskFolderRefusal::Taken { path }),
                Err(error) => Err(refused_inside(root, error)),
            }
        }
        Err(error) => Err(refused_inside(root, error)),
    }
}

/// Why `error` rules out what is at `root`: what this user may not open, or is no location this
/// version knows, has nothing to do with this one.
fn refused_inside(root: &Path, error: io::Error) -> DiskFolderRefusal {
    let path = root.to_owned();
    if error.raw_os_error().is_none() {
        return DiskFolderRefusal::Taken { path };
    }
    match system::refused(root, error) {
        DiskFolderRefusal::NoPermission { .. } | DiskFolderRefusal::Link { .. } => {
            DiskFolderRefusal::Taken { path }
        }
        other => other,
    }
}

fn prepare(
    chosen: &Path,
    rules: &DiskFolderRules,
    volumes: system::Volumes<'_>,
) -> Result<PreparedDiskLocation, DiskFolderRefusal> {
    let _making = MAKING.lock().unwrap_or_else(PoisonError::into_inner);
    let Place {
        folder,
        root,
        found,
    } = inspect(chosen, rules, volumes)?;
    let failed = |error: io::Error| match error.kind() {
        io::ErrorKind::StorageFull => DiskFolderRefusal::NotEnoughSpace {
            path: folder.disk.mount_point.clone(),
            needed: rules
                .needed_bytes
                .unwrap_or(0)
                .saturating_add(DISK_SPARE_BYTES),
            available: folder.disk.available_bytes,
        },
        _ => refused_inside(&root, error),
    };
    let (id, is_new) = match found {
        Found::Location(id) => (id, false),
        Found::Unfinished => (Uuid::new_v4(), true),
        Found::Nothing => {
            crate::paths::new_private_dir(&root).map_err(|error| match error.kind() {
                io::ErrorKind::StorageFull => failed(error),
                // Someone else was faster.
                io::ErrorKind::AlreadyExists => DiskFolderRefusal::Taken { path: root.clone() },
                _ => not_writable(system::refused(&folder.path, error)),
            })?;
            (Uuid::new_v4(), true)
        }
    };
    let expected = DiskLocationMarker {
        id,
        profile: rules.profile,
    };
    system::protect(&root).map_err(failed)?;
    if is_new {
        marker::write(&root, expected)
            .and_then(|()| marker::sync_folder(&folder.path))
            .map_err(failed)?;
    } else {
        marker::protect(&root).map_err(failed)?;
    }
    // Where others may write beside it, the folder can be swapped while it is being made: only
    // what its path leads to now counts, by the rules every later look goes by.
    if read_disk_location(&root).map_err(failed)? != expected {
        return Err(DiskFolderRefusal::Taken { path: root });
    }
    Ok(PreparedDiskLocation { id, root, is_new })
}

/// What it means for a folder that could be opened when making something in it is not permitted.
fn not_writable(refusal: DiskFolderRefusal) -> DiskFolderRefusal {
    match refusal {
        DiskFolderRefusal::NoPermission { path, .. } => DiskFolderRefusal::NotWritable { path },
        other => other,
    }
}
