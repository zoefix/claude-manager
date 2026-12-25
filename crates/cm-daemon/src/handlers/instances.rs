use std::io;
use std::path::{Path, PathBuf};

use cm_model::{
    Environment, HardwareArch, Instance, InstanceId, InstanceName, Locale, Provider, ProxyId,
    Timezone,
};
use cm_platform::create_private_dir;
use cm_proto::{
    ApiError, ClaudeVersionChange, DeleteInstance, ErrorCode, Event, InstancePatch, InstanceQuota,
    InstanceStatus, InstanceTarget, InstanceView, NewInstance, ProxyLocationChange, Removed,
    SessionInfo, StartInstance, StopAll, StopInstance, TaskLimitChange, UpdateInstance, provider,
};
use cm_store::{NewInstanceRecord, Region, RegionFollow};
use jiff::Timestamp;

use super::preferences::apply_resources;
use super::region_choice::{RegionChoice, chosen_timezone};
use crate::account_files::SetAside;
use crate::codex::CodexAccounts;
use crate::daemon::Daemon;
use crate::errors::{Chain, api, claude_version, claude_version_choice, internal, proxy_managed};
use crate::views::{self, instance_view};
use crate::{conversations, resolve, sharing, shortcuts, ssh_access};

pub(crate) async fn list(daemon: &Daemon) -> Result<Vec<InstanceView>, ApiError> {
    views::instance_views(daemon).await
}

pub(crate) async fn get(daemon: &Daemon, params: InstanceTarget) -> Result<InstanceView, ApiError> {
    let instance = resolve::instance(daemon, &params.instance).await?;
    Ok(instance_view(daemon, instance).await)
}

pub(crate) async fn create(daemon: &Daemon, params: NewInstance) -> Result<InstanceView, ApiError> {
    let name = InstanceName::parse(&params.name).map_err(api)?;
    let follow = follow_choice(params.follow_proxy_region, params.timezone.is_some())?;
    let timezone = match &params.timezone {
        Some(timezone) => chosen_timezone(timezone)?,
        // Nothing starts on it: where the proxy exits replaces it first. This computer's would
        // tell every page where the person is.
        None => Timezone::utc(),
    };
    let locale = Locale::parse(params.locale.as_deref().unwrap_or(Locale::DEFAULT)).map_err(api)?;
    let mut resources = daemon.preferences.borrow().default_resources;
    apply_resources(&mut resources, params.resources);
    resources.validate().map_err(api)?;
    let claude_version = claude_version_choice(params.claude_version.as_deref().unwrap_or(""))?;
    if !params.has_claude && !params.has_codex {
        return Err(ApiError::invalid_request(
            "an account has Claude, Codex, or both",
        ));
    }
    if claude_version.is_some() && !params.has_claude {
        return Err(provider::missing(Provider::Claude));
    }
    if let Some(proxy_id) = params.proxy_id {
        ensure_proxy_exists(daemon, proxy_id).await?;
    }
    // Created here first, even offline; the next sync registers it with the server.
    daemon.auth.require_signed_in()?;
    let id = InstanceId::generate();
    let created = daemon
        .store
        .call(move |store| {
            let profiles: Vec<_> = store
                .list_instances()?
                .into_iter()
                .map(|instance| instance.hardware)
                .collect();
            let hardware = match super::hardware::generate_new(&profiles, resources.memory_mib) {
                Ok(hardware) => hardware,
                Err(error) => return Ok(Err(error)),
            };
            // As saved, in the same step: the folder this daemon last heard of may be gone.
            let disk_location = store.load_preferences()?.new_account_disk_location;
            let record = NewInstanceRecord {
                id,
                name,
                color: params.color,
                proxy_id: params.proxy_id,
                environment: Environment { timezone, locale },
                resources,
                hardware,
                share_sessions: params.share_sessions,
                sync_host_sessions: params.sync_host_sessions,
                claude_version,
                disk_location,
                has_claude: params.has_claude,
                has_codex: params.has_codex,
                created_at: Timestamp::now(),
            };
            let created = store.create_instance(record).and_then(|created| {
                let region = Region {
                    follow,
                    ..Region::default()
                };
                store.update_with_region(&created, &region)
            });
            Ok(created.map_err(api))
        })
        .await
        .and_then(|created| created);
    let instance = created?;
    let folder = daemon.paths.instance_dir(instance.id);
    if let Err(error) = tokio::task::spawn_blocking(move || create_private_dir(&folder))
        .await
        .map_err(api)?
    {
        tracing::warn!(error = %Chain(&error), "could not create an account folder");
    }
    tracing::info!(instance = %instance.id, slot = instance.slot.get(), "created an account");
    daemon.auth.accounts_changed();
    daemon.instances.spawn(instance.clone());
    shortcuts::account_changed(daemon, instance.slot).await;
    sharing::sync(daemon).await;
    if let Some(proxy) = followed(&instance) {
        // So that the first start need not wait for it.
        daemon.regions.look_lately(proxy);
    }
    let view = instance_view(daemon, instance).await;
    daemon
        .events
        .publish(Event::InstanceChanged(Box::new(view.clone())));
    Ok(view)
}

/// Whether a new account follows its proxy: one without a time zone of its own does.
fn follow_choice(said: Option<bool>, has_timezone: bool) -> Result<RegionFollow, ApiError> {
    match said {
        Some(false) if !has_timezone => Err(ApiError::invalid_request(
            "an account that does not follow its proxy needs a timezone",
        )),
        Some(follows) => Ok(RegionFollow::said(Some(follows))),
        None => Ok(RegionFollow::said(Some(!has_timezone))),
    }
}

/// The proxy whose exit the account's time zone goes by.
fn followed(account: &Instance) -> Option<ProxyId> {
    account
        .proxy_id
        .filter(|_| account.follow_proxy_region != Some(false))
}

pub(crate) async fn update(
    daemon: &Daemon,
    params: UpdateInstance,
) -> Result<InstanceView, ApiError> {
    let id = params.id;
    let update_lock = daemon.instance_update_lock(id);
    let _updating = update_lock.lock().await;
    let (current, region) = daemon
        .store
        .call(move |store| store.region(id))
        .await?
        .ok_or_else(|| ApiError::not_found("account", id))?;
    let choice = RegionChoice::of(&params.patch);
    let mut updated = patched(daemon, &current, params.patch).await?;
    // The daemon's own changes while an account starts are in place before it is ready.
    if updated.environment != current.environment
        && daemon.instances.get(id).is_some_and(|handle| {
            let status = handle.status();
            status.state.is_active() && status.state != cm_proto::InstanceState::Running
        })
    {
        return Err(ApiError::new(
            ErrorCode::Busy,
            "wait until the account finishes starting or stopping before changing its environment",
        ));
    }
    if updated.resources.disk_gib != current.resources.disk_gib {
        ensure_disk_stays(daemon, &current)?;
    }
    choice.check(&region, &current)?;
    let region = choice.applied(&region, &current, &mut updated);
    apply_environment(daemon, &current, &updated).await?;
    let stored = save_update(&daemon.store, updated.clone(), region).await;
    let updated = match stored {
        Ok(updated) => updated,
        Err(error) => {
            if updated.environment != current.environment {
                undo_environment(daemon, &current).await;
            }
            return Err(error);
        }
    };
    // A new proxy, time zone, locale, or LAN access applies at once; resources, the machine
    // profile and the Claude Code release only at the next start once a boot took them (the
    // account's actor asks its runtime).
    let needs_restart = updated.resources != current.resources
        || updated.hardware != current.hardware
        || updated.claude_version != current.claude_version;
    if let Some(handle) = daemon.instances.get(id) {
        handle.config_changed(updated.clone(), needs_restart);
        if updated.proxy_id != current.proxy_id
            && let Some(account) = handle.account()
        {
            account.proxy_changed(&updated).await;
        }
        if updated.lan_access != current.lan_access
            && let Some(account) = handle.account()
        {
            account.set_lan_access(updated.lan_access);
        }
        if updated.build_place != current.build_place
            && let Some(account) = handle.account()
        {
            account.set_build_place(updated.build_place);
        }
    }
    daemon.regions.tell();
    let is_region_asked = choice.is_following()
        || updated.proxy_id != current.proxy_id
        || updated.proxy_location_override != current.proxy_location_override;
    if let Some(proxy) = followed(&updated).filter(|_| is_region_asked) {
        daemon.regions.look_lately(proxy);
    }
    if updated.share_sessions != current.share_sessions
        || updated.sync_host_sessions != current.sync_host_sessions
    {
        sharing::sync(daemon).await;
    }
    if updated.name != current.name {
        daemon.auth.rename_account(id, updated.name.as_str()).await;
    }
    if let Some(handle) = daemon.instances.get(id) {
        // So that the answer already says whether the change waits for a restart.
        handle.caught_up().await;
    }
    let view = instance_view(daemon, updated).await;
    daemon.instances.tell_changed(&view);
    Ok(view)
}

/// The size of a disk that is being copied to another place must not change.
fn ensure_disk_stays(daemon: &Daemon, instance: &Instance) -> Result<(), ApiError> {
    if let cm_proto::InstanceState::Moving { .. } = daemon.instances.status(instance.id).state {
        return Err(crate::disk_move::in_progress(instance.name.as_str()));
    }
    Ok(())
}

async fn save_update(
    store: &crate::store_handle::StoreHandle,
    saved: Instance,
    region: Region,
) -> Result<Instance, ApiError> {
    store
        .call(move |store| store.update_with_region(&saved, &region))
        .await
}

/// Applies settings before saving; a failure restores Linux's previous environment.
async fn apply_environment(
    daemon: &Daemon,
    current: &Instance,
    updated: &Instance,
) -> Result<(), ApiError> {
    if updated.environment == current.environment {
        return Ok(());
    }
    let Some(handle) = daemon.instances.get(updated.id) else {
        return Ok(());
    };
    let Some(account) = handle.account() else {
        return Ok(());
    };
    match account.set_environment(updated).await {
        Ok(()) => Ok(()),
        Err(error) => {
            undo_environment(daemon, current).await;
            Err(error)
        }
    }
}

/// Puts the account's previous time zone and locale back into its runtime.
async fn undo_environment(daemon: &Daemon, previous: &Instance) {
    let account = daemon
        .instances
        .get(previous.id)
        .and_then(|handle| handle.account().cloned());
    if let Some(account) = account
        && let Err(error) = account.set_environment(previous).await
    {
        tracing::warn!(instance = %previous.id, code = %error.code, "could not restore the previous time zone and locale");
    }
}

/// Whether it changes what only Claude goes by.
fn is_about_claude(patch: &InstancePatch) -> bool {
    patch.engine.is_some()
        || patch.claude_version.is_some()
        || patch.claude_options.is_some()
        || patch.sync_host_sessions.is_some()
        || patch.share_sessions.is_some()
}

async fn patched(
    daemon: &Daemon,
    current: &Instance,
    patch: InstancePatch,
) -> Result<Instance, ApiError> {
    if is_about_claude(&patch) {
        provider::require(current, Provider::Claude)?;
    }
    let mut updated = current.clone();
    // The one it has may be from before `codexN` was a command.
    if let Some(name) = &patch.name
        && name.trim() != current.name.as_str()
    {
        updated.name = InstanceName::parse(name).map_err(api)?;
    }
    if let Some(color) = patch.color {
        updated.color = color;
    }
    if let Some(proxy_id) = patch.proxy_id
        && current.proxy_id != Some(proxy_id)
    {
        if is_proxy_managed(daemon, current).await? {
            return Err(proxy_managed());
        }
        ensure_proxy_exists(daemon, proxy_id).await?;
        updated.proxy_id = Some(proxy_id);
    }
    if let Some(timezone) = &patch.timezone {
        updated.environment.timezone = chosen_timezone(timezone)?;
    }
    if let Some(locale) = &patch.locale {
        updated.environment.locale = Locale::parse(locale).map_err(api)?;
    }
    apply_resources(&mut updated.resources, patch.resources);
    updated
        .resources
        .validate_change(&current.resources)
        .map_err(api)?;
    if let Some(change) = patch.proxy_location_override {
        updated.proxy_location_override = match change {
            ProxyLocationChange::Auto => None,
            ProxyLocationChange::Set(value) => {
                // Its exit address is never shown, so it cannot be corrected by hand either.
                if is_proxy_managed(daemon, current).await? {
                    return Err(proxy_managed());
                }
                value.validate().map_err(api)?;
                Some(*value)
            }
        };
    }
    if let Some(sync) = patch.sync_host_sessions {
        updated.sync_host_sessions = sync;
    }
    if let Some(lan_access) = patch.lan_access {
        updated.lan_access = lan_access;
    }
    if let Some(engine) = patch.engine {
        updated.engine = engine;
    }
    if let Some(place) = patch.build_place {
        updated.build_place = place;
    }
    if let Some(change) = patch.claude_version {
        updated.claude_version = match change {
            ClaudeVersionChange::Latest => None,
            ClaudeVersionChange::Pin(text) => Some(claude_version(&text)?),
        };
    }
    if let Some(options) = patch.claude_options {
        // Sessions already running keep the flags they started with.
        updated.claude_options = crate::claude_launch::chosen(options, &current.claude_options)?;
    }
    if let Some(change) = patch.task_limit {
        // Work already running goes on; new work waits until there is room.
        updated.task_limit = match change {
            TaskLimitChange::Auto => None,
            TaskLimitChange::Set(limit) if cm_model::is_task_limit(limit) => Some(limit),
            TaskLimitChange::Set(_) => {
                return Err(ApiError::invalid_request(format!(
                    "taskLimit must be 1 to {}",
                    cm_model::MAX_TASK_LIMIT
                )));
            }
        };
    }
    if let Some(share) = patch.share_sessions {
        updated.share_sessions = share;
    }
    if let Some(order) = patch.sort_order {
        updated.sort_order = order;
    }
    let memory_changed = updated.resources.memory_mib != current.resources.memory_mib;
    if let Some(edit) = &patch.hardware {
        let mut seed = [0u8; 32];
        getrandom::fill(&mut seed)
            .map_err(|error| internal("no randomness for a hardware profile", &error))?;
        updated.hardware = updated.hardware.edited(edit, seed).map_err(api)?;
        if updated.hardware.arch != HardwareArch::host() {
            return Err(ApiError::invalid_request(
                "the machine profile does not match this host's architecture",
            ));
        }
    }
    if memory_changed {
        super::hardware::fit_memory(&mut updated.hardware, updated.resources.memory_mib)?;
    }
    updated.updated_at = Timestamp::now();
    Ok(updated)
}

/// Deletes an account after the user typed its command ([`Instance::command`]) to confirm.
pub(crate) async fn delete(daemon: &Daemon, params: DeleteInstance) -> Result<(), ApiError> {
    let id = params.id;
    let lock = daemon.instance_update_lock(id);
    let _guard = lock.lock().await;
    let instance = daemon
        .store
        .call(move |store| store.instance(id))
        .await?
        .ok_or_else(|| ApiError::not_found("account", id))?;
    let expected = instance.command();
    if params.confirm.trim() != expected {
        return Err(ApiError::new(
            ErrorCode::ConfirmationMismatch,
            "the confirmation does not match the account's command",
        )
        .with_param("expected", expected));
    }
    let handle = daemon
        .instances
        .get(id)
        .ok_or_else(|| ApiError::not_found("account", id))?;
    // Those with something kept between them, whose rows go with the account.
    let links = daemon
        .store
        .call(move |store| store.conversation_links(id))
        .await?;
    handle.begin_delete().await?;
    match remove_account(daemon, &instance, params.delete_proxy).await {
        Ok(()) => {
            daemon.team.forget_quota(id);
            daemon.chat_hosts.forget_account(id).await;
            let linked = links
                .into_iter()
                .flat_map(|link| [link.session, link.parent]);
            conversations::forget_between(daemon, id, linked.collect()).await;
            daemon.ssh_servers.account_removed(id).await;
            crate::streams::desktop::forget_keyring(&daemon.secrets, id).await;
            daemon.desktop.forget(id);
            handle.finish_delete(true);
            daemon.instances.remove(id);
            daemon.authorizations.forget(id);
            daemon.auth.remove_account(id).await;
            tracing::info!(instance = %id, "deleted an account");
            Ok(())
        }
        Err(error) => {
            handle.finish_delete(false);
            Err(error)
        }
    }
}

/// Moves the account's files out of the way, deletes its rows (folder access goes with them),
/// optionally deletes its now unused proxy, and tells everyone. The files are only erased
/// once the rows are gone, so a failure leaves the account intact.
async fn remove_account(
    daemon: &Daemon,
    instance: &Instance,
    delete_proxy: bool,
) -> Result<(), ApiError> {
    let id = instance.id;
    let (records, workspace) = daemon
        .store
        .call(move |store| Ok((store.list_folders()?, store.workspace(id)?)))
        .await?;
    // Its own folder stops being anyone's, even when it no longer sees it.
    let is_own = |path: &str| workspace.as_ref().is_some_and(|own| own.path == path);
    let affected_folders: Vec<_> = records
        .into_iter()
        .filter(|record| record.instances.contains(&id) || is_own(&record.folder.path))
        .map(|record| record.folder.id)
        .collect();
    let hidden_proxy = match instance.proxy_id {
        Some(proxy) => daemon
            .store
            .call(move |store| store.is_proxy_hidden(proxy))
            .await?
            .then_some(proxy),
        None => None,
    };
    let aside = {
        let _reads = conversations::pause_host_reads(daemon, id).await;
        SetAside::take(daemon, std::slice::from_ref(instance)).await?
    };
    daemon.crew.account_goes(id, instance.name.as_str()).await;
    // A hidden proxy always goes with its account.
    let deleted = aside
        .delete_rows(daemon, move |store| {
            store.delete_instance(id, delete_proxy || hidden_proxy.is_some())
        })
        .await;
    let deleted_proxy = match deleted {
        Ok(deleted_proxy) => deleted_proxy,
        Err(error) => {
            aside.put_back().await;
            return Err(error);
        }
    };
    aside.erase(daemon, &[]);
    shortcuts::account_changed(daemon, instance.slot).await;
    ssh_access::accounts_changed(daemon).await;

    daemon
        .events
        .publish(Event::InstanceRemoved(Removed { id }));
    if let Some(proxy_id) = deleted_proxy {
        super::proxies::forget_credentials(daemon, proxy_id).await;
        if hidden_proxy == Some(proxy_id) {
            crate::hidden_proxy::forget(&daemon.secrets, proxy_id).await;
        } else {
            daemon
                .events
                .publish(Event::ProxyRemoved(Removed { id: proxy_id }));
        }
    }
    for folder_id in affected_folders {
        if let Some(record) = daemon
            .store
            .call(move |store| store.folder(folder_id))
            .await?
        {
            let view = views::folder_view_of(daemon, record).await?;
            daemon.events.publish(Event::FolderChanged(view));
        }
    }
    Ok(())
}

/// Renames `from` to `to`; reports whether there was anything to move. Nothing of the daemon's
/// may keep a file in `from` open meanwhile ([`conversations::pause_host_reads`]).
pub(crate) async fn move_aside(from: PathBuf, to: PathBuf) -> Result<bool, ApiError> {
    let outcome = tokio::task::spawn_blocking(move || {
        match crate::folder_move::rename_when_free(&from, &to) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    })
    .await
    .map_err(api)?;
    outcome.map_err(|error| internal("could not move an account's files", &error))
}

/// Erases a trashed folder. Blocking.
pub(crate) fn erase(path: &Path) {
    if let Err(error) = std::fs::remove_dir_all(path) {
        tracing::warn!(path = %path.display(), error = %Chain(&error), "could not erase trashed files");
    }
}

pub(crate) async fn start(
    daemon: &Daemon,
    params: StartInstance,
) -> Result<InstanceStatus, ApiError> {
    let (_, handle) = resolve::handle(daemon, &params.instance).await?;
    handle.start(params.wait).await
}

pub(crate) async fn stop(
    daemon: &Daemon,
    params: StopInstance,
) -> Result<InstanceStatus, ApiError> {
    let (instance, handle) = resolve::handle(daemon, &params.instance).await?;
    if params.force {
        // Before the lock: a graceful stop holds it until it is done.
        handle.force_running_stop();
    }
    let lock = daemon.instance_update_lock(instance.id);
    let _guard = lock.lock().await;
    // A page that waited would start the account again.
    daemon.desktop.forget(instance.id);
    handle.stop(params.force).await
}

pub(crate) async fn restart(
    daemon: &Daemon,
    params: StartInstance,
) -> Result<InstanceStatus, ApiError> {
    let (instance, handle) = resolve::handle(daemon, &params.instance).await?;
    let lock = daemon.instance_update_lock(instance.id);
    let started = {
        let _guard = lock.lock().await;
        handle.stop(false).await?;
        handle.begin_start(params.wait)?
    };
    // Without the lock: the start may take it for the account's time zone.
    started.await
}

pub(crate) async fn stop_all(daemon: &Daemon, params: StopAll) -> Result<(), ApiError> {
    for wanted in daemon.desktop.wanted() {
        daemon.desktop.forget(wanted.instance);
    }
    let handles = daemon.instances.all();
    let stops = handles.iter().map(|handle| handle.stop(params.force));
    for result in futures::future::join_all(stops).await {
        result?;
    }
    Ok(())
}

pub(crate) async fn sessions(
    daemon: &Daemon,
    params: InstanceTarget,
) -> Result<Vec<SessionInfo>, ApiError> {
    let (_, handle) = resolve::handle(daemon, &params.instance).await?;
    handle.sessions().await
}

/// The account's usage as Claude Code last reported it, and beside it its Codex's as last read.
/// Asks nobody: every account's is shown at once, and each Codex that is asked keeps running for a
/// while.
pub(crate) async fn quota(
    daemon: &Daemon,
    params: InstanceTarget,
) -> Result<InstanceQuota, ApiError> {
    let account = resolve::instance(daemon, &params.instance).await?;
    let claude = if account.has_claude {
        daemon.crew.account_quota(account.id)
    } else {
        InstanceQuota::default()
    };
    Ok(InstanceQuota {
        codex: daemon.codex.quota(account.id),
        ..claude
    })
}

/// Whether the company manages the account's proxy: it is hidden, or the account is
/// company-managed (with or without a proxy).
async fn is_proxy_managed(daemon: &Daemon, account: &Instance) -> Result<bool, ApiError> {
    let (id, proxy) = (account.id, account.proxy_id);
    daemon
        .store
        .call(move |store| {
            let is_hidden = match proxy {
                Some(proxy) => store.is_proxy_hidden(proxy)?,
                None => false,
            };
            Ok(is_hidden || store.is_company_managed(id)?)
        })
        .await
}

/// A proxy the user may pick: one that exists and is not hidden.
async fn ensure_proxy_exists(daemon: &Daemon, id: ProxyId) -> Result<(), ApiError> {
    match daemon
        .store
        .call(move |store| Ok((store.proxy(id)?, store.is_proxy_hidden(id)?)))
        .await?
    {
        (Some(_), _) => Ok(()),
        (None, true) => Err(proxy_managed()),
        (None, false) => Err(ApiError::not_found("proxy", id)),
    }
}
