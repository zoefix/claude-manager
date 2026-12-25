//! Pointing Claude Manager at a location again whose disk has another path now, such as another
//! drive letter. Only the folder with the location's own id is taken, and only when the files of
//! every account there are in it. Nothing is copied, made or removed.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cm_model::{DiskLocationId, Instance, InstanceId};
use cm_platform::{check_disk_folder, prepare_disk_location};
use cm_proto::{ApiError, ErrorCode, InstanceState};

use super::target::{Held, Unusable};
use crate::daemon::Daemon;
use crate::sharing;

/// How long the starts and deletions under way have to get past their first step. An export or a
/// restore keeps accounts from starting for much longer: then it is for later.
const PAUSE_LIMIT: Duration = Duration::from_secs(5);

/// The location `id` is in the folder `chosen` now, or is that folder.
pub(crate) async fn relocate(
    daemon: &Arc<Daemon>,
    id: DiskLocationId,
    chosen: String,
) -> Result<(), ApiError> {
    let _one = daemon.disk_locations.choosing.lock().await;
    point(daemon, id, chosen).await
}

/// [`relocate`] for who holds `DiskLocations::choosing`.
pub(super) async fn point(
    daemon: &Arc<Daemon>,
    id: DiskLocationId,
    chosen: String,
) -> Result<(), ApiError> {
    let locations = &daemon.disk_locations;
    if locations.record(id).is_none() {
        return Err(ApiError::not_found("disk location", id));
    }
    let root = find(daemon, id, chosen).await?;
    let path = root.display().to_string();
    {
        // No account starts between the look at what runs and the change.
        let pause = daemon.instances.pause_lifecycle();
        let Ok(_paused) = tokio::time::timeout(PAUSE_LIMIT, pause).await else {
            return Err(ApiError::new(
                ErrorCode::Busy,
                "an export or a restore is under way",
            ));
        };
        let other = locations
            .all()
            .into_iter()
            .find(|location| location.id != id && location.path == path);
        ensure_still(daemon, id).await?;
        match other {
            // It is not there: `id` is. Their disks may have traded drive letters.
            Some(other) => {
                ensure_still(daemon, other.id).await?;
                locations.trade(id, other.id).await?;
            }
            None => locations.relocate(id, path).await?,
        }
    }
    tracing::info!(location = %id, folder = %root.display(), "the folder with accounts' disks is somewhere else now");
    for account in locations.accounts_at(id).await? {
        point_runtime(daemon, account.id).await;
    }
    // Accounts that run must not see the location where it is now.
    sharing::sync(daemon).await;
    Ok(())
}

/// The location `id` in the folder `chosen`, with the files of every account that has its disk
/// there.
async fn find(
    daemon: &Arc<Daemon>,
    id: DiskLocationId,
    chosen: String,
) -> Result<PathBuf, ApiError> {
    let locations = Arc::clone(&daemon.disk_locations);
    let accounts: Vec<Instance> = locations.accounts_at(id).await?;
    // It holds disks already, whoever sees the folder around it by now.
    let held = Held::unshared(daemon, None);
    held.look(chosen, move |chosen, rules| {
        let not_here = |path: PathBuf, account| Unusable::NotHere { path, account };
        let found = check_disk_folder(chosen, rules)?;
        if found.existing != Some(id.as_uuid()) {
            return Err(not_here(found.root, None));
        }
        // Closed to others again if copying it opened it to them: until then it does not count.
        let there = prepare_disk_location(chosen, rules)?;
        if there.id != id.as_uuid() {
            return Err(not_here(there.root, None));
        }
        for account in accounts {
            let location = locations.located(id, there.root.clone());
            let dir = locations.dir_at(account.id, Some(location));
            if let Err(error) = dir.check_location() {
                tracing::warn!(instance = %account.id, %error, "the account's disk is not in the folder it was looked for in");
                return Err(not_here(there.root, Some(account.command())));
            }
        }
        Ok(there.root)
    })
    .await
}

/// Fails while an account runs from the location or a move goes to it or comes from it.
async fn ensure_still(daemon: &Daemon, id: DiskLocationId) -> Result<(), ApiError> {
    let (accounts, moves) = daemon
        .store
        .call(|store| Ok((store.list_instances()?, store.disk_moves()?)))
        .await?;
    for account in accounts {
        let is_there = account.disk_location == Some(id);
        let is_on_its_way = moves.iter().any(|record| {
            record.instance == account.id && (record.from == Some(id) || record.to == Some(id))
        });
        let state = daemon.instances.status(account.id).state;
        let command = account.command();
        match state {
            InstanceState::Moving { .. } if is_there || is_on_its_way => {
                return Err(ApiError::new(
                    ErrorCode::DiskMoveInProgress,
                    "an account's Linux disk is being moved",
                )
                .with_param("account", command));
            }
            state if is_there && (state.is_active() || state == InstanceState::Deleting) => {
                return Err(ApiError::new(
                    ErrorCode::Busy,
                    "stop the accounts whose disks are there first",
                )
                .with_param("account", command));
            }
            _ => {}
        }
    }
    Ok(())
}

/// What the account does while it is stopped, such as an export, goes to the new path at once. A
/// start looks for the disk itself.
async fn point_runtime(daemon: &Daemon, account: InstanceId) {
    let handle = daemon.instances.get(account);
    let Some(real) = handle
        .as_ref()
        .and_then(|handle| handle.account())
        .and_then(|account| account.real())
    else {
        return;
    };
    if let Err(error) = real.find_disk().await {
        tracing::warn!(instance = %account, code = %error.code, "the account's disk was not found where it is now");
    }
}
