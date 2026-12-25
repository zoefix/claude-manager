mod containment;
mod lookup;
mod plan;
mod read_only;
#[cfg(test)]
mod share_tests;
mod sharer;
mod workspace;

use std::collections::BTreeMap;
use std::path::Path;

use cm_model::{Folder, FolderId, InstanceId, MAX_FOLDERS};
use cm_platform::{FolderInfo, FolderRuleViolation, inspect_folder};
use cm_proto::{
    AddFolder, ApiError, ErrorCode, Event, FolderTarget, FolderView, Removed, SetFolderAccess,
};
use cm_store::{FolderRecord, Store, StoreError};
use jiff::Timestamp;

pub(crate) use self::containment::is_inside;
pub(crate) use self::lookup::{check, require_shared};
use self::plan::{Plan, merged_access, merged_read_only, plan};
pub(crate) use self::read_only::set_read_only;
pub(crate) use self::sharer::Sharer;
pub(crate) use self::workspace::workspace;
use crate::daemon::Daemon;
use crate::errors::api;
use crate::views;
use crate::{resolve, sharing};

/// Longest path a client may send.
const MAX_PATH_LEN: usize = 1024;
/// Most accounts one request may name.
const MAX_ACCOUNTS: usize = 256;

pub(crate) async fn list(daemon: &Daemon) -> Result<Vec<FolderView>, ApiError> {
    let records = daemon.store.call(|store| store.list_folders()).await?;
    views::folder_views(daemon, records).await
}

/// What sharing a folder changed.
struct Shared {
    id: FolderId,
    /// Folders inside it that it replaced.
    replaced: Vec<FolderId>,
    is_changed: bool,
}

/// Shares a folder with more accounts, registering it first if needed. Shared folders never
/// overlap: a folder inside a shared one is answered with that folder, and a folder around
/// shared ones replaces them only with `replace`. Adding a folder again accepts whatever is
/// now at its path. Accounts that get the folder here may change it; accounts that see it
/// already keep what they may do. A plugin shares only what `sharer` allows, never replaces
/// folders or accepts what is now at a path, and the accounts it adds only read the folder.
pub(crate) async fn add(
    daemon: &Daemon,
    params: AddFolder,
    sharer: Sharer,
) -> Result<FolderView, ApiError> {
    check_account_count(params.instances.len())?;
    let instances = resolve::instances(daemon, &params.instances).await?;
    let info = inspect(&params.path).await?;
    check_rules(daemon, &info.path)?;
    if sharer == Sharer::Plugin {
        sharer::check(&info.path, &home_folder(daemon)?)?;
    }
    let commands_of: BTreeMap<InstanceId, String> = instances
        .iter()
        .map(|instance| (instance.id, instance.command()))
        .collect();
    let replace = params.replace;
    // Planning and changing happen in one store call, so concurrent requests can't overlap.
    let shared = daemon
        .store
        .call(move |store| share(store, info, &commands_of, replace, sharer))
        .await??;
    for id in &shared.replaced {
        daemon
            .events
            .publish(Event::FolderRemoved(Removed { id: *id }));
    }
    let id = shared.id;
    let record = daemon
        .store
        .call(move |store| store.folder(id))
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

fn share(
    store: &mut Store,
    info: FolderInfo,
    commands_of: &BTreeMap<InstanceId, String>,
    replace: bool,
    sharer: Sharer,
) -> Result<Result<Shared, ApiError>, StoreError> {
    let replace = replace && sharer == Sharer::Person;
    let ids: Vec<InstanceId> = commands_of.keys().copied().collect();
    let records = store.list_folders()?;
    let now = Timestamp::now();
    let folder_path = |id: FolderId| {
        records
            .iter()
            .find(|record| record.folder.id == id)
            .map_or_else(String::new, |record| record.folder.path.clone())
    };
    let shared = match plan(&records, &info.path, &ids) {
        Plan::Existing(id) if sharer == Sharer::Plugin => {
            store.grant_folder_reading(id, &ids, now)?;
            Shared {
                id,
                replaced: Vec::new(),
                is_changed: true,
            }
        }
        Plan::Existing(id) => {
            let existing = records.iter().find(|record| record.folder.id == id);
            if existing.is_some_and(|record| record.folder.identity != info.identity) {
                store.update_folder_identity(id, info.identity)?;
            }
            store.grant_folder_access(id, &ids, now)?;
            Shared {
                id,
                replaced: Vec::new(),
                is_changed: true,
            }
        }
        Plan::Covered(id) => Shared {
            id,
            replaced: Vec::new(),
            is_changed: false,
        },
        Plan::CoveredWithout { folder, missing } => {
            let accounts: Vec<&str> = missing
                .iter()
                .filter_map(|id| commands_of.get(id).map(String::as_str))
                .collect();
            return Ok(Err(inside_shared(
                &info.path,
                &folder_path(folder),
                &accounts.join(", "),
            )));
        }
        Plan::Replaces(children) if !replace => {
            let paths: Vec<String> = children.iter().map(|id| folder_path(*id)).collect();
            return Ok(Err(contains_shared(&info.path, &paths)));
        }
        Plan::Replaces(children) => {
            if records.len() - children.len() >= MAX_FOLDERS {
                return Ok(Err(too_many_folders()));
            }
            let folder = new_folder(info, now);
            let access = merged_access(&records, &children, &ids);
            let read_only = merged_read_only(&records, &children);
            store.replace_folders(&folder, &access, &children, &read_only)?;
            Shared {
                id: folder.id,
                replaced: children,
                is_changed: true,
            }
        }
        Plan::New => {
            if records.len() >= MAX_FOLDERS {
                return Ok(Err(too_many_folders()));
            }
            let folder = new_folder(info, now);
            let read_only = match sharer {
                Sharer::Person => &[][..],
                Sharer::Plugin => &ids[..],
            };
            store.create_folder(&folder, &ids, read_only)?;
            Shared {
                id: folder.id,
                replaced: Vec::new(),
                is_changed: true,
            }
        }
    };
    Ok(Ok(shared))
}

fn new_folder(info: FolderInfo, now: Timestamp) -> Folder {
    Folder {
        id: FolderId::generate(),
        path: info.path,
        identity: info.identity,
        created_at: now,
    }
}

/// Lets `account` see a folder that is shared already, and change it: at once while its Linux
/// runs, else from its next start.
pub(crate) async fn give(
    daemon: &Daemon,
    record: FolderRecord,
    account: InstanceId,
) -> Result<FolderView, ApiError> {
    let id = record.folder.id;
    sharing::shareable(daemon, record)
        .await
        .map_err(|why| ApiError::invalid_request(why).with_param("reason", "not_shareable"))?;
    let record = daemon
        .store
        .call(move |store| {
            store.grant_folder_access(id, &[account], Timestamp::now())?;
            store.set_folder_read_only(id, account, false)?;
            store.folder(id)
        })
        .await?
        .ok_or_else(|| ApiError::not_found("folder", id))?;
    tracing::info!(folder = %id, instance = %account, "the person gave an account a shared folder");
    let view = publish(daemon, record).await;
    sharing::sync(daemon).await;
    view
}

/// Sets which accounts see a folder. For a plugin the folder must be one it may share, and the
/// accounts it adds only read it.
pub(crate) async fn set_access(
    daemon: &Daemon,
    params: SetFolderAccess,
    sharer: Sharer,
) -> Result<FolderView, ApiError> {
    check_account_count(params.instances.len())?;
    let id = params.id;
    let ids = params.instances;
    let home = match sharer {
        Sharer::Person => None,
        Sharer::Plugin => Some(home_folder(daemon)?),
    };
    let record = daemon
        .store
        .call(move |store| reassign(store, id, &ids, home.as_deref()))
        .await??;
    let view = publish(daemon, record).await;
    sharing::sync(daemon).await;
    view
}

/// Checks and changes who sees the folder in one store call. `plugin_home` is the person's
/// home folder when a plugin asks.
fn reassign(
    store: &mut Store,
    id: FolderId,
    ids: &[InstanceId],
    plugin_home: Option<&str>,
) -> Result<Result<FolderRecord, ApiError>, StoreError> {
    for instance in ids {
        if store.instance(*instance)?.is_none() {
            return Ok(Err(ApiError::not_found("account", instance)));
        }
    }
    match plugin_home {
        None => store.set_folder_access(id, ids, Timestamp::now())?,
        Some(home) => {
            let Some(record) = store.folder(id)? else {
                return Ok(Err(ApiError::not_found("folder", id)));
            };
            if let Err(error) = sharer::check(&record.folder.path, home) {
                return Ok(Err(error));
            }
            store.set_folder_access_reading(id, ids, Timestamp::now())?;
        }
    }
    Ok(store
        .folder(id)?
        .ok_or_else(|| ApiError::not_found("folder", id)))
}

pub(crate) async fn remove(daemon: &Daemon, params: FolderTarget) -> Result<(), ApiError> {
    let id = params.id;
    daemon
        .store
        .call(move |store| store.delete_folder(id))
        .await?;
    daemon.events.publish(Event::FolderRemoved(Removed { id }));
    sharing::sync(daemon).await;
    Ok(())
}

/// Shares a changed folder again, as long as its path still leads to the same place.
pub(crate) async fn refresh(daemon: &Daemon, params: FolderTarget) -> Result<FolderView, ApiError> {
    let id = params.id;
    let record = daemon
        .store
        .call(move |store| store.folder(id))
        .await?
        .ok_or_else(|| ApiError::not_found("folder", id))?;
    let info = inspect(&record.folder.path).await?;
    if info.path != record.folder.path {
        return Err(folder_changed(&record.folder.path));
    }
    check_rules(daemon, &info.path)?;
    let record = daemon
        .store
        .call(move |store| {
            store.update_folder_identity(id, info.identity)?;
            store.folder(id)
        })
        .await?
        .ok_or_else(|| ApiError::not_found("folder", id))?;
    let view = publish(daemon, record).await;
    sharing::sync(daemon).await;
    view
}

pub(super) async fn inspect(path: &str) -> Result<FolderInfo, ApiError> {
    if path.len() > MAX_PATH_LEN || !Path::new(path).is_absolute() {
        return Err(
            ApiError::invalid_request("folders must be given as absolute paths")
                .with_param("path", path.chars().take(MAX_PATH_LEN).collect::<String>()),
        );
    }
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || inspect_folder(Path::new(&path)))
        .await
        .map_err(api)?
        .map_err(api)
}

/// The person's home folder, as the rules of what a plugin may share read it.
fn home_folder(daemon: &Daemon) -> Result<String, ApiError> {
    daemon
        .folder_rules()
        .home()
        .to_str()
        .map(str::to_owned)
        .ok_or_else(|| ApiError::internal("the home folder's path is not UTF-8"))
}

fn check_rules(daemon: &Daemon, path: &str) -> Result<(), ApiError> {
    daemon
        .folder_rules()
        .check(path)
        .map_err(|violation| forbidden(path, &violation))
}

fn forbidden(path: &str, violation: &FolderRuleViolation) -> ApiError {
    #[cfg(unix)]
    if let FolderRuleViolation::CoversLinux(linux) = violation {
        return ApiError::new(ErrorCode::FolderReplacesLinux, violation.to_string())
            .with_param("path", path)
            .with_param("linux_path", linux);
    }
    ApiError::new(ErrorCode::FolderForbidden, violation.to_string()).with_param("path", path)
}

fn check_account_count(count: usize) -> Result<(), ApiError> {
    if count > MAX_ACCOUNTS {
        return Err(ApiError::invalid_request(
            "too many accounts in one request",
        ));
    }
    Ok(())
}

pub(crate) fn too_many_folders() -> ApiError {
    ApiError::new(
        ErrorCode::TooManyFolders,
        "the shared folder limit is reached",
    )
    .with_param("limit", MAX_FOLDERS)
}

fn inside_shared(path: &str, folder: &str, accounts: &str) -> ApiError {
    ApiError::new(
        ErrorCode::FolderInsideShared,
        "the folder lies inside a shared folder that some of the accounts can't see",
    )
    .with_param("path", path)
    .with_param("folder", folder)
    .with_param("accounts", accounts)
}

fn contains_shared(path: &str, folders: &[String]) -> ApiError {
    ApiError::new(
        ErrorCode::FolderContainsShared,
        "sharing the folder would replace the shared folders inside it",
    )
    .with_param("path", path)
    .with_param("folders", folders.join(", "))
    .with_param("count", folders.len())
}

fn folder_changed(path: &str) -> ApiError {
    ApiError::new(ErrorCode::FolderChanged, "the folder was replaced").with_param("path", path)
}

pub(super) async fn publish(daemon: &Daemon, record: FolderRecord) -> Result<FolderView, ApiError> {
    let view = views::folder_view_of(daemon, record).await?;
    daemon.events.publish(Event::FolderChanged(view.clone()));
    Ok(view)
}
