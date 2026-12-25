//! Which shared folder a path belongs to, and what to offer sharing when it belongs to none.

use std::path::Path;

use cm_model::{Instance, InstanceId};
use cm_platform::repository_root;
use cm_proto::{ApiError, CheckFolder, ErrorCode, FolderCheck, FolderState};
use cm_store::FolderRecord;

use super::containment::is_inside;
use super::inspect;
use crate::daemon::Daemon;
use crate::errors::api;
use crate::folder_health::{explained, folder_health};
use crate::{resolve, views};

pub(crate) async fn check(daemon: &Daemon, params: CheckFolder) -> Result<FolderCheck, ApiError> {
    let instance = resolve::instance(daemon, &params.instance).await?;
    let info = inspect(&params.path).await?;
    let records = daemon.store.call(|store| store.list_folders()).await?;
    match containing(&records, &info.path, instance.id) {
        Some(record) => {
            let view = views::folder_view_of(daemon, record.clone()).await?;
            Ok(FolderCheck {
                is_shared: view.state == FolderState::Ok,
                folder: Some(view),
                suggestion: None,
            })
        }
        None => Ok(FolderCheck {
            folder: None,
            is_shared: false,
            suggestion: suggestion(daemon, &info.path, &records).await?,
        }),
    }
}

/// Makes sure a session may start in `path`: it must lie in a folder shared with the account,
/// and that folder must still be the one that was shared. Returns the canonical path.
pub(crate) async fn require_shared(
    daemon: &Daemon,
    instance: &Instance,
    path: &str,
) -> Result<String, ApiError> {
    let info = inspect(path).await?;
    let records = daemon.store.call(|store| store.list_folders()).await?;
    let Some(record) = containing(&records, &info.path, instance.id) else {
        let mut error = ApiError::new(
            ErrorCode::FolderNotShared,
            "the folder is not shared with this account",
        )
        .with_param("path", &info.path)
        .with_param("account", instance.command());
        if let Some(suggestion) = suggestion(daemon, &info.path, &records).await? {
            error = error.with_param("suggestion", suggestion);
        }
        return Err(error);
    };
    let folder = record.folder.clone();
    let health = tokio::task::spawn_blocking({
        let folder = folder.clone();
        move || folder_health(&folder)
    })
    .await
    .map_err(api)?;
    let code = match health.state {
        FolderState::Ok => return Ok(info.path),
        FolderState::Missing => ErrorCode::FolderMissing,
        FolderState::Changed => ErrorCode::FolderChanged,
        FolderState::Inaccessible => ErrorCode::FolderAccessDenied,
    };
    let error =
        ApiError::new(code, "the shared folder is not available").with_param("path", folder.path);
    let errno = health.os_error.as_ref().map(|error| error.code.as_str());
    Err(explained(error, health.cause, errno))
}

/// The most specific folder shared with `instance` that contains `path`.
fn containing<'a>(
    records: &'a [FolderRecord],
    path: &str,
    instance: InstanceId,
) -> Option<&'a FolderRecord> {
    records
        .iter()
        .filter(|record| record.instances.contains(&instance))
        .filter(|record| path == record.folder.path || is_inside(path, &record.folder.path))
        .max_by_key(|record| record.folder.path.len())
}

/// What to offer sharing instead. A path inside a shared folder can only get that folder;
/// otherwise the enclosing git repository or the folder itself, as long as the rules allow it,
/// preferring one that would not replace other shared folders.
async fn suggestion(
    daemon: &Daemon,
    path: &str,
    records: &[FolderRecord],
) -> Result<Option<String>, ApiError> {
    let covering = records
        .iter()
        .filter(|record| is_inside(path, &record.folder.path))
        .max_by_key(|record| record.folder.path.len());
    if let Some(covering) = covering {
        return Ok(Some(covering.folder.path.clone()));
    }
    let root = tokio::task::spawn_blocking({
        let path = path.to_owned();
        move || repository_root(Path::new(&path))
    })
    .await
    .map_err(api)?;
    let rules = daemon.folder_rules();
    let candidates: Vec<String> = root
        .and_then(|root| root.to_str().map(str::to_owned))
        .into_iter()
        .chain(std::iter::once(path.to_owned()))
        .filter(|candidate| rules.check(candidate).is_ok())
        .collect();
    let replaces_nothing = |candidate: &&String| {
        !records
            .iter()
            .any(|record| is_inside(&record.folder.path, candidate))
    };
    Ok(candidates
        .iter()
        .find(replaces_nothing)
        .or(candidates.first())
        .cloned())
}
