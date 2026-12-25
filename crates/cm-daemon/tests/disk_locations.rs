//! Accounts whose Linux disk is in a folder on another disk (`docs/data-model.md`): only the
//! disk is there, nothing is made anywhere while that disk is away, and Linux never sees the
//! folder. The accounts run on cm-instance's fake hypervisor.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

use cm_client::Client;
use cm_daemon::Endpoints;
use cm_model::{BackupPassword, DiskLocationId, InstanceId};
use cm_platform::Paths;
use cm_proto::{
    AccountArchiveCreated, AddFolder, ApiError, ArchiveOperation, ArchiveOperationTarget,
    CreateAccountArchive, DiskMissingCause, DiskMoveOutcome, ErrorCode, Event, InstanceState,
    InstanceStatus, InstanceTarget, OpenAccountArchive, method,
};
use cm_store::{DiskMoveRecord, DiskMoveStep, Store};
use common::disks::{Disk, start, stop, tree, with_work_on};
use common::real::{RealDaemon, exit_ip_service, until};
use common::{TestDaemon, WAIT, canonical, create_instance, next_event};
use tempfile::TempDir;
use uuid::Uuid;

/// One copy is made or read at a time in the whole process, which these tests share.
static COPIES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn password() -> BackupPassword {
    BackupPassword::from("portable account password".to_owned())
}

/// Exports an account to `copy.cmaccount` in `folder`.
async fn export(
    client: &Client,
    id: InstanceId,
    folder: &Path,
) -> Result<AccountArchiveCreated, ApiError> {
    export_as(client, id, folder, None).await
}

/// The same, as an `operation` that can be cancelled.
async fn export_as(
    client: &Client,
    id: InstanceId,
    folder: &Path,
    operation: Option<ArchiveOperation>,
) -> Result<AccountArchiveCreated, ApiError> {
    let _only = COPIES.lock().await;
    client
        .call::<method::AccountArchiveCreate>(CreateAccountArchive {
            instance_id: id,
            path: folder.join("copy.cmaccount").to_str().unwrap().into(),
            password: password(),
            overwrite: false,
            without_browser: false,
            without_codex_worktrees: false,
            operation,
        })
        .await
}

/// The status of "Work" once it is `as_wanted`.
async fn work_becomes(
    client: &Client,
    as_wanted: impl Fn(&InstanceStatus) -> bool,
) -> InstanceStatus {
    let started = std::time::Instant::now();
    loop {
        let shown = client
            .call::<method::InstanceGet>(InstanceTarget {
                instance: "Work".into(),
            })
            .await
            .unwrap();
        if as_wanted(&shown.status) {
            return shown.status;
        }
        assert!(started.elapsed() < WAIT, "{:?}", shown.status);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

/// Connects the disk of "Work" again and waits until the daemon has seen that it is back: a
/// start takes what a look under way finds, which may have begun before.
async fn connect_again(client: &Client, disk: &Disk) {
    work_becomes(client, |status| status.disk_missing.is_some()).await;
    disk.connect();
    work_becomes(client, |status| status.disk_missing.is_none()).await;
}

/// Starting fails, names the folder and leaves everything as it was.
async fn refuses_to_start(daemon: &RealDaemon, client: &Client, disk: &Disk) {
    let accounts = daemon.daemon.paths.instances_dir();
    let computer = disk.mounted.parent().unwrap();
    let before = (
        tree(&accounts),
        tree(computer),
        daemon.hypervisor.launches(),
    );

    let error = start(client).await.unwrap_err();

    assert_eq!(error.code, ErrorCode::DiskMissing);
    assert_eq!(error.param("account"), Some("claude1"));
    assert_eq!(error.param("path"), Some(disk.location.path.as_str()));
    assert_eq!(error.param("reason"), Some("folder_missing"));
    let after = (
        tree(&accounts),
        tree(computer),
        daemon.hypervisor.launches(),
    );
    assert_eq!(after, before);
}

#[tokio::test]
async fn only_the_disk_of_an_account_is_in_the_folder() {
    let disk = Disk::new();
    let (daemon, client, id) = with_work_on(&disk).await;
    let own = daemon.daemon.paths.instance_dir(id);

    assert_eq!(start(&client).await.unwrap().state, InstanceState::Running);

    let there = disk.folder().join(id.to_string());
    assert!(there.join("disk.img").is_file());
    assert!(there.join("seed.img").is_file());
    assert_eq!(
        std::fs::metadata(&there).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert!(own.join("instance.json").is_file());
    assert!(own.join("keys").is_dir());
    assert!(!own.join("vm").exists());

    stop(&client).await;
    let made = std::fs::metadata(there.join("disk.img")).unwrap();
    assert_eq!(start(&client).await.unwrap().state, InstanceState::Running);
    let used = std::fs::metadata(there.join("disk.img")).unwrap();
    assert_eq!(used.ino(), made.ino(), "the next start uses the same disk");
    daemon.stop().await;
}

#[tokio::test]
async fn a_first_start_makes_nothing_until_the_disk_is_there() {
    let disk = Disk::new();
    let (daemon, client, id) = with_work_on(&disk).await;
    disk.disconnect();
    refuses_to_start(&daemon, &client, &disk).await;

    connect_again(&client, &disk).await;
    assert_eq!(start(&client).await.unwrap().state, InstanceState::Running);
    assert!(
        disk.folder()
            .join(id.to_string())
            .join("disk.img")
            .is_file()
    );
    daemon.stop().await;
}

#[tokio::test]
async fn an_account_whose_disk_is_away_never_gets_a_new_one() {
    let disk = Disk::new();
    let (daemon, client, id) = with_work_on(&disk).await;
    start(&client).await.unwrap();
    stop(&client).await;
    let image = disk.folder().join(id.to_string()).join("disk.img");
    let made = std::fs::metadata(&image).unwrap().ino();

    disk.disconnect();
    refuses_to_start(&daemon, &client, &disk).await;
    // Another disk mounted at the same place, with a folder of the same name.
    std::fs::create_dir(&disk.mounted).unwrap();
    cm_platform::create_private_dir(disk.folder()).unwrap();
    refuses_to_start(&daemon, &client, &disk).await;
    std::fs::remove_dir_all(&disk.mounted).unwrap();

    connect_again(&client, &disk).await;
    assert_eq!(start(&client).await.unwrap().state, InstanceState::Running);
    assert_eq!(std::fs::metadata(&image).unwrap().ino(), made);
    daemon.stop().await;
}

#[tokio::test]
async fn an_account_shows_why_its_disk_is_away_until_it_is_back() {
    let disk = Disk::new();
    let (daemon, client, id) = with_work_on(&disk).await;
    start(&client).await.unwrap();
    stop(&client).await;
    disk.disconnect();
    refuses_to_start(&daemon, &client, &disk).await;

    let away = work_becomes(&client, |status| status.disk_missing.is_some()).await;
    let missing = away.disk_missing.unwrap();
    assert_eq!(missing.path, disk.location.path);
    assert_eq!(missing.cause, DiskMissingCause::FolderMissing);
    assert!(matches!(away.state, InstanceState::Failed { .. }));

    // Nobody asks for it.
    disk.connect();
    let back = work_becomes(&client, |status| status.disk_missing.is_none()).await;
    assert_eq!(back.state, InstanceState::Stopped);
    assert_eq!(back.last_error, None);
    assert_eq!(start(&client).await.unwrap().state, InstanceState::Running);
    let own = daemon.daemon.paths.instance_dir(id);
    assert!(!own.join("vm").exists(), "never made in the data folder");
    daemon.stop().await;
}

#[tokio::test]
async fn an_account_whose_files_are_gone_from_its_folder_never_gets_new_ones() {
    let disk = Disk::new();
    let (daemon, client, id) = with_work_on(&disk).await;
    start(&client).await.unwrap();
    stop(&client).await;
    let (there, aside) = (
        disk.folder().join(id.to_string()),
        disk.mounted.join("aside"),
    );
    std::fs::rename(&there, &aside).unwrap();
    refuses_to_start(&daemon, &client, &disk).await;
    work_becomes(&client, |status| status.disk_missing.is_some()).await;

    std::fs::rename(&aside, &there).unwrap();
    work_becomes(&client, |status| {
        status.disk_missing.is_none() && status.state == InstanceState::Stopped
    })
    .await;
    assert_eq!(start(&client).await.unwrap().state, InstanceState::Running);
    daemon.stop().await;
}

/// Records that the account's disk moved from the data folder to `disk`.
fn record_move(disk: &Disk, paths: &Paths, id: InstanceId) {
    let mut store = Store::open(&paths.state_db()).unwrap();
    store.add_disk_location(&disk.location).unwrap();
    let move_id = Uuid::new_v4();
    let record = DiskMoveRecord {
        instance: id,
        move_id,
        from: None,
        to: Some(disk.location.id),
        step: DiskMoveStep::Switching,
        started_at: jiff::Timestamp::now(),
        total_bytes: None,
        error: None,
    };
    store.begin_disk_move(&record).unwrap();
    store.switch_disk(id, move_id).unwrap();
    store.end_disk_move(id, move_id).unwrap();
}

/// As when the copy of the database that an upgrade keeps is put back after a move.
#[tokio::test]
async fn an_older_database_neither_replaces_a_moved_disk_nor_loses_it() {
    let endpoints = || Endpoints {
        exit_ip: exit_ip_service(),
        ..Endpoints::unchecked()
    };
    let disk = Disk::new();
    let (daemon, client, ids) = RealDaemon::with_ready_accounts(&["Work"]).await;
    let id = ids[0];
    start(&client).await.unwrap();
    stop(&client).await;
    drop(client);
    let own = daemon.daemon.paths.instance_dir(id);
    let image = disk.account(id).join("disk.img");
    let made = std::fs::metadata(own.join("vm/disk.img")).unwrap().ino();

    // The disk is on the other disk by now, and the database does not know.
    let daemon = daemon
        .restart_after(endpoints(), |_| {
            std::fs::rename(own.join("vm"), disk.account(id)).unwrap();
        })
        .await;
    let client = daemon.client().await;
    let before = tree(&disk.mounted);
    let error = start(&client).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::VmStartFailed);
    assert!(!own.join("vm").exists());
    assert_eq!(tree(&disk.mounted), before);
    assert_eq!(daemon.hypervisor.launches(), 1);
    drop(client);

    let daemon = daemon
        .restart_after(endpoints(), |paths| record_move(&disk, paths, id))
        .await;
    let client = daemon.client().await;
    assert_eq!(start(&client).await.unwrap().state, InstanceState::Running);
    assert_eq!(std::fs::metadata(&image).unwrap().ino(), made);
    daemon.stop().await;
}

/// Exporting fails, names the folder and leaves everything as it was, without a file.
async fn refuses_to_export(daemon: &RealDaemon, client: &Client, disk: &Disk, id: InstanceId) {
    let output = TempDir::new().unwrap();
    let accounts = daemon.daemon.paths.instances_dir();
    let computer = disk.mounted.parent().unwrap();
    let before = (tree(&accounts), tree(computer));

    let error = export(client, id, &canonical(output.path()))
        .await
        .unwrap_err();

    assert_eq!(error.code, ErrorCode::DiskMissing);
    assert_eq!(error.param("path"), Some(disk.location.path.as_str()));
    assert!(error.param("account").is_some());
    assert_eq!(std::fs::read_dir(output.path()).unwrap().count(), 0);
    assert_eq!((tree(&accounts), tree(computer)), before);
}

#[tokio::test]
async fn an_account_whose_disk_is_away_is_never_exported_without_it() {
    let disk = Disk::new();
    let (daemon, client, id) = with_work_on(&disk).await;
    start(&client).await.unwrap();
    stop(&client).await;
    let image = disk.account(id).join("disk.img");
    let made = std::fs::metadata(&image).unwrap().ino();

    disk.disconnect();
    refuses_to_export(&daemon, &client, &disk, id).await;
    // Another disk mounted at the same place, with a folder of the same name.
    std::fs::create_dir(&disk.mounted).unwrap();
    cm_platform::create_private_dir(disk.folder()).unwrap();
    refuses_to_export(&daemon, &client, &disk, id).await;
    std::fs::remove_dir_all(&disk.mounted).unwrap();
    disk.connect();
    // The folder is back, but what it held for this account is gone.
    let elsewhere = disk.mounted.join("elsewhere");
    std::fs::rename(disk.account(id), &elsewhere).unwrap();
    refuses_to_export(&daemon, &client, &disk, id).await;
    std::fs::rename(&elsewhere, disk.account(id)).unwrap();

    assert_eq!(start(&client).await.unwrap().state, InstanceState::Running);
    assert_eq!(std::fs::metadata(&image).unwrap().ino(), made);
    daemon.stop().await;
}

#[tokio::test]
async fn an_export_works_beside_the_disk_and_leaves_nothing_there() {
    let disk = Disk::new();
    let (daemon, client, id) = with_work_on(&disk).await;
    start(&client).await.unwrap();
    stop(&client).await;
    let before = tree(disk.folder());
    let staging = daemon
        .daemon
        .paths
        .data_dir()
        .join("account-archive-export");
    let output = TempDir::new().unwrap();
    let folder = canonical(output.path());
    let launches = daemon.hypervisor.launches();
    let operation = ArchiveOperation::try_from("export".to_owned()).unwrap();

    // The worker that copies the disk waits for its Linux until the export is cancelled.
    daemon.hypervisor.behavior.lock().unwrap().ssh_never = true;
    let meanwhile = async {
        until(|| daemon.hypervisor.launches() > launches).await;
        let shared: Vec<_> = daemon.last_vm().share_sets.lock().unwrap()[0]
            .0
            .values()
            .map(|share| share.host_path.clone())
            .collect();
        let has_folder = std::fs::read_dir(&staging)
            .unwrap()
            .any(|entry| entry.unwrap().file_type().unwrap().is_dir());
        let private = tree(disk.folder())
            .into_iter()
            .find(|path| path.parent() == Some(disk.folder()) && !before.contains(path))
            .map(|made| std::fs::metadata(made).unwrap().permissions().mode() & 0o777);
        client
            .call::<method::AccountArchiveCancel>(ArchiveOperationTarget {
                operation: operation.clone(),
            })
            .await
            .unwrap();
        (shared, has_folder, private)
    };
    let (cancelled, (shared, has_folder, private)) = tokio::join!(
        export_as(&client, id, &folder, Some(operation.clone())),
        meanwhile
    );

    assert_eq!(cancelled.unwrap_err().code, ErrorCode::Cancelled);
    assert!(!shared.is_empty());
    for path in shared {
        assert!(path.starts_with(disk.folder()), "{}", path.display());
        assert!(!path.starts_with(disk.account(id)), "{}", path.display());
    }
    assert!(!has_folder, "nothing is copied to the data folder");
    assert_eq!(private, Some(0o700));
    assert_eq!(tree(disk.folder()), before);
    assert_eq!(std::fs::read_dir(&staging).unwrap().count(), 0);

    // The fake Linux has no tools to copy a disk with.
    daemon.hypervisor.behavior.lock().unwrap().ssh_never = false;
    export(&client, id, &folder).await.unwrap_err();
    assert_eq!(tree(disk.folder()), before);
    assert_eq!(std::fs::read_dir(&staging).unwrap().count(), 0);
    daemon.stop().await;
}

#[tokio::test]
async fn a_start_removes_an_export_that_was_cut_short_and_none_of_another_computer() {
    let disk = Disk::new();
    let (daemon, client, _) = with_work_on(&disk).await;
    start(&client).await.unwrap();
    stop(&client).await;
    drop(client);
    let folder_of = |export: Uuid| disk.folder().join(format!(".cm-export-{export}"));
    let fill = |folder: &Path| {
        let output = folder.join("export-abc123").join("output");
        cm_platform::create_private_dir(&output).unwrap();
        std::fs::write(output.join("disk.img"), b"nothing encrypts this").unwrap();
    };
    fill(&folder_of(Uuid::new_v4()));
    let before = tree(disk.folder());
    let endpoints = Endpoints {
        exit_ip: exit_ip_service(),
        ..Endpoints::unchecked()
    };

    let daemon = daemon
        .restart_after(endpoints, |paths| {
            let export = Uuid::new_v4();
            fill(&folder_of(export));
            let staging = paths.data_dir().join("account-archive-export");
            cm_platform::create_private_dir(&staging).unwrap();
            let note = serde_json::json!({
                "format": 1,
                "export": export,
                "parent": disk.folder(),
                "place": disk.location.id,
            });
            std::fs::write(staging.join(format!("{export}.json")), note.to_string()).unwrap();
        })
        .await;

    let staging = daemon
        .daemon
        .paths
        .data_dir()
        .join("account-archive-export");
    until(|| std::fs::read_dir(&staging).unwrap().count() == 0).await;
    assert_eq!(tree(disk.folder()), before);
    let client = daemon.client().await;
    assert_eq!(start(&client).await.unwrap().state, InstanceState::Running);
    daemon.stop().await;
}

/// As when somebody moved the files by hand, or put an older database back after a move.
#[tokio::test]
async fn an_account_whose_disk_is_gone_from_the_data_folder_is_not_exported_either() {
    let (daemon, client, ids) = RealDaemon::with_ready_accounts(&["Work"]).await;
    start(&client).await.unwrap();
    stop(&client).await;
    let own = daemon.daemon.paths.instance_dir(ids[0]);
    let (output, elsewhere) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    for gone in ["vm", "vm/disk.img"] {
        let (from, to) = (own.join(gone), elsewhere.path().join("gone"));
        std::fs::rename(&from, &to).unwrap();
        let before = tree(&own);

        let error = export(&client, ids[0], &canonical(output.path()))
            .await
            .unwrap_err();

        assert_eq!(error.code, ErrorCode::DiskMissing, "without {gone}");
        assert_eq!(error.param("account"), Some("claude1"));
        assert_eq!(error.param("path"), own.join("vm").to_str());
        assert_eq!(error.param("reason"), Some("folder_missing"));
        assert_eq!(std::fs::read_dir(output.path()).unwrap().count(), 0);
        assert_eq!(tree(&own), before);
        std::fs::rename(&to, &from).unwrap();
    }
    assert_eq!(start(&client).await.unwrap().state, InstanceState::Running);
    daemon.stop().await;
}

/// Exports a new account, which has no Linux yet: the copy's schema, files and bytes.
async fn copy_of_a_new_account(
    client: &Client,
    place: Option<DiskLocationId>,
) -> (u32, u32, u64, u64) {
    let made = create_instance(client, "Next", None).await.instance;
    assert_eq!(made.disk_location, place);
    let output = TempDir::new().unwrap();
    let copy = export(client, made.id, &canonical(output.path()))
        .await
        .unwrap()
        .summary;
    assert!(!copy.includes_linux);
    (
        copy.schema,
        copy.file_count,
        copy.logical_bytes,
        copy.stored_bytes,
    )
}

#[tokio::test]
async fn an_account_that_never_started_is_exported_the_same_wherever_its_disk_would_go() {
    let disk = Disk::new();
    let (daemon, client, _) = with_work_on(&disk).await;
    let before = tree(disk.folder());
    let there = copy_of_a_new_account(&client, Some(disk.location.id)).await;
    assert_eq!(tree(disk.folder()), before);
    daemon.stop().await;

    let (daemon, client, _) = RealDaemon::with_ready_accounts(&["Work"]).await;
    let here = copy_of_a_new_account(&client, None).await;
    assert_eq!(there, here);
    daemon.stop().await;
}

#[tokio::test]
async fn a_copy_is_not_saved_among_accounts_disks() {
    let disk = Disk::new();
    let (daemon, client, _) = with_work_on(&disk).await;
    let next = create_instance(&client, "Next", None).await.instance;
    std::fs::create_dir(disk.folder().join("inside")).unwrap();
    let before = tree(&disk.mounted);
    for folder in [disk.folder().to_owned(), disk.folder().join("inside")] {
        let refused = export(&client, next.id, &folder).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::FolderAccessDenied);
        assert_eq!(refused.param("reason"), Some("archive_destination"));
        assert_eq!(refused.param("path"), folder.to_str());
    }
    assert_eq!(tree(&disk.mounted), before);

    export(&client, next.id, &disk.mounted).await.unwrap();
    assert!(
        disk.mounted.join("copy.cmaccount").is_file(),
        "the disk around it takes a copy like any other"
    );
    daemon.stop().await;
}

/// Imports an account where new ones get their disk on `disk`, which is there or not: how
/// moving it there ended, and the place it has then.
async fn import(disk: &Disk, is_there: bool) -> (DiskMoveOutcome, Option<DiskLocationId>) {
    let output = TempDir::new().unwrap();
    let folder = canonical(output.path());
    let source = TestDaemon::start().await;
    let client = source.client().await;
    let original = create_instance(&client, "Original", None).await.instance;
    export(&client, original.id, &folder).await.unwrap();
    source.stop().await;

    let (daemon, client, _) = with_work_on(disk).await;
    if !is_there {
        disk.disconnect();
    }
    let mut events = client.subscribe(None).await.unwrap();
    let only = COPIES.lock().await;
    let imported = client
        .call::<method::AccountArchiveImport>(OpenAccountArchive {
            path: folder.join("copy.cmaccount").to_str().unwrap().into(),
            password: password(),
            operation: None,
        })
        .await
        .unwrap()
        .id;
    drop(only);
    let ended = next_event(
        &mut events,
        |event| matches!(event, Event::DiskMoveEnded(ended) if ended.instance == imported),
    )
    .await;
    let Event::DiskMoveEnded(ended) = ended else {
        unreachable!()
    };
    let shown = client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: imported.to_string(),
        })
        .await
        .unwrap();
    daemon.stop().await;
    (ended.outcome, shown.instance.disk_location)
}

#[tokio::test]
async fn an_imported_account_goes_on_to_the_chosen_folder_if_that_is_there() {
    let disk = Disk::new();
    let there = Some(disk.location.id);
    let moved = DiskMoveOutcome::Moved { freed: 0 };
    assert_eq!(import(&disk, true).await, (moved, there));

    let (outcome, place) = import(&disk, false).await;
    assert!(
        matches!(outcome, DiskMoveOutcome::Failed { .. }),
        "{outcome:?}"
    );
    assert_eq!(place, None, "it can be used from the data folder");
}

#[tokio::test]
async fn linux_never_sees_the_folder_with_the_disks() {
    let disk = Disk::new();
    let (daemon, client, id) = with_work_on(&disk).await;
    let share = |path: &Path| AddFolder {
        path: path.to_str().unwrap().into(),
        instances: vec![id.to_string()],
        replace: false,
    };
    std::fs::create_dir(disk.folder().join("inside")).unwrap();
    for own in [disk.folder().to_owned(), disk.folder().join("inside")] {
        let refused = client.call::<method::FolderAdd>(share(&own)).await;
        assert_eq!(refused.unwrap_err().code, ErrorCode::FolderForbidden);
    }
    client
        .call::<method::FolderAdd>(share(&disk.mounted))
        .await
        .unwrap();

    start(&client).await.unwrap();

    let vm = daemon.last_vm();
    let is_shared = vm.share_sets.lock().unwrap().iter().any(|set| {
        set.0
            .values()
            .any(|folder| folder.host_path == disk.mounted)
    });
    assert!(is_shared, "the disk around it may be shared");
    assert!(vm.hidden.contains(&disk.folder().to_owned()));
    daemon.stop().await;
}

#[tokio::test]
async fn new_accounts_get_their_disk_in_the_chosen_folder() {
    let disk = Disk::new();
    let (daemon, client, _) = with_work_on(&disk).await;
    let made = create_instance(&client, "Next", None).await.instance;
    assert_eq!(made.disk_location, Some(disk.location.id));
    let shown = client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: "Next".into(),
        })
        .await
        .unwrap();
    assert_eq!(shown.instance.disk_location, Some(disk.location.id));
    daemon.stop().await;

    let (daemon, client, _) = RealDaemon::with_ready_accounts(&["Work"]).await;
    let made = create_instance(&client, "Next", None).await.instance;
    assert_eq!(made.disk_location, None);
    daemon.stop().await;
}
