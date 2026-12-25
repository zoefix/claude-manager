//! Choosing where accounts' disks go. Which folders qualify is for cm-platform to say
//! (`check_disk_folder`); here is what they are held against, and how a refusal is told.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cm_model::{DiskLocationId, Profile};
use cm_platform::{
    DISK_SPARE_BYTES, DiskFolder, DiskFolderRefusal, DiskFolderRules, Paths, check_disk_folder,
    os_error_code, own_disk_folders, prepare_disk_location, read_disk_location, volume_info,
};
use cm_proto::{ApiError, DiskTarget, ErrorCode};
use cm_store::{DiskLocationRecord, FolderRecord};
use jiff::Timestamp;

use super::look::within;
use super::{missing, relocate};
use crate::daemon::Daemon;
use crate::sharing;

/// How long a chosen folder may take to answer. macOS asks the person before it lets the
/// background service see a removable disk, and answers only once they did.
const CHECK_LIMIT: Duration = Duration::from_secs(120);

/// Why a folder was refused.
pub(super) enum Unusable {
    Folder(DiskFolderRefusal),
    /// It is not the location that was asked for, or the files of `account` are not in it.
    NotHere {
        path: PathBuf,
        account: Option<String>,
    },
}

impl From<DiskFolderRefusal> for Unusable {
    fn from(refusal: DiskFolderRefusal) -> Self {
        Self::Folder(refusal)
    }
}

impl From<Unusable> for ApiError {
    fn from(unusable: Unusable) -> Self {
        let (text, path, reason) = match &unusable {
            Unusable::Folder(refusal) => (refusal.to_string(), refusal.path(), refusal.code()),
            Unusable::NotHere { path, .. } => (
                format!("{} does not hold these accounts' disks", path.display()),
                path.as_path(),
                "not_here",
            ),
        };
        let error = Self::new(ErrorCode::DiskLocationUnusable, text)
            .with_param("path", path.display())
            .with_param("reason", reason);
        match &unusable {
            Unusable::NotHere {
                account: Some(account),
                ..
            } => error.with_param("account", account),
            Unusable::Folder(DiskFolderRefusal::FileSystem { file_system, .. }) => {
                error.with_param("file_system", file_system)
            }
            Unusable::Folder(DiskFolderRefusal::NotEnoughSpace {
                needed, available, ..
            }) => error
                .with_param("needed", needed)
                .with_param("available", available),
            Unusable::Folder(refusal) => match refusal.os_error() {
                Some(source) => error.with_param("code", os_error_code(source)),
                None => error,
            },
            Unusable::NotHere { account: None, .. } => error,
        }
    }
}

/// What a chosen folder is held against, as things are now.
pub(super) struct Held {
    paths: Paths,
    profile: Profile,
    /// Where the terminal commands are, a setting.
    commands: Option<PathBuf>,
    /// The folders accounts see, each with one of them.
    shared: Vec<(PathBuf, String)>,
    needed_bytes: Option<u64>,
}

impl Held {
    /// `needed_bytes` as in [`DiskFolderRules`].
    async fn new(daemon: &Daemon, needed_bytes: Option<u64>) -> Result<Self, ApiError> {
        let (folders, accounts) = daemon
            .store
            .call(|store| Ok((store.list_folders()?, store.list_instances()?)))
            .await?;
        let seen_by = |record: &FolderRecord| {
            accounts
                .iter()
                .find(|account| record.instances.contains(&account.id))
                .map(|account| account.command())
        };
        let shared = folders
            .iter()
            .filter_map(|record| Some((PathBuf::from(&record.folder.path), seen_by(record)?)))
            .collect();
        Ok(Self {
            shared,
            ..Self::unshared(daemon, needed_bytes)
        })
    }

    /// Without the shared folders, for a location that is in use already.
    pub(super) fn unshared(daemon: &Daemon, needed_bytes: Option<u64>) -> Self {
        let commands = daemon
            .preferences
            .borrow()
            .shortcuts
            .as_ref()
            .map(|shortcuts| PathBuf::from(&shortcuts.dir));
        Self {
            paths: daemon.paths.clone(),
            profile: daemon.profile(),
            commands,
            shared: Vec::new(),
            needed_bytes,
        }
    }

    /// What `work` makes of the folder `chosen`.
    pub(super) async fn look<T, F>(self, chosen: String, work: F) -> Result<T, ApiError>
    where
        F: FnOnce(&Path, &DiskFolderRules) -> Result<T, Unusable> + Send + 'static,
        T: Send + 'static,
    {
        let shared = self.shared.clone();
        let path = PathBuf::from(&chosen);
        let looked = within(CHECK_LIMIT, move || {
            let rules = self.rules();
            work(Path::new(&chosen), &rules)
        });
        let refused = match looked.await {
            Ok(Ok(found)) => return Ok(found),
            Ok(Err(refused)) => refused,
            Err(source) => DiskFolderRefusal::Unreadable { path, source }.into(),
        };
        let seen_by = match &refused {
            Unusable::Folder(DiskFolderRefusal::Shared { path }) => shared
                .into_iter()
                .find(|(folder, _)| folder == path)
                .map(|(_, account)| account),
            _ => None,
        };
        let error = ApiError::from(refused);
        Err(match seen_by {
            Some(account) => error.with_param("account", account),
            None => error,
        })
    }

    /// Blocking.
    fn rules(self) -> DiskFolderRules {
        let mut own = own_disk_folders(&self.paths);
        own.extend(self.commands);
        DiskFolderRules {
            profile: self.profile,
            own,
            shared: self.shared.into_iter().map(|(folder, _)| folder).collect(),
            needed_bytes: self.needed_bytes,
        }
    }
}

/// Whether accounts' disks can go in the folder `chosen`. Changes nothing.
pub(crate) async fn check(daemon: &Daemon, chosen: String) -> Result<DiskFolder, ApiError> {
    Held::new(daemon, Some(0))
        .await?
        .look(chosen, |chosen, rules| {
            check_disk_folder(chosen, rules).map_err(Unusable::from)
        })
        .await
}

/// Where disks of `bytes` in all go, ready to take them; `None` is the data folder. In a folder
/// that was not used before, the location is made. May pause what starts and stops accounts, so
/// nobody calls it with that paused.
pub(crate) async fn choose(
    daemon: &Arc<Daemon>,
    to: DiskTarget,
    bytes: u64,
) -> Result<Option<DiskLocationId>, ApiError> {
    let place = match to {
        DiskTarget::Default => None,
        DiskTarget::Location { id } => Some(id),
        DiskTarget::Folder { path } => return take(daemon, path, bytes).await.map(Some),
    };
    check_room(daemon, place, bytes).await?;
    Ok(place)
}

/// Whether `place` can be reached and has room for `bytes` more, and some to spare.
pub(crate) async fn check_room(
    daemon: &Arc<Daemon>,
    place: Option<DiskLocationId>,
    bytes: u64,
) -> Result<(), ApiError> {
    let Some(id) = place else {
        return check_own_room(daemon.paths.data_dir().to_owned(), bytes).await;
    };
    let Some(location) = daemon.disk_locations.record(id) else {
        return Err(ApiError::not_found("disk location", id));
    };
    Held::unshared(daemon, Some(bytes))
        .look(location.path, move |root, rules| {
            let found = check_disk_folder(root, rules)?;
            match found.existing {
                Some(existing) if existing == id.as_uuid() => Ok(()),
                // Another disk is at its path.
                Some(_) => Err(DiskFolderRefusal::DiskMissing { path: found.root }.into()),
                None => Err(DiskFolderRefusal::Missing { path: found.root }.into()),
            }
        })
        .await
}

async fn check_own_room(data: PathBuf, bytes: u64) -> Result<(), ApiError> {
    let needed = bytes.saturating_add(DISK_SPARE_BYTES);
    let path = data.clone();
    let measured = within(CHECK_LIMIT, move || volume_info(&path)).await;
    let refusal = match measured.and_then(|volume| volume) {
        Ok(volume) if volume.available_bytes >= needed => return Ok(()),
        Ok(volume) => DiskFolderRefusal::NotEnoughSpace {
            path: volume.mount_point,
            needed,
            available: volume.available_bytes,
        },
        Err(source) => DiskFolderRefusal::Unreadable { path: data, source },
    };
    Err(Unusable::from(refusal).into())
}

/// What a folder that qualifies holds.
enum Taken {
    /// The location there, made just now or found.
    Here(DiskLocationId, PathBuf),
    /// A location that is known by another path, where it is no longer.
    Moved(DiskLocationId),
}

/// The location in the folder `chosen`, made if it is not there yet, and known from then on.
async fn take(
    daemon: &Arc<Daemon>,
    chosen: String,
    bytes: u64,
) -> Result<DiskLocationId, ApiError> {
    let locations = &daemon.disk_locations;
    let _one = locations.choosing.lock().await;
    let known = locations.all();
    let taken = Held::new(daemon, Some(bytes))
        .await?
        .look(chosen.clone(), move |chosen, rules| {
            take_folder(chosen, rules, &known)
        })
        .await?;
    let (id, root) = match taken {
        Taken::Here(id, root) => (id, root),
        Taken::Moved(id) => {
            relocate::point(daemon, id, chosen).await?;
            return Ok(id);
        }
    };
    if locations.record(id).is_none() {
        locations
            .add(DiskLocationRecord {
                id,
                path: root.display().to_string(),
                created_at: Timestamp::now(),
            })
            .await?;
        // Accounts that run must not see it before a disk goes there.
        sharing::sync(daemon).await;
        let daemon = Arc::clone(daemon);
        tokio::spawn(async move { missing::tell(&daemon).await });
    }
    Ok(id)
}

/// Blocking.
fn take_folder(
    chosen: &Path,
    rules: &DiskFolderRules,
    known: &[DiskLocationRecord],
) -> Result<Taken, Unusable> {
    let found = check_disk_folder(chosen, rules)?;
    let is_at = |location: &DiskLocationRecord| Path::new(&location.path) == found.root;
    let existing = found.existing.map(DiskLocationId::from);
    match known.iter().find(|location| Some(location.id) == existing) {
        // It moved, unless this is a copy of one that is, or may be, still where it was.
        Some(location) if !is_at(location) => {
            let is_gone = match read_disk_location(Path::new(&location.path)) {
                Ok(marker) => marker.id != location.id.as_uuid(),
                Err(error) => error.kind() == io::ErrorKind::NotFound,
            };
            return if is_gone {
                Ok(Taken::Moved(location.id))
            } else {
                Err(DiskFolderRefusal::Taken { path: found.root }.into())
            };
        }
        // The location of a disk that is not connected belongs at this path.
        None if known.iter().any(is_at) => {
            return Err(DiskFolderRefusal::Taken { path: found.root }.into());
        }
        _ => {}
    }
    let made = prepare_disk_location(chosen, rules)?;
    Ok(Taken::Here(made.id.into(), made.root))
}
