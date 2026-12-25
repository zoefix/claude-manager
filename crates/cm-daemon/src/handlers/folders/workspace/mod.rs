//! Each account's own folder on this computer ("This computer" in the app):
//! `<home>/Claude Manager/<account name>`, made the first time and shared with that account
//! alone. The path is recorded, so the same folder comes back after a rename and is made
//! again where it was if it was deleted. It never lies inside or around other shared
//! folders, so making it can't change what any other account sees.

mod name;

use std::io;
use std::path::{Path, PathBuf};

use cm_model::{FolderId, InstanceId, MAX_FOLDERS};
use cm_platform::{FolderError, FolderInfo, FolderRules, inspect_folder};
use cm_proto::{ApiError, ErrorCode, FolderView, InstanceTarget};
use cm_store::{FolderRecord, Store, StoreError, WorkspaceRecord};
use jiff::Timestamp;

use super::containment::is_inside;
use super::plan::{Plan, plan};
use super::{forbidden, new_folder, publish, too_many_folders};
use crate::daemon::Daemon;
use crate::errors::{api, internal};
use crate::{resolve, sharing, views};

/// The folder in the home folder that holds every account's own folder.
const PARENT: &str = "Claude Manager";
/// How many numbered names are tried before giving up.
const MAX_TRIES: usize = 1000;

pub(crate) async fn workspace(
    daemon: &Daemon,
    params: InstanceTarget,
) -> Result<FolderView, ApiError> {
    let instance = resolve::instance(daemon, &params.instance).await?;
    let id = instance.id;
    let account = instance.command();
    let wanted = name::folder_name(instance.name.as_str(), &account);
    let choosing = daemon.workspaces.lock().await;
    let (workspaces, records) = daemon
        .store
        .call(|store| Ok((store.list_workspaces()?, store.list_folders()?)))
        .await?;
    let surroundings = Surroundings {
        rules: daemon.folder_rules(),
        records,
        instance: id,
        account: account.clone(),
    };
    let home = daemon.rules.home().to_owned();
    let info = tokio::task::spawn_blocking(move || {
        match workspaces.iter().find(|record| record.instance == id) {
            Some(record) => reopen(&surroundings, &record.path),
            None => make(&surroundings, &home, &wanted, &workspaces),
        }
    })
    .await
    .map_err(api)??;
    let shared = daemon
        .store
        .call(move |store| share(store, id, &account, info))
        .await??;
    drop(choosing);
    let folder = shared.id;
    let record = daemon
        .store
        .call(move |store| store.folder(folder))
        .await?
        .ok_or_else(|| ApiError::internal("a folder vanished while being shared"))?;
    if shared.is_changed {
        let view = publish(daemon, record).await;
        sharing::sync(daemon).await;
        view
    } else {
        views::folder_view_of(daemon, record).await
    }
}

/// What the folder must not run into: the folder rules and the folders shared already.
struct Surroundings {
    rules: FolderRules,
    records: Vec<FolderRecord>,
    instance: InstanceId,
    /// The account's `claudeN`, for errors.
    account: String,
}

impl Surroundings {
    /// Refuses a canonical path the rules forbid, one that lies inside or around shared
    /// folders, or a new share past the limit.
    fn check(&self, path: &str) -> Result<(), ApiError> {
        self.rules
            .check(path)
            .map_err(|violation| forbidden(path, &violation))?;
        if let Some(folders) = overlapping(&self.records, path, self.instance) {
            return Err(overlaps_shared(path, &folders, &self.account));
        }
        let is_shared = self.records.iter().any(|record| record.folder.path == path);
        if !is_shared && self.records.len() >= MAX_FOLDERS {
            return Err(too_many_folders());
        }
        Ok(())
    }

    /// Whether a new folder at `path` would run into a shared folder, or one recorded for
    /// another account, there or inside it. Such names are skipped, not refused.
    fn is_claimed(&self, path: &str, workspaces: &[WorkspaceRecord]) -> bool {
        // Both systems' usual volumes ignore case.
        let path = path.to_lowercase();
        let is_at_or_inside = |other: &str| {
            let other = other.to_lowercase();
            other == path || is_inside(&other, &path)
        };
        workspaces
            .iter()
            .any(|record| is_at_or_inside(&record.path))
            || self
                .records
                .iter()
                .any(|record| is_at_or_inside(&record.folder.path))
    }
}

/// The shared folders a folder at `path`, shared with `instance` alone, would overlap.
fn overlapping(records: &[FolderRecord], path: &str, instance: InstanceId) -> Option<Vec<String>> {
    let ids = match plan(records, path, &[instance]) {
        Plan::Existing(_) | Plan::New => return None,
        Plan::Covered(folder) | Plan::CoveredWithout { folder, .. } => vec![folder],
        Plan::Replaces(children) => children,
    };
    Some(
        records
            .iter()
            .filter(|record| ids.contains(&record.folder.id))
            .map(|record| record.folder.path.clone())
            .collect(),
    )
}

/// The recorded folder, made again where it was if it is gone. Blocking.
fn reopen(surroundings: &Surroundings, path: &str) -> Result<FolderInfo, ApiError> {
    surroundings.check(path)?;
    let info = match inspect_folder(Path::new(path)) {
        Ok(info) => info,
        Err(FolderError::Missing { .. }) => {
            folder_builder()
                .recursive(true)
                .create(path)
                .map_err(|error| not_made(path, &error))?;
            inspect_folder(Path::new(path)).map_err(api)?
        }
        Err(error) => return Err(api(error)),
    };
    if info.path != path {
        return Err(ApiError::new(
            ErrorCode::FolderChanged,
            "the account's own folder leads elsewhere",
        )
        .with_param("path", path));
    }
    Ok(info)
}

/// A new folder named after the account, numbered when the name is taken. Blocking.
fn make(
    surroundings: &Surroundings,
    home: &Path,
    wanted: &str,
    workspaces: &[WorkspaceRecord],
) -> Result<FolderInfo, ApiError> {
    let (parent, mut is_parent_made) = parent_folder(home)?;
    for candidate in name::numbered(wanted).take(MAX_TRIES) {
        let path = parent.join(&candidate);
        let text = path
            .to_str()
            .ok_or_else(|| ApiError::internal("the home folder's path is not UTF-8"))?;
        if surroundings.is_claimed(text, workspaces) {
            continue;
        }
        surroundings.check(text)?;
        if !is_parent_made {
            match folder_builder().create(&parent) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(not_made(&parent.to_string_lossy(), &error)),
            }
            is_parent_made = true;
        }
        match folder_builder().create(&path) {
            Ok(()) => {}
            // Something is there already: a folder of another account's, or the person's own.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(not_made(text, &error)),
        }
        let info = inspect_folder(&path).map_err(api)?;
        surroundings.check(&info.path)?;
        return Ok(info);
    }
    Err(ApiError::internal(
        "no free name for the account's own folder",
    ))
}

/// The canonical `<home>/Claude Manager`, and whether it exists yet.
fn parent_folder(home: &Path) -> Result<(PathBuf, bool), ApiError> {
    let parent = home.join(PARENT);
    match inspect_folder(&parent) {
        Ok(info) => Ok((PathBuf::from(info.path), true)),
        Err(FolderError::Missing { .. }) => Ok((parent, false)),
        Err(error) => Err(api(error)),
    }
}

/// Folders as Finder or Explorer make them: the person's own, not private to the app. On the
/// Mac other programs may read them (the umask still applies); Windows folders inherit the
/// profile's permissions.
fn folder_builder() -> std::fs::DirBuilder {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o755);
    builder
}

/// What sharing the folder changed.
struct Shared {
    id: FolderId,
    is_changed: bool,
}

/// Records the folder as the account's own and shares it with the account, in one store
/// call so nothing shared meanwhile can overlap it. A refusal changes nothing.
fn share(
    store: &mut Store,
    instance: InstanceId,
    account: &str,
    info: FolderInfo,
) -> Result<Result<Shared, ApiError>, StoreError> {
    let records = store.list_folders()?;
    let existing = match plan(&records, &info.path, &[instance]) {
        Plan::Existing(id) => records.iter().find(|record| record.folder.id == id),
        Plan::New if records.len() >= MAX_FOLDERS => return Ok(Err(too_many_folders())),
        Plan::New => None,
        Plan::Covered(_) | Plan::CoveredWithout { .. } | Plan::Replaces(_) => {
            let folders = overlapping(&records, &info.path, instance).unwrap_or_default();
            return Ok(Err(overlaps_shared(&info.path, &folders, account)));
        }
    };
    let now = Timestamp::now();
    let (recorded, is_new) = store.record_workspace(instance, &info.path, now)?;
    if recorded.path != info.path {
        return Ok(Err(ApiError::internal(
            "the account's own folder is recorded elsewhere",
        )));
    }
    let Some(existing) = existing else {
        let folder = new_folder(info, now);
        store.create_folder(&folder, &[instance], &[])?;
        return Ok(Ok(Shared {
            id: folder.id,
            is_changed: true,
        }));
    };
    let id = existing.folder.id;
    let mut is_changed = is_new;
    // Made again after it was deleted: the folder there now is the one to share.
    if existing.folder.identity != info.identity {
        store.update_folder_identity(id, info.identity)?;
        is_changed = true;
    }
    if !existing.instances.contains(&instance) {
        store.grant_folder_access(id, &[instance], now)?;
        is_changed = true;
    }
    Ok(Ok(Shared { id, is_changed }))
}

fn overlaps_shared(path: &str, folders: &[String], account: &str) -> ApiError {
    ApiError::new(
        ErrorCode::WorkspaceOverlapsShared,
        "the account's own folder would overlap shared folders",
    )
    .with_param("path", path)
    .with_param("folder", folders.join(", "))
    .with_param("account", account)
}

fn not_made(path: &str, error: &io::Error) -> ApiError {
    if error.kind() == io::ErrorKind::PermissionDenied {
        ApiError::new(
            ErrorCode::FolderAccessDenied,
            "could not make the account's own folder",
        )
        .with_param("path", path)
    } else {
        internal("could not make the account's own folder", error)
    }
}
