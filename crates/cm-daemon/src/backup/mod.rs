//! `backup.*`: settings backups. A backup is age-encrypted JSON (see [`format`]) holding the
//! accounts, proxy servers with their credentials, shared folders, and preferences. Restoring
//! one merges it into the configuration in a single transaction.

mod apply;
mod avatars;
mod crypto;
mod error;
pub(crate) mod file;
#[cfg(test)]
mod fixtures;
mod format;
mod plan;
mod validate;

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Arc;

use cm_model::{InstanceId, Proxy, ProxyCredentials, ProxyId};
use cm_platform::{FolderError, inspect_folder};
use cm_proto::{
    ApiError, BackupCreated, BackupSummary, CreateBackup, ErrorCode, Event, InstanceState,
    OpenBackup, RestoreReport,
};
use jiff::Timestamp;

use self::apply::Applied;
pub(crate) use self::crypto::WORK_FACTOR;
use self::error::BackupError;
use self::format::Payload;
use self::plan::{FolderScan, OnDisk};
use crate::daemon::Daemon;
use crate::errors::{Chain, api};
use crate::handlers::proxies::{forget_core, forget_socks_credentials};
use crate::shortcuts;
use crate::views::{self, instance_view};

/// Writes an encrypted backup of everything stored. Proxy credentials come from the
/// Keychain, which may ask the user first.
pub(crate) async fn create(
    daemon: &Daemon,
    params: CreateBackup,
) -> Result<BackupCreated, ApiError> {
    params.password.validate_new().map_err(api)?;
    let path = file::checked_path(&params.path)?;
    let overwrite = params.overwrite;
    if !overwrite {
        // Spares the user the wait for encryption; writing checks again at the very end.
        let checked = path.clone();
        if tokio::task::spawn_blocking(move || file::exists(&checked))
            .await
            .map_err(api)?
        {
            return Err(api(BackupError::Exists { path }));
        }
    }
    let settings = daemon
        .store
        .call(|store| apply::backup_settings(store))
        .await?;
    let (credentials, cores) = stored_secrets(daemon, &settings.proxies).await?;
    let pictures = {
        let instances = daemon.paths.instances_dir();
        let accounts = settings.instances.clone();
        tokio::task::spawn_blocking(move || avatars::collect(&instances, &accounts))
            .await
            .map_err(api)?
    };
    let mut payload = Payload::new(settings, credentials, cores, Timestamp::now()).map_err(api)?;
    payload.attach_avatars(pictures);
    let summary = payload.summary();
    let password = params.password;
    let work_factor = daemon.backup_work_factor;
    let target = path.clone();
    blocking(move || {
        let plaintext = format::encode(&payload)?;
        let sealed = crypto::seal(&plaintext, &password, work_factor)?;
        file::write(&target, &sealed, overwrite)
    })
    .await?;
    tracing::info!(
        path = %path.display(),
        accounts = summary.accounts.len(),
        proxies = summary.proxies,
        folders = summary.folders,
        "created a backup"
    );
    Ok(BackupCreated {
        path: params.path,
        summary,
    })
}

pub(crate) async fn inspect(params: OpenBackup) -> Result<BackupSummary, ApiError> {
    Ok(open(params).await?.summary())
}

/// Refused with `busy` while any account is up: restoring rewrites accounts, and none may
/// start until it is done.
pub(crate) async fn restore(
    daemon: &Daemon,
    params: OpenBackup,
) -> Result<RestoreReport, ApiError> {
    let backup = open(params).await?;
    let (backup, pictures) = tokio::task::spawn_blocking(move || {
        let pictures = avatars::decode(&backup);
        (backup, pictures)
    })
    .await
    .map_err(api)?;
    let scans = scan_folders(daemon, &backup).await?;
    let _browsers_paused = daemon.browsers.pause().await;
    let _proxy_settings = daemon.proxy_updates.write().await;
    let _paused = daemon.instances.pause_lifecycle().await;
    ensure_all_stopped(
        daemon.browsers.is_busy(),
        daemon
            .instances
            .all()
            .into_iter()
            .map(|handle| handle.status()),
    )?;
    let secrets = Arc::clone(&daemon.secrets);
    let now = Timestamp::now();
    let mut applied = daemon
        .store
        .call(move |store| apply::apply(store, secrets.as_ref(), &backup, &scans, now))
        .await??;
    avatars::place(daemon, &mut applied.instances, pictures).await;
    let restored_ids: Vec<_> = applied
        .instances
        .iter()
        .map(|instance| instance.id)
        .collect();
    daemon.local_services.forget_many(&restored_ids).await?;
    // A restored account starts without SSH access.
    crate::ssh_access::accounts_changed(daemon).await;
    announce(daemon, &applied).await;
    daemon.ports.rules_added();
    tracing::info!(
        accounts = applied.report.accounts.len(),
        created = applied.created.len(),
        proxies = applied.report.proxies.len(),
        folders = applied.report.folders.len(),
        "restored a backup"
    );
    Ok(applied.report)
}

/// Reads, decrypts, and checks a backup.
async fn open(params: OpenBackup) -> Result<Payload, ApiError> {
    params.password.validate().map_err(api)?;
    let path = file::checked_path(&params.path)?;
    let password = params.password;
    blocking(move || {
        let sealed = file::read(&path)?;
        let plaintext = crypto::open(&sealed, &password, file::MAX_FILE_LEN)?;
        format::decode(&plaintext)
    })
    .await
}

type StoredSecrets = (
    BTreeMap<ProxyId, ProxyCredentials>,
    BTreeMap<ProxyId, cm_proxy_link::CoreSpec>,
);

/// The credentials of every proxy that has some, and the node of every proxy that is not
/// SOCKS5. The Keychain may ask the user first.
async fn stored_secrets(daemon: &Daemon, proxies: &[Proxy]) -> Result<StoredSecrets, ApiError> {
    let with_credentials: Vec<ProxyId> = proxies
        .iter()
        .filter(|proxy| proxy.has_credentials)
        .map(|proxy| proxy.id)
        .collect();
    let with_cores: Vec<ProxyId> = proxies
        .iter()
        .filter(|proxy| !proxy.protocol.is_native())
        .map(|proxy| proxy.id)
        .collect();
    let secrets = Arc::clone(&daemon.secrets);
    tokio::task::spawn_blocking(move || {
        let mut credentials = BTreeMap::new();
        for id in with_credentials {
            match secrets.proxy_credentials(id).map_err(api)? {
                Some(found) => {
                    credentials.insert(id, found);
                }
                None => tracing::warn!(proxy = %id, "a proxy's stored credentials are missing; the backup leaves them out"),
            }
        }
        let mut cores = BTreeMap::new();
        for id in with_cores {
            // Without its node such a proxy can't be restored: the backup is refused.
            let spec = secrets
                .proxy_core(id)
                .map_err(api)?
                .and_then(|json| {
                    std::str::from_utf8(&json)
                        .ok()
                        .and_then(|json| cm_proxy_link::CoreSpec::from_json(json).ok())
                })
                .ok_or_else(|| {
                    ApiError::new(ErrorCode::KeychainFailed, "a proxy's settings are missing or invalid")
                })?;
            cores.insert(id, spec);
        }
        Ok::<_, ApiError>((credentials, cores))
    })
    .await
    .map_err(api)?
}

/// Looks at each backed-up folder's path on this Mac.
async fn scan_folders(
    daemon: &Daemon,
    backup: &Payload,
) -> Result<HashMap<String, FolderScan>, ApiError> {
    let paths: Vec<String> = backup
        .folders
        .iter()
        .map(|folder| folder.path.clone())
        .collect();
    let rules = daemon.folder_rules();
    tokio::task::spawn_blocking(move || {
        paths
            .into_iter()
            .map(|path| {
                let scan = FolderScan {
                    on_disk: on_disk(&path),
                    is_allowed: rules.check(&path).is_ok(),
                };
                (path, scan)
            })
            .collect()
    })
    .await
    .map_err(api)
}

fn on_disk(path: &str) -> OnDisk {
    match inspect_folder(Path::new(path)) {
        Ok(info) if info.path == path => OnDisk::Found(info.identity),
        Ok(_) | Err(FolderError::NotADirectory { .. } | FolderError::NotUtf8 { .. }) => {
            OnDisk::Changed
        }
        Err(FolderError::Missing { .. }) => OnDisk::Missing,
        Err(FolderError::AccessDenied { .. } | FolderError::Io { .. }) => OnDisk::Inaccessible,
    }
}

/// Live browsers, accounts, and sessions must stop before their settings can be restored.
fn ensure_all_stopped(
    has_active_browser: bool,
    statuses: impl IntoIterator<Item = cm_proto::InstanceStatus>,
) -> Result<(), ApiError> {
    let is_busy = has_active_browser
        || statuses.into_iter().any(|status| {
            status.sessions > 0
                || !matches!(
                    status.state,
                    InstanceState::Stopped | InstanceState::Failed { .. }
                )
        });
    if is_busy {
        return Err(ApiError::new(
            ErrorCode::Busy,
            "accounts or browsers are running; stop them before restoring a backup",
        ));
    }
    Ok(())
}

/// Brings everything else in line with the committed restore and tells every client.
async fn announce(daemon: &Daemon, applied: &Applied) {
    for id in &applied.stale_credentials {
        forget_socks_credentials(daemon, *id).await;
    }
    for id in &applied.stale_cores {
        forget_core(daemon, *id).await;
    }
    for proxy in &applied.proxies {
        daemon.events.publish(Event::ProxyChanged(proxy.clone()));
    }
    for instance in &applied.instances {
        match daemon.instances.get(instance.id) {
            Some(handle) if !applied.created.contains(&instance.id) => {
                handle.config_changed(instance.clone(), false);
                if let Some(account) = handle.account() {
                    // Restored accounts come back without LAN access, as the store wrote them.
                    account.set_lan_access(instance.lan_access);
                    // Every account is stopped, so this only keeps them for the next start.
                    if let Err(error) = account.set_environment(instance).await {
                        tracing::warn!(instance = %instance.id, code = %error.code, "could not keep the restored time zone and locale");
                    }
                }
            }
            _ => {
                prepare_account_folder(daemon, instance.id).await;
                daemon.instances.spawn(instance.clone());
                daemon.auth.accounts_changed();
                shortcuts::account_added(daemon, instance.slot).await;
            }
        }
        let view = instance_view(daemon, instance.clone()).await;
        daemon
            .events
            .publish(Event::InstanceChanged(Box::new(view)));
    }
    match views::folder_views(daemon, applied.folders.clone()).await {
        Ok(folders) => {
            for folder in folders {
                daemon.events.publish(Event::FolderChanged(folder));
            }
        }
        Err(error) => tracing::warn!(code = %error.code, "could not describe the restored folders"),
    }
    daemon.preferences.send_replace(applied.preferences.clone());
    daemon
        .events
        .publish(Event::PrefsChanged(Box::new(applied.preferences.clone())));
    crate::sharing::sync(daemon).await;
}

/// Where a new account keeps its files, as `instance.create` makes it.
async fn prepare_account_folder(daemon: &Daemon, id: InstanceId) {
    let folder = daemon.paths.instance_dir(id);
    let created = tokio::task::spawn_blocking(move || cm_platform::create_private_dir(&folder))
        .await
        .map_err(api);
    match created {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            tracing::warn!(error = %Chain(&error), "could not create an account folder");
        }
        Err(error) => tracing::warn!(code = %error.code, "could not create an account folder"),
    }
}

/// Runs backup work that blocks: files, encryption, and parsing.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, BackupError> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(api)?
        .map_err(api)
}

#[cfg(test)]
mod tests {
    use cm_proto::{ErrorCode, InstanceStatus};
    use jiff::Timestamp;

    use super::ensure_all_stopped;

    #[test]
    fn a_live_browser_blocks_restore_even_when_linux_and_sessions_are_stopped() {
        let stopped = InstanceStatus::stopped(Timestamp::UNIX_EPOCH);
        assert!(ensure_all_stopped(false, [stopped.clone()]).is_ok());
        let error = ensure_all_stopped(true, [stopped])
            .expect_err("a browser-only account still owns active settings");
        assert_eq!(error.code, ErrorCode::Busy);
    }
}
