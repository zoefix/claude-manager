mod avatar;
#[cfg(test)]
mod avatar_tests;
#[cfg(test)]
mod browser_commit_tests;
mod browser_import;
#[cfg(test)]
mod browser_import_network_tests;
#[cfg(test)]
mod browser_import_tests;
mod browser_metadata;
mod browser_paths;
#[cfg(test)]
mod cipher_tests;
mod codec;
#[cfg(test)]
mod codex_tests;
mod commit;
mod configuration;
#[cfg(test)]
mod copy_tests;
mod desktop_keyring;
#[cfg(test)]
mod desktop_keyring_tests;
#[cfg(test)]
mod disk_location_tests;
mod error;
mod files;
mod folders;
mod format;
#[cfg(test)]
mod front_node_tests;
#[cfg(test)]
mod front_proxy_tests;
mod leftovers;
mod pipeline;
mod progress;
#[cfg(test)]
mod project_references_tests;
#[cfg(test)]
mod proxy_archive_tests;
#[cfg(test)]
mod region_archive_tests;
#[cfg(all(test, target_os = "macos"))]
mod speed_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod transaction_tests;
mod workspace;

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use cm_instance::ExportFound;
use cm_model::BackupPassword;
use cm_proto::{
    AccountArchiveCreated, AccountArchiveImported, AccountArchiveSummary, ApiError,
    ArchiveOperation, ArchiveOperationTarget, ArchiveStage, BrowserLeftOut, CreateAccountArchive,
    ErrorCode, Event, InstanceState, OpenAccountArchive,
};
use tokio::sync::{Semaphore, SemaphorePermit};
use tokio_util::sync::CancellationToken;

use self::error::{ArchiveError, Context, Role, export_failure};
use self::files::Source;
use self::folders::{AccountFolders, OwnFolders};
use self::progress::Progress;

use crate::daemon::Daemon;
use crate::errors::api;

static ADMISSION: Semaphore = Semaphore::const_new(1);

fn admit() -> Result<SemaphorePermit<'static>, ApiError> {
    ADMISSION.try_acquire().map_err(|_| {
        ApiError::new(
            ErrorCode::Busy,
            "another full-account archive operation is active",
        )
    })
}

pub(crate) async fn create(
    daemon: Arc<Daemon>,
    params: CreateAccountArchive,
) -> Result<AccountArchiveCreated, ApiError> {
    let admission = admit()?;
    refuse_restricted(&daemon, params.instance_id)?;
    params.password.validate_new().map_err(api)?;
    let destination = Path::new(&params.path)
        .parent()
        .map(|folder| folder.display().to_string());
    let path = checked_path(&params.path, Role::Destination)
        .await
        .map_err(|error| naming_destination(error, destination.as_deref()))?;
    let token = daemon.shutdown.child_token();
    let registration = progress::register(params.operation.as_ref(), &token);
    let progress = Progress::new(
        &daemon.events,
        params.operation.clone(),
        vec![
            ArchiveStage::Preparing,
            ArchiveStage::Scanning,
            ArchiveStage::Writing,
            ArchiveStage::Verifying,
        ],
    );
    let created = tokio::spawn(async move {
        let _admission = admission;
        let _registration = registration;
        create_stopped(daemon, params, path, token, progress).await
    })
    .await
    .map_err(api)?
    .map_err(|error| naming_destination(error, destination.as_deref()));
    if let Err(error) = &created {
        tracing::warn!(code = ?error.code, error = %error.message, "account export did not finish");
    }
    created
}

/// The early check of an export: the account's Linux is, or was last seen, signed in to a
/// company-managed seat this user may not copy. The isolated worker checks again with what the
/// disk itself holds.
fn refuse_restricted(daemon: &Daemon, id: cm_model::InstanceId) -> Result<(), ApiError> {
    let copies = daemon.auth.copies();
    let live = daemon
        .instances
        .get(id)
        .and_then(|handle| handle.with_status(|status| status.signed_in_as.clone()));
    if copies.is_account_restricted(id) || live.is_some_and(|email| copies.is_restricted(&email)) {
        return Err(crate::seat_copies::refused());
    }
    Ok(())
}

/// Names the chosen folder in a failure that is about it, as its text needs.
fn naming_destination(error: ApiError, folder: Option<&str>) -> ApiError {
    match folder {
        Some(folder)
            if error.params.get("reason").map(String::as_str) == Some("archive_destination")
                && matches!(
                    error.code,
                    ErrorCode::FolderAccessDenied | ErrorCode::FolderMissing
                ) =>
        {
            error.with_param("path", folder)
        }
        _ => error,
    }
}

/// The stages an export goes through after preparing.
fn export_stages(linux: bool) -> Vec<ArchiveStage> {
    let mut stages = Vec::new();
    if linux {
        stages.extend([ArchiveStage::LinuxCopy, ArchiveStage::LinuxCheck]);
    }
    stages.extend([
        ArchiveStage::Scanning,
        ArchiveStage::Writing,
        ArchiveStage::Verifying,
    ]);
    stages
}

/// Shows the isolated worker's passes as the Linux stages.
fn linux_progress(progress: &Progress) -> cm_instance::ExportProgress {
    let progress = progress.clone();
    let current = std::sync::Mutex::new(None);
    Arc::new(move |phase, done, total| {
        let mut current = current
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *current != Some(phase) {
            *current = Some(phase);
            progress.stage(
                match phase {
                    cm_instance::ExportPhase::Copy => ArchiveStage::LinuxCopy,
                    cm_instance::ExportPhase::Check => ArchiveStage::LinuxCheck,
                },
                total,
            );
        }
        progress.total(total);
        progress.set(done);
    })
}

async fn create_stopped(
    daemon: Arc<Daemon>,
    params: CreateAccountArchive,
    path: PathBuf,
    token: CancellationToken,
    progress: Progress,
) -> Result<AccountArchiveCreated, ApiError> {
    let _proxy_settings = daemon.proxy_updates.read().await;
    let _barrier = daemon.instances.pause_lifecycle().await;
    ensure_stopped(&daemon, params.instance_id).await?;
    let update = daemon.instance_update_lock(params.instance_id);
    let _update = update.lock().await;
    let id = params.instance_id;
    let folders = AccountFolders::find(&daemon, id)
        .await?
        .ok_or_else(|| ApiError::not_found("account", id))?;
    let source = Source::of(&folders.dir);
    let own_folders = OwnFolders::of(&daemon);
    let secrets = Arc::clone(&daemon.secrets);
    let mut manifest = configuration::export(&daemon.store, secrets, id).await?;
    let mut manifest = {
        let root = source.root().to_owned();
        tokio::task::spawn_blocking(move || {
            avatar::pack(&mut manifest, &root);
            manifest
        })
        .await
        .map_err(api)?
    };
    let cost = daemon.backup_work_factor;
    let preparation_source = source.clone();
    let preparation_folders = own_folders.clone();
    let preparation_path = path.clone();
    let preparation_token = token.clone();
    let preparation_account = folders.dir.clone();
    let known_places = daemon.disk_locations.all();
    let staging = leftovers::staging(daemon.paths.data_dir());
    let notes = staging.clone();
    let prepared = tokio::task::spawn_blocking(move || {
        files::cancelled(&preparation_token)?;
        preparation_folders.refuse(&preparation_path)?;
        files::directory(preparation_source.root()).role(Role::AccountFiles)?;
        leftovers::make_room(&staging, preparation_account.location(), known_places);
        let Some(disk) = files::disk_path(&preparation_source, &preparation_token)? else {
            return Ok(None);
        };
        let workspace = workspace::create(&preparation_path, &preparation_account, &staging)
            .role(Role::Workspace)?;
        files::directory(workspace.path()).role(Role::Workspace)?;
        Ok::<_, ArchiveError>(Some((workspace, disk)))
    })
    .await
    .map_err(api)?;
    if prepared.is_err() {
        // A disk that goes away meanwhile fails in many ways, none of which says so.
        folders.check().await?;
    }
    let linux = prepared.map_err(export_failure)?;
    if linux.is_none() {
        folders.check_never_started().await?;
    }
    progress.plan(&export_stages(linux.is_some()));
    let (workspace, disk, claude_email) = match linux {
        None => (None, None, None),
        Some((workspace, disk_path)) => {
            let copied = copy_linux(
                &daemon,
                &folders,
                &params,
                workspace.path(),
                disk_path,
                &token,
                &progress,
            )
            .await;
            match copied {
                Ok((disk, claude_email)) => (Some(workspace), Some(disk), claude_email),
                Err(error) => {
                    // It takes as long as the disk it is on, which may not answer any more.
                    let _ = tokio::task::spawn_blocking(move || drop(workspace)).await;
                    return Err(error);
                }
            }
        }
    };
    // What the worker read, so an import elsewhere can refuse a seat its user may not copy.
    manifest.claude_email = claude_email;
    let written = tokio::task::spawn_blocking(move || {
        let _workspace = workspace;
        files::cancelled(&token)?;
        own_folders.refuse(&path)?;
        progress.stage(
            ArchiveStage::Scanning,
            files::scan_size(&source, disk.as_ref()),
        );
        manifest.entries = files::scan_with_disk(&source, disk.as_ref(), &token, &progress)?;
        codec::write_with_progress(
            &source,
            &path,
            &manifest,
            &params.password,
            params.overwrite,
            cost,
            &token,
            &progress,
            &notes,
        )?;
        Ok::<_, ArchiveError>(manifest.summary())
    })
    .await
    .map_err(api)?;
    if written.is_err() {
        folders.check().await?;
    }
    let summary = written.map_err(|error| {
        let error = export_failure(error);
        if error.code == ErrorCode::BackupFileExists {
            error.with_param("path", &params.path)
        } else {
            error
        }
    })?;
    Ok(AccountArchiveCreated {
        path: params.path,
        summary,
        left_out: BrowserLeftOut::default(),
    })
}

/// Has the isolated worker copy the Linux disk at `disk_path` into `workspace` without its
/// conversations: the copy, and the Claude account that Linux is signed in to.
async fn copy_linux(
    daemon: &Daemon,
    folders: &AccountFolders,
    params: &CreateAccountArchive,
    workspace: &Path,
    disk_path: PathBuf,
    token: &CancellationToken,
    progress: &Progress,
) -> Result<(files::DiskOverride, Option<String>), ApiError> {
    let copies = daemon.auth.copies();
    let gate = |found: ExportFound<'_>| match found {
        ExportFound::ClaudeSignIn(email) => email.is_none_or(|email| !copies.is_restricted(email)),
        ExportFound::CodexWorktrees(_) => params.without_codex_worktrees,
    };
    let account = daemon
        .instances
        .get(params.instance_id)
        .and_then(|handle| handle.account().cloned())
        .ok_or_else(|| {
            ApiError::new(
                ErrorCode::AccountArchiveUnsupported,
                "account runtime is unavailable",
            )
        })?;
    // The original disk's baseline is read while the worker copies its private clone; the copy is
    // checked against it again once the file is written.
    let baseline = {
        let token = token.clone();
        tokio::task::spawn_blocking(move || {
            files::snapshot(&disk_path, &token, &Progress::silent())
        })
    };
    progress.stage(ArchiveStage::LinuxCopy, 0);
    let exported = account
        .export_disk_without_sessions(
            workspace.to_owned(),
            token,
            Some(linux_progress(progress)),
            &gate,
        )
        .await;
    if exported.is_err() {
        // Stops the baseline early; the worker's own failure is what to report.
        token.cancel();
    }
    let original = baseline.await.map_err(api)?;
    if exported.is_err() || original.is_err() {
        // A disk that goes away meanwhile fails in many ways, none of which says so.
        folders.check().await?;
    }
    let exported = exported?;
    let original = original.map_err(export_failure)?;
    if exported.path != workspace.join("output/disk.img") {
        return Err(ApiError::internal("unexpected isolated export disk path"));
    }
    let claude_email = exported
        .claude_email
        .as_deref()
        .map(crate::monitoring::normalize_seat);
    let disk = files::DiskOverride {
        path: exported.path,
        original,
    };
    Ok((disk, claude_email))
}

pub(crate) async fn inspect(
    daemon: &Daemon,
    params: OpenAccountArchive,
) -> Result<AccountArchiveSummary, ApiError> {
    let admission = admit()?;
    params.password.validate().map_err(api)?;
    let named = naming_archive(&params.path);
    let path = checked_path(&params.path, Role::Archive)
        .await
        .map_err(&named)?;
    let token = daemon.shutdown.child_token();
    let registration = progress::register(params.operation.as_ref(), &token);
    let progress = Progress::new(
        &daemon.events,
        params.operation.clone(),
        vec![ArchiveStage::Reading],
    );
    let password = params.password.clone();
    let accept = accepting(daemon.auth.copies().restricted());
    tokio::task::spawn_blocking(move || {
        let _admission = admission;
        let _registration = registration;
        codec::read_accepting(&path, &password, None, &token, &progress, &accept)
            .map(|m| m.summary())
    })
    .await
    .map_err(api)?
    .map_err(ApiError::from)
    .map_err(&named)
}

pub(crate) async fn import(
    daemon: Arc<Daemon>,
    params: OpenAccountArchive,
) -> Result<AccountArchiveImported, ApiError> {
    let admission = admit()?;
    params.password.validate().map_err(api)?;
    let named = naming_archive(&params.path);
    let path = checked_path(&params.path, Role::Archive)
        .await
        .map_err(&named)?;
    import_with(
        daemon,
        admission,
        path,
        params.password.clone(),
        ImportOrigin::File,
        params.operation.clone(),
    )
    .await
    .map_err(&named)
}

/// Where a copy being imported comes from.
pub(crate) enum ImportOrigin {
    /// A file the person chose: checked against the company-managed seats they may not copy
    /// (`crate::seat_copies`).
    File,
    /// The company's delivery with this id: the company sent it, so it is never checked.
    Delivery(String),
}

/// Refuses, as soon as its manifest is read, a copy that names a seat in `restricted`. That is
/// all the address a copy names can do: it never lets anything through.
fn accepting(
    restricted: Option<Arc<crate::seat_copies::Restricted>>,
) -> impl Fn(&format::Manifest) -> error::Result<()> + Send + 'static {
    move |manifest| match (&restricted, &manifest.claude_email) {
        (Some(restricted), Some(email)) if restricted.contains(email) => {
            Err(ArchiveError::CopyRestricted)
        }
        _ => Ok(()),
    }
}

/// The right to run one archive operation; only one runs at a time.
pub(crate) type Admission = SemaphorePermit<'static>;

/// The right to run an archive operation now, or `busy` while another one runs.
pub(crate) fn try_admit() -> Result<Admission, ApiError> {
    admit()
}

/// Imports the copy at `path` (a file the daemon chose) as a new account, as `import` does;
/// from a delivery, the account is managed by that company delivery.
pub(crate) async fn import_admitted(
    daemon: Arc<Daemon>,
    admission: Admission,
    path: PathBuf,
    password: BackupPassword,
    origin: ImportOrigin,
) -> Result<AccountArchiveImported, ApiError> {
    import_with(daemon, admission, path, password, origin, None).await
}

async fn import_with(
    daemon: Arc<Daemon>,
    admission: Admission,
    path: PathBuf,
    password: BackupPassword,
    origin: ImportOrigin,
    operation: Option<ArchiveOperation>,
) -> Result<AccountArchiveImported, ApiError> {
    let (delivery, restricted) = match origin {
        ImportOrigin::File => (None, Some(daemon.auth.copies().restricted())),
        ImportOrigin::Delivery(id) => (Some(id), None),
    };
    let token = daemon.shutdown.child_token();
    let registration = progress::register(operation.as_ref(), &token);
    let progress = Progress::new(
        &daemon.events,
        operation,
        vec![ArchiveStage::Extracting, ArchiveStage::Finishing],
    );
    let importing = Arc::clone(&daemon);
    let imported = tokio::spawn(async move {
        let daemon = importing;
        let _admission = admission;
        let _registration = registration;
        let _proxy_settings = daemon.proxy_updates.read().await;
        let _barrier = daemon.instances.pause_lifecycle().await;
        let staging = daemon.paths.data_dir().join("account-archive-staging");
        let extraction_token = token.clone();
        let extraction_progress = progress.clone();
        let accept = accepting(restricted.clone().flatten());
        let (stage, mut manifest) = tokio::task::spawn_blocking(move || {
            let token = extraction_token;
            files::make_directory(&staging).role(Role::Workspace)?;
            files::directory(&staging).role(Role::Workspace)?;
            let stage = tempfile::Builder::new()
                .prefix("import-")
                .tempdir_in(&staging)
                .role(Role::Workspace)?;
            files::make_directory(&stage.path().join("account")).role(Role::Workspace)?;
            let manifest = codec::read_accepting(
                &path,
                &password,
                Some(&stage.path().join("account")),
                &token,
                &extraction_progress,
                &accept,
            )?;
            files::cancelled(&token)?;
            Ok::<_, ArchiveError>((stage, manifest))
        })
        .await
        .map_err(api)?
        .map_err(ApiError::from)?;
        browser_import::prepare(&mut manifest, stage.path(), &token).await?;
        progress.stage(ArchiveStage::Finishing, 0);
        let mut manifest = {
            let account = stage.path().join("account");
            tokio::task::spawn_blocking(move || {
                avatar::unpack(&mut manifest, &account);
                manifest
            })
            .await
            .map_err(api)?
        };
        let network_mac = if manifest
            .entries
            .iter()
            .any(|entry| entry.path == files::DISK)
        {
            let directory = stage.path().join("account");
            let id = manifest.instance.id;
            Some(
                tokio::task::spawn_blocking(move || {
                    cm_instance::recorded_network_mac(&directory, id.as_uuid())
                        .map_err(|_| ArchiveError::Invalid("invalid Linux network identity"))?
                        .ok_or(ArchiveError::Invalid("missing Linux network identity"))
                })
                .await
                .map_err(api)??,
            )
        } else {
            None
        };
        if manifest.legacy_hardware_missing {
            let existing = daemon.store.call(|store| store.list_instances()).await?;
            hydrate_legacy_hardware(&mut manifest, &existing, network_mac.as_deref())?;
        } else if let Some(mac) = network_mac {
            manifest.instance.hardware.nic.mac = mac;
        }
        manifest
            .instance
            .hardware
            .validate()
            .map_err(|_| ArchiveError::Invalid("invalid hardware profile"))?;
        ensure_stopped(&daemon, manifest.instance.id).await?;
        // Every copy from a file is watched for as long as the account exists, whatever it
        // names (it was refused above if it names a restricted seat).
        let watch = restricted.is_some().then(|| manifest.claude_email.clone());
        let instances = daemon.paths.instances_dir();
        let secrets = Arc::clone(&daemon.secrets);
        let watched = watch.clone();
        let applied = daemon
            .store
            .call(move |store| {
                let marks = match (&delivery, &watched) {
                    (Some(delivery), _) => commit::Marks::Delivery(delivery),
                    (None, Some(email)) => commit::Marks::Watch(email.as_deref()),
                    (None, None) => commit::Marks::None,
                };
                Ok(files::cancelled(&token).and_then(|()| {
                    commit::apply_for(store, secrets.as_ref(), &instances, stage, manifest, marks)
                }))
            })
            .await?
            .map_err(ApiError::from)?;
        let instance = applied.instance;
        if let Some(email) = watch {
            daemon.auth.copies().watch(instance.id, email);
        }
        if let Some(proxy) = applied.proxy {
            daemon.regions.way_changed([&proxy.id]);
            daemon.events.publish(Event::ProxyChanged(proxy));
        }
        daemon.instances.spawn(instance.clone());
        if instance.has_codex {
            daemon.codex.came_in_a_copy(&daemon, instance.id);
        }
        daemon.ports.rules_added();
        // The next sync registers it with the server.
        daemon.auth.accounts_changed();
        crate::shortcuts::account_changed(&daemon, instance.slot).await;
        // An imported account starts without SSH access, whatever its source had.
        crate::ssh_access::accounts_changed(&daemon).await;
        daemon.events.publish(Event::InstanceChanged(Box::new(
            crate::views::instance_view(&daemon, instance.clone()).await,
        )));
        Ok::<_, ApiError>(AccountArchiveImported {
            id: instance.id,
            name: instance.name,
            slot: instance.slot,
            external_folders: applied.external_folders,
        })
    })
    .await
    .map_err(api)??;
    // Only now, when nothing above is held: a move waits for all of it.
    let place = daemon.preferences.borrow().new_account_disk_location;
    if place.is_some() {
        crate::disk_move::begin(&daemon, imported.id, place).await;
    }
    Ok(imported)
}

fn hydrate_legacy_hardware(
    manifest: &mut format::Manifest,
    existing: &[cm_model::Instance],
    network_mac: Option<&str>,
) -> Result<(), ApiError> {
    if !manifest.legacy_hardware_missing {
        return Ok(());
    }
    let taken_presets: Vec<_> = existing
        .iter()
        .map(|instance| instance.hardware.preset.clone())
        .collect();
    let taken_macs: Vec<_> = existing
        .iter()
        .map(|instance| instance.hardware.nic.mac.clone())
        .collect();
    manifest.instance.hardware = crate::handlers::hardware::generate(
        &taken_presets,
        &taken_macs,
        manifest.instance.resources.memory_mib,
    )?;
    if let Some(mac) = network_mac {
        manifest.instance.hardware.nic.mac = mac.to_owned();
    }
    manifest.legacy_hardware_missing = false;
    Ok(())
}

/// Names the archive file in a failure that is about it, as its text needs.
fn naming_archive(path: &str) -> impl Fn(ApiError) -> ApiError + '_ {
    move |error| {
        if error.params.get("reason").map(String::as_str) != Some("archive_file") {
            return error;
        }
        let name = Path::new(path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        error.with_param("path", path).with_param("reference", name)
    }
}

async fn checked_path(value: &str, role: Role) -> Result<PathBuf, ApiError> {
    let value = value.to_owned();
    tokio::task::spawn_blocking(move || check_path(&value, role))
        .await
        .map_err(api)?
}

fn check_path(value: &str, role: Role) -> Result<PathBuf, ApiError> {
    let path = Path::new(value);
    if value.len() > 4096
        || value.chars().any(char::is_control)
        || value
            .split(['/', '\\'])
            .any(|part| matches!(part, "." | ".."))
        || !path.is_absolute()
        || path.file_name().is_none()
        || path
            .components()
            .any(|part| matches!(part, Component::CurDir | Component::ParentDir))
    {
        return Err(ApiError::invalid_request(
            "an absolute archive file path without dot steps is required",
        ));
    }
    let parent = path
        .parent()
        .ok_or_else(|| ApiError::invalid_request("archive parent directory is missing"))?;
    let canonical = std::fs::canonicalize(parent)
        .role(role)
        .map_err(ApiError::from)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        for ancestor in parent.ancestors() {
            let metadata = std::fs::symlink_metadata(ancestor)
                .role(role)
                .map_err(ApiError::from)?;
            if metadata.file_attributes() & 0x400 != 0 {
                return Err(ApiError::invalid_request(
                    "archive directory contains a reparse point",
                ));
            }
        }
        let name = path
            .file_name()
            .ok_or_else(|| ApiError::invalid_request("missing archive file name"))?;
        Ok(canonical.join(name))
    }
    #[cfg(not(windows))]
    {
        if canonical != parent {
            return Err(ApiError::invalid_request(
                "archive directory must use its canonical path",
            ));
        }
        Ok(path.to_owned())
    }
}

async fn ensure_stopped(daemon: &Daemon, id: cm_model::InstanceId) -> Result<(), ApiError> {
    let status = daemon.instances.status(id);
    match status.state {
        InstanceState::Stopped | InstanceState::Failed { .. } if status.sessions == 0 => Ok(()),
        // Nothing runs that could be stopped.
        InstanceState::Moving { .. } => {
            let account = crate::resolve::instance(daemon, &id.to_string()).await?;
            Err(crate::disk_move::in_progress(account.name.as_str()))
        }
        _ => Err(ApiError::new(
            ErrorCode::Busy,
            "stop this account before copying it",
        )),
    }
}

/// `account.archive.cancel`.
pub(crate) fn cancel(target: &ArchiveOperationTarget) -> Result<(), ApiError> {
    progress::cancel(&target.operation)
}

pub(crate) fn recover(
    store: &cm_store::Store,
    secrets: &dyn cm_platform::SecretStore,
    data: &Path,
) -> std::io::Result<()> {
    #[cfg(windows)]
    workspace::discard_conversions(data);
    leftovers::clear_at_start(store, data);
    commit::recover(store, secrets, data).map_err(std::io::Error::other)
}
