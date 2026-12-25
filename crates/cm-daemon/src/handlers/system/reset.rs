//! `system.reset`: removes everything the user set up, as on a fresh install, but keeps the
//! downloaded components (Linux base images) and the record of the terminal commands, so `cm`
//! keeps working. It touches nothing outside the app's data folder but the accounts' own
//! `claudeN` links, their Linux disks in folders on other disks, with those folders if nothing is
//! left in them (disks that are away go when they are back: `crate::account_files`), their
//! SSH access (the block in the user's SSH settings and the folder it includes) and the app's own
//! Keychain items (proxy passwords, the values of MCP servers added in Claude Manager, SSH
//! servers' passwords and keys, and the passwords of Claude Desktop's keyrings in the accounts'
//! Linux, voice input's keys). The copies of reports the accounts' Claude sent go too, and so
//! does the wallpaper.

use cm_model::Instance;
use cm_proto::{ApiError, ErrorCode, Event, RESET_CONFIRMATION, Removed, ResetParams};
use jiff::Timestamp;

use crate::account_files::SetAside;
use crate::daemon::Daemon;
use crate::errors::{Chain, api};
use crate::handlers::instances::erase;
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
    let _proxy_settings = daemon.proxy_updates.write().await;
    let known = daemon.store.call(|store| store.list_instances()).await?;
    let stopped = stop_all(daemon, &known).await?;
    let paused = futures::future::join_all(
        known
            .iter()
            .map(|instance| conversations::pause_host_reads(daemon, instance.id)),
    )
    .await;
    let taken = async {
        // Again: a disk may have moved until its account was stopped.
        let (mut instances, hidden) = daemon
            .store
            .call(|store| Ok((store.list_instances()?, store.hidden_proxies()?)))
            .await?;
        instances.retain(|instance| known.iter().any(|before| before.id == instance.id));
        let aside = SetAside::take(daemon, &instances).await?;
        Ok::<_, ApiError>((instances, hidden, aside))
    };
    let (instances, hidden, aside) = match taken.await {
        Ok(taken) => taken,
        Err(error) => {
            give_back(&stopped);
            return Err(error);
        }
    };
    drop(paused);
    let ids = instances
        .iter()
        .map(|instance| instance.id)
        .collect::<Vec<_>>();
    // The wallpaper's version goes with the other preferences, and its file right after.
    let wallpaper_update = daemon.wallpaper_updates.lock().await;
    let erased = {
        let _mcp_mutation = daemon.mcp.mutation().await;
        let _ssh_mutation = daemon.ssh_servers.mutation().await;
        let result = aside
            .delete_rows(daemon, move |store| store.erase(&ids, KEPT_PREFERENCES))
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
            aside.put_back().await;
            give_back(&stopped);
            return Err(error);
        }
    };
    daemon.disk_locations.forget(&erased.disk_locations);
    wallpaper::remove_file(daemon).await;
    drop(wallpaper_update);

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
        shortcuts::account_changed(daemon, instance.slot).await;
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
    aside.erase(daemon, &erased.disk_locations);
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
    daemon.chat.sub_sessions.all_deleted();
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
            give_back(&stopped);
            Err(error)
        }
    }
}

/// Undoes a reset that failed: the accounts are usable again.
fn give_back(stopped: &[(Instance, InstanceHandle)]) {
    for (_, handle) in stopped {
        handle.finish_delete(false);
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
