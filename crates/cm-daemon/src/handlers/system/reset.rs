//! `system.reset`: removes everything the user set up, as on a fresh install, but keeps the
//! downloaded components (Linux base images) and the record of the terminal commands, so `cm`
//! keeps working. It touches nothing outside the app's data folder but the accounts' own
//! `claudeN` links, their SSH access (the block in the user's SSH settings and the folder it
//! includes) and the app's own Keychain items (proxy passwords, the values of MCP servers
//! added in Claude Manager, SSH servers' passwords and keys, and the passwords of Claude
//! Desktop's keyrings in the accounts' Linux, voice input's keys). The copies of reports the
//! accounts' Claude sent go too, and so does the wallpaper.

use std::path::PathBuf;

use cm_model::Instance;
use cm_proto::{ApiError, ErrorCode, Event, RESET_CONFIRMATION, Removed, ResetParams};
use jiff::Timestamp;

use crate::daemon::Daemon;
use crate::errors::{Chain, api};
use crate::handlers::instances::{erase, move_aside};
use crate::handlers::proxies::forget_credentials;
use crate::instance::InstanceHandle;
use crate::{conversations, sharing, shortcuts, ssh_access, wallpaper};

/// Preferences that describe this Mac rather than the user's choices, as in backups; the
/// wallpaper, which backups also leave out, goes.
const KEPT_PREFERENCES: &[&str] = &["shortcuts"];

pub(crate) async fn reset(daemon: &Daemon, params: ResetParams) -> Result<(), ApiError> {
    if params.confirm != RESET_CONFIRMATION {
        return Err(ApiError::new(
            ErrorCode::ConfirmationMismatch,
            "the confirmation does not match",
        )
        .with_param("expected", RESET_CONFIRMATION));
    }
    let _paused = daemon.browsers.pause().await;
    let _proxy_settings = daemon.proxy_updates.write().await;
    let instances = daemon.store.call(|store| store.list_instances()).await?;
    daemon.browsers.close_all().await?;
    let stopped = stop_all(daemon, &instances).await?;
    let paused = futures::future::join_all(
        instances
            .iter()
            .map(|instance| conversations::pause_host_reads(daemon, instance.id)),
    )
    .await;
    let moved = match move_files_aside(daemon, &instances).await {
        Ok(moved) => moved,
        Err(error) => {
            give_back(&stopped, Vec::new()).await;
            return Err(error);
        }
    };
    drop(paused);
    let ids = instances
        .iter()
        .map(|instance| instance.id)
        .collect::<Vec<_>>();
    let hidden = daemon.store.call(|store| store.hidden_proxies()).await?;
    // The wallpaper's version goes with the other preferences, and its file right after.
    let wallpaper_update = daemon.wallpaper_updates.lock().await;
    let erased = {
        let _mcp_mutation = daemon.mcp.mutation().await;
        let _ssh_mutation = daemon.ssh_servers.mutation().await;
        let result = daemon
            .store
            .call(move |store| store.erase(&ids, KEPT_PREFERENCES))
            .await;
        if let Ok(erased) = &result {
            for id in &erased.mcp_servers {
                daemon.mcp.forget_secrets(id.clone()).await;
            }
            daemon.ssh_servers.erased(&erased.ssh_servers).await;
        }
        result
    };
    let erased = match erased {
        Ok(erased) => erased,
        Err(error) => {
            give_back(&stopped, moved).await;
            return Err(error);
        }
    };
    wallpaper::remove_file(daemon).await;
    drop(wallpaper_update);
    #[cfg(target_os = "macos")]
    daemon.browsers.retry_encryption_cleanup();
    daemon.local_services.forget_many(&erased.instances).await?;

    for (_, handle) in &stopped {
        handle.finish_delete(true);
    }
    let removed = instances
        .iter()
        .filter(|instance| erased.instances.contains(&instance.id));
    for instance in removed {
        daemon.instances.remove(instance.id);
        crate::streams::desktop::forget_keyring(&daemon.secrets, instance.id).await;
        daemon.desktop.forget(instance.id);
        shortcuts::account_removed(daemon, instance.slot).await;
        daemon
            .events
            .publish(Event::InstanceRemoved(Removed { id: instance.id }));
    }
    // An account created meanwhile survives; the store turned its LAN access off, and so does
    // its gateway.
    for handle in daemon.instances.all() {
        if let Some(account) = handle.account() {
            account.set_lan_access(false);
        }
    }
    ssh_access::accounts_changed(daemon).await;
    for id in &erased.instances {
        daemon.team.forget_quota(*id);
    }
    daemon.team.agents_erased().await;
    daemon.crew.erased().await;
    // Held chats were the accounts' too.
    daemon.chat_hosts.forget_all().await;
    for (_, trashed) in moved {
        tokio::task::spawn_blocking(move || erase(&trashed));
    }
    for id in &erased.proxies {
        forget_credentials(daemon, *id).await;
        if hidden.contains(id) {
            crate::hidden_proxy::forget(&daemon.secrets, *id).await;
        } else {
            daemon
                .events
                .publish(Event::ProxyRemoved(Removed { id: *id }));
        }
    }
    for id in &erased.folders {
        daemon
            .events
            .publish(Event::FolderRemoved(Removed { id: *id }));
    }
    forget_conversations(daemon).await;
    daemon.claude_reports.forget_all().await;
    crate::voice::forget(daemon).await;
    let preferences = daemon.store.call(|store| store.load_preferences()).await?;
    daemon.preferences.send_replace(preferences.clone());
    daemon
        .events
        .publish(Event::PrefsChanged(Box::new(preferences)));
    sharing::sync(daemon).await;
    tracing::info!(
        accounts = erased.instances.len(),
        proxies = erased.proxies.len(),
        folders = erased.folders.len(),
        "removed all data"
    );
    Ok(())
}

/// Stops every account and marks it as being deleted, so nothing starts it
/// again meanwhile. Fails with `busy`, changing nothing, while a backup is being restored or
/// an account deleted.
async fn stop_all(
    daemon: &Daemon,
    instances: &[Instance],
) -> Result<Vec<(Instance, InstanceHandle)>, ApiError> {
    let handles: Vec<(Instance, InstanceHandle)> = instances
        .iter()
        .filter_map(|instance| {
            let handle = daemon.instances.get(instance.id)?;
            Some((instance.clone(), handle))
        })
        .collect();
    let results =
        futures::future::join_all(handles.iter().map(|(_, handle)| handle.begin_delete())).await;
    let mut stopped = Vec::with_capacity(handles.len());
    let mut failure = None;
    for (entry, result) in handles.into_iter().zip(results) {
        match result {
            Ok(()) => stopped.push(entry),
            Err(error) => failure = failure.or(Some(error)),
        }
    }
    match failure {
        None => Ok(stopped),
        Some(error) => {
            give_back(&stopped, Vec::new()).await;
            Err(error)
        }
    }
}

/// Moves each account's files into the trash, to be erased once the database is changed.
async fn move_files_aside(
    daemon: &Daemon,
    instances: &[Instance],
) -> Result<Vec<(PathBuf, PathBuf)>, ApiError> {
    let stamp = Timestamp::now().as_millisecond();
    let mut moved = Vec::new();
    for instance in instances {
        let folder = daemon.paths.instance_dir(instance.id);
        let trashed = daemon
            .paths
            .trash_dir()
            .join(format!("{}-{stamp}", instance.id));
        match move_aside(folder.clone(), trashed.clone()).await {
            Ok(true) => moved.push((folder, trashed)),
            Ok(false) => {}
            Err(error) => {
                put_back(moved).await;
                return Err(error);
            }
        }
    }
    Ok(moved)
}

/// Undoes a reset that failed: the files go back and the accounts are usable again.
async fn give_back(stopped: &[(Instance, InstanceHandle)], moved: Vec<(PathBuf, PathBuf)>) {
    put_back(moved).await;
    for (_, handle) in stopped {
        handle.finish_delete(false);
    }
}

async fn put_back(moved: Vec<(PathBuf, PathBuf)>) {
    for (folder, trashed) in moved {
        if let Err(error) = move_aside(trashed, folder.clone()).await {
            tracing::error!(path = %folder.display(), code = %error.code, "could not put an account's files back");
        }
    }
}

/// The conversations the accounts pooled go with them; the folder is made again, empty.
async fn forget_conversations(daemon: &Daemon) {
    let folder = daemon.paths.conversations_dir();
    let trashed = daemon.paths.trash_dir().join(format!(
        "conversations-{}",
        Timestamp::now().as_millisecond()
    ));
    let cleared = tokio::task::spawn_blocking(move || {
        let is_moved = match std::fs::rename(&folder, &trashed) {
            Ok(()) => true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(error) => return Err(error),
        };
        cm_platform::create_private_dir(&folder).map_err(std::io::Error::other)?;
        Ok(is_moved.then_some(trashed))
    })
    .await
    .map_err(api);
    match cleared {
        Ok(Ok(Some(trashed))) => {
            tokio::task::spawn_blocking(move || erase(&trashed));
        }
        Ok(Ok(None)) => {}
        Ok(Err(error)) => {
            tracing::warn!(error = %Chain(&error), "could not clear the pooled conversations");
        }
        Err(error) => {
            tracing::warn!(code = %error.code, "could not clear the pooled conversations");
        }
    }
}
