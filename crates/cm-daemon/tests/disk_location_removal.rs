//! Deleting accounts whose Linux disk is in a folder on another disk, and removing all data
//! (`docs/data-model.md`): only what is the accounts' own goes, a failure changes nothing, and
//! what is on a disk that is away goes once that is back, if it is still what they left.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use cm_client::{Client, EventStream};
use cm_daemon::Endpoints;
use cm_model::{InstanceId, Preferences};
use cm_proto::{
    ApiError, DeleteInstance, Event, InstanceState, InstanceTarget, Notice, NoticeCode,
    RESET_CONFIRMATION, ResetParams, method,
};
use cm_store::{DiskLeftoverRecord, DiskMoveRecord, DiskMoveStep, Store};
use common::disks::{
    Disk, start, start_account, stop, stop_account, tree, with_accounts_on, with_work_on,
};
use common::real::{RealDaemon, exit_ip_service, until};
use common::{create_instance, is_state, next_event};
use uuid::Uuid;

/// Long enough for the daemon to have looked at the disk several times.
const SEVERAL_LOOKS: Duration = Duration::from_secs(1);

const REFUSE: &str = "CREATE TRIGGER refuse BEFORE DELETE ON instances \
     BEGIN SELECT RAISE(ABORT, 'no'); END;";

async fn delete(client: &Client, id: InstanceId) -> Result<(), ApiError> {
    let shown = client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: id.to_string(),
        })
        .await?;
    client
        .call::<method::InstanceDelete>(DeleteInstance {
            id,
            confirm: shown.instance.command(),
            delete_proxy: false,
        })
        .await
}

async fn remove_all_data(client: &Client) -> Result<(), ApiError> {
    client
        .call::<method::SystemReset>(ResetParams {
            confirm: RESET_CONFIRMATION.into(),
        })
        .await
}

fn endpoints() -> Endpoints {
    Endpoints {
        exit_ip: exit_ip_service(),
        ..Endpoints::unchecked()
    }
}

async fn restarted(daemon: RealDaemon) -> (RealDaemon, Client) {
    let daemon = daemon.restart(endpoints()).await;
    let client = daemon.client().await;
    (daemon, client)
}

/// A Linux disk that was used once and is stopped now.
async fn used_once(client: &Client, name: &str) {
    start_account(client, name).await.unwrap();
    stop_account(client, name).await;
}

fn change(daemon: &RealDaemon, sql: &str) {
    let connection = rusqlite::Connection::open(daemon.daemon.paths.state_db()).unwrap();
    connection.busy_timeout(Duration::from_secs(5)).unwrap();
    connection.execute_batch(sql).unwrap();
}

fn store(daemon: &RealDaemon) -> Store {
    Store::open(&daemon.daemon.paths.state_db()).unwrap()
}

fn leftovers(daemon: &RealDaemon) -> Vec<DiskLeftoverRecord> {
    store(daemon).disk_leftovers().unwrap()
}

async fn notice(events: &mut EventStream, code: NoticeCode) -> Notice {
    let event = next_event(
        events,
        |event| matches!(event, Event::Notice(notice) if notice.code == code),
    )
    .await;
    match event {
        Event::Notice(notice) => notice,
        other => panic!("{other:?}"),
    }
}

fn is_empty(folder: &Path) -> bool {
    std::fs::read_dir(folder).unwrap().next().is_none()
}

/// Another folder for disks is at the disk's path until this is undone.
struct Replaced<'a> {
    disk: &'a Disk,
    marker: String,
}

impl<'a> Replaced<'a> {
    fn new(disk: &'a Disk) -> Self {
        let marker = std::fs::read_to_string(disk.folder().join("location.json")).unwrap();
        let id = disk.location.id.to_string();
        let other = marker.replace(&id, &Uuid::new_v4().to_string());
        assert_ne!(marker, other);
        cm_instance::testing::write_location_marker(disk.folder(), &other);
        Self { disk, marker }
    }

    fn undo(self) {
        cm_instance::testing::write_location_marker(self.disk.folder(), &self.marker);
    }
}

/// What `id` left in the folder stays, and stays written down.
async fn stays(daemon: &RealDaemon, folder: &Path) {
    tokio::time::sleep(SEVERAL_LOOKS).await;
    assert!(folder.join("disk.img").is_file());
    assert_eq!(leftovers(daemon).len(), 1);
}

async fn goes(daemon: &RealDaemon, folder: &Path) {
    until(|| !folder.exists() && leftovers(daemon).is_empty()).await;
}

#[tokio::test]
async fn deleting_an_account_takes_only_its_own_folder() {
    let disk = Disk::new();
    let (daemon, client, ids) = with_accounts_on(&disk, &["Work", "Other"]).await;
    used_once(&client, "Work").await;
    used_once(&client, "Other").await;
    // Another computer keeps an account there too, and moves one there.
    let foreign = disk.account(InstanceId::generate());
    let moving = disk
        .folder()
        .join(format!(".moving-{}", InstanceId::generate()));
    for folder in [&foreign, &moving] {
        std::fs::create_dir(folder).unwrap();
        std::fs::write(folder.join("disk.img"), "theirs").unwrap();
    }
    let others = || {
        let own = tree(&disk.account(ids[1]));
        (own, tree(&foreign), tree(&moving))
    };
    let kept = others();

    delete(&client, ids[0]).await.unwrap();

    assert!(!disk.account(ids[0]).exists());
    assert!(!daemon.daemon.paths.instance_dir(ids[0]).exists());
    until(|| is_empty(&disk.folder().join(".trash"))).await;
    until(|| is_empty(&daemon.daemon.paths.trash_dir())).await;
    until(|| leftovers(&daemon).is_empty()).await;
    assert_eq!(others(), kept);
    start_account(&client, "Other").await.unwrap();
    daemon.stop().await;
}

#[tokio::test]
async fn a_deletion_the_database_refuses_changes_nothing() {
    let disk = Disk::new();
    let (daemon, client, id) = with_work_on(&disk).await;
    used_once(&client, "Work").await;
    let own = daemon.daemon.paths.instance_dir(id);
    let before = (tree(&own), tree(&disk.account(id)));
    change(&daemon, REFUSE);

    delete(&client, id).await.unwrap_err();
    assert_eq!((tree(&own), tree(&disk.account(id))), before);
    assert!(is_empty(&disk.folder().join(".trash")));

    remove_all_data(&client).await.unwrap_err();
    assert_eq!((tree(&own), tree(&disk.account(id))), before);
    assert!(is_empty(&disk.folder().join(".trash")));
    start(&client).await.unwrap();
    stop(&client).await;

    disk.disconnect();
    delete(&client, id).await.unwrap_err();
    assert_eq!(tree(&own), before.0);
    assert!(leftovers(&daemon).is_empty());
    disk.connect();
    tokio::time::sleep(SEVERAL_LOOKS).await;
    assert_eq!(tree(&disk.account(id)), before.1);
    start(&client).await.unwrap();
    daemon.stop().await;
}

#[tokio::test]
async fn cleaning_the_trash_never_finishes_a_deletion_that_failed() {
    let disk = Disk::new();
    let (daemon, client, id) = with_work_on(&disk).await;
    used_once(&client, "Work").await;
    let image = disk.account(id).join("disk.img");
    let made = std::fs::metadata(&image).unwrap().ino();
    change(&daemon, REFUSE);
    disk.disconnect();
    // Its trash is still to be looked through, which happens once the disk is there.
    let (daemon, client) = restarted(daemon).await;
    disk.connect();
    let enough = Instant::now() + SEVERAL_LOOKS;
    while Instant::now() < enough {
        delete(&client, id).await.unwrap_err();
        remove_all_data(&client).await.unwrap_err();
    }

    assert_eq!(std::fs::metadata(&image).unwrap().ino(), made);
    assert!(is_empty(&disk.folder().join(".trash")));
    assert!(leftovers(&daemon).is_empty());
    start(&client).await.unwrap();
    daemon.stop().await;
}

#[tokio::test]
async fn what_is_on_a_disk_that_is_away_goes_once_it_is_back() {
    let disk = Disk::new();
    let (daemon, client, ids) = with_accounts_on(&disk, &["Work", "Other"]).await;
    used_once(&client, "Work").await;
    used_once(&client, "Other").await;
    let kept = tree(&disk.account(ids[1]));
    disk.disconnect();
    let mut events = client.subscribe(None).await.unwrap();

    delete(&client, ids[0]).await.unwrap();

    let told = notice(&mut events, NoticeCode::DiskLeftover).await;
    assert_eq!(told.params["path"], disk.location.path);
    assert_eq!(told.params["accounts"], "Work");
    assert!(!daemon.daemon.paths.instance_dir(ids[0]).exists());
    assert!(!disk.mounted.exists(), "nothing is made in its place");
    let left = leftovers(&daemon);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].folder, ids[0].to_string());
    assert_eq!(left[0].path, disk.location.path);

    // A new daemon knows of it too.
    let (daemon, client) = restarted(daemon).await;
    let mut events = client.subscribe(None).await.unwrap();
    disk.connect();

    let removed = notice(&mut events, NoticeCode::DiskLeftoverRemoved).await;
    assert_eq!(removed.params["path"], disk.location.path);
    assert_eq!(removed.params["accounts"], "Work");
    assert!(removed.params["bytes"].parse::<u64>().unwrap() > 0);
    assert!(!disk.account(ids[0]).exists());
    assert!(is_empty(&disk.folder().join(".trash")));
    assert_eq!(tree(&disk.account(ids[1])), kept);
    assert!(leftovers(&daemon).is_empty());
    daemon.stop().await;
}

#[tokio::test]
async fn a_leftover_stays_while_another_folder_for_disks_is_at_its_path() {
    let disk = Disk::new();
    let (daemon, client, id) = with_work_on(&disk).await;
    used_once(&client, "Work").await;
    let replaced = Replaced::new(&disk);
    delete(&client, id).await.unwrap();
    stays(&daemon, &disk.account(id)).await;

    replaced.undo();
    goes(&daemon, &disk.account(id)).await;
    daemon.stop().await;
}

#[tokio::test]
async fn a_folder_this_computer_did_not_make_stays() {
    let disk = Disk::new();
    let (daemon, client, ids) = with_accounts_on(&disk, &["Work", "Other", "Moved"]).await;
    // The accounts came from a backup, and the computer they came from uses the disk too.
    for id in &ids {
        std::fs::create_dir(disk.account(*id)).unwrap();
        std::fs::write(disk.account(*id).join("disk.img"), "theirs").unwrap();
    }
    // This one was given another place before it ever started, and has its disk there by now.
    switched_away(&mut store(&daemon), &disk, ids[2], None);
    let own = daemon.daemon.paths.instance_dir(ids[2]);
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(own.join("instance.json"), "{}").unwrap();
    delete(&client, ids[0]).await.unwrap();
    delete(&client, ids[2]).await.unwrap();
    disk.disconnect();
    delete(&client, ids[1]).await.unwrap();
    assert!(leftovers(&daemon).is_empty());
    disk.connect();

    tokio::time::sleep(SEVERAL_LOOKS).await;
    for id in ids {
        let kept = std::fs::read(disk.account(id).join("disk.img")).unwrap();
        assert_eq!(kept, b"theirs");
    }
    daemon.stop().await;
}

#[tokio::test]
async fn a_leftover_stays_while_an_account_has_its_disk_there_again() {
    let disk = Disk::new();
    let (daemon, client, id) = with_work_on(&disk).await;
    used_once(&client, "Work").await;
    let account = store(&daemon).instance(id).unwrap().unwrap();
    disk.disconnect();
    delete(&client, id).await.unwrap();
    // As restoring a backup does.
    store(&daemon)
        .create_instance(cm_store::NewInstanceRecord {
            id,
            name: account.name,
            color: None,
            proxy_id: None,
            environment: account.environment,
            resources: account.resources,
            hardware: account.hardware,
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            disk_location: account.disk_location,
            has_claude: true,
            has_codex: false,
            created_at: jiff::Timestamp::now(),
        })
        .unwrap();
    disk.connect();
    stays(&daemon, &disk.account(id)).await;

    store(&daemon).delete_instance(id, false).unwrap();
    goes(&daemon, &disk.account(id)).await;
    daemon.stop().await;
}

#[tokio::test]
async fn a_leftover_stays_while_a_move_goes_there() {
    let disk = Disk::new();
    let (daemon, client, id) = with_work_on(&disk).await;
    used_once(&client, "Work").await;
    let account = store(&daemon).instance(id).unwrap().unwrap();
    disk.disconnect();
    delete(&client, id).await.unwrap();
    let mut database = store(&daemon);
    database
        .create_instance(cm_store::NewInstanceRecord {
            id,
            name: account.name,
            color: None,
            proxy_id: None,
            environment: account.environment,
            resources: account.resources,
            hardware: account.hardware,
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            disk_location: None,
            has_claude: true,
            has_codex: false,
            created_at: jiff::Timestamp::now(),
        })
        .unwrap();
    database
        .begin_disk_move(&moving(id, None, account.disk_location))
        .unwrap();
    disk.connect();
    stays(&daemon, &disk.account(id)).await;

    change(&daemon, "DELETE FROM disk_moves;");
    goes(&daemon, &disk.account(id)).await;
    daemon.stop().await;
}

#[tokio::test]
async fn a_leftover_that_was_used_since_stays() {
    let disk = Disk::new();
    let (daemon, client, id) = with_work_on(&disk).await;
    used_once(&client, "Work").await;
    let replaced = Replaced::new(&disk);
    delete(&client, id).await.unwrap();
    // Another computer that has the account started it.
    let image = disk.account(id).join("disk.img");
    std::fs::File::options()
        .write(true)
        .open(&image)
        .unwrap()
        .set_modified(SystemTime::now() + Duration::from_secs(60))
        .unwrap();
    replaced.undo();
    stays(&daemon, &disk.account(id)).await;
    daemon.stop().await;
}

fn moving(
    instance: InstanceId,
    from: Option<cm_model::DiskLocationId>,
    to: Option<cm_model::DiskLocationId>,
) -> DiskMoveRecord {
    DiskMoveRecord {
        instance,
        move_id: Uuid::new_v4(),
        from,
        to,
        step: DiskMoveStep::Copying,
        started_at: jiff::Timestamp::now(),
        total_bytes: None,
        error: None,
    }
}

/// Records that the account `id` moved from `disk` to the data folder and was not started since:
/// the original, of `bytes`, is still there. Answers which move that was.
fn switched_away(database: &mut Store, disk: &Disk, id: InstanceId, bytes: Option<u64>) -> Uuid {
    let record = DiskMoveRecord {
        step: DiskMoveStep::Switching,
        total_bytes: bytes,
        ..moving(id, Some(disk.location.id), None)
    };
    database.begin_disk_move(&record).unwrap();
    database.switch_disk(id, record.move_id).unwrap();
    record.move_id
}

/// Says in `folder` that the move `move_id` made it or left it.
fn mark(folder: &Path, id: InstanceId, move_id: Uuid, state: &str) {
    let marker = serde_json::json!({
        "format": 1, "account": id, "move": move_id, "state": state,
    });
    std::fs::write(folder.join(".cm-move.json"), marker.to_string()).unwrap();
}

/// A copy of the account `id`, made by the move `move_id` as the folder `name`.
fn copy_of(disk: &Disk, name: &str, id: InstanceId, move_id: Uuid) -> std::path::PathBuf {
    let folder = disk.folder().join(name);
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("disk.img"), "half").unwrap();
    mark(&folder, id, move_id, "copying");
    folder
}

#[tokio::test]
async fn the_original_a_move_left_goes_with_its_account() {
    let disk = Disk::new();
    let (daemon, client, ids) = with_accounts_on(&disk, &["Here", "Away"]).await;
    for (name, id) in ["Here", "Away"].into_iter().zip(&ids) {
        used_once(&client, name).await;
        let move_id = switched_away(&mut store(&daemon), &disk, *id, Some(1));
        // The move may not have got to say so.
        if name == "Away" {
            mark(&disk.account(*id), *id, move_id, "left");
        }
    }

    delete(&client, ids[0]).await.unwrap();
    goes(&daemon, &disk.account(ids[0])).await;
    assert!(disk.account(ids[1]).join("disk.img").is_file());

    disk.disconnect();
    delete(&client, ids[1]).await.unwrap();
    assert_eq!(leftovers(&daemon).len(), 1);
    disk.connect();
    goes(&daemon, &disk.account(ids[1])).await;
    daemon.stop().await;
}

/// Another computer that knows the account too went on with the disk after this one had moved it.
/// What that one wrote is nowhere else, also when it did so before the account was deleted here.
#[tokio::test]
async fn an_original_that_was_used_since_its_move_stays() {
    const USED: &str = "written by the other computer";
    let disk = Disk::new();
    let names = ["Marked", "Unmarked", "Away"];
    let (daemon, client, ids) = with_accounts_on(&disk, &names).await;
    for (name, id) in names.into_iter().zip(&ids) {
        used_once(&client, name).await;
        let move_id = switched_away(&mut store(&daemon), &disk, *id, Some(1));
        if name != "Unmarked" {
            mark(&disk.account(*id), *id, move_id, "left");
        }
    }
    tokio::time::sleep(Duration::from_millis(20)).await;
    for id in &ids {
        std::fs::write(disk.account(*id).join("disk.img"), USED).unwrap();
    }
    tokio::time::sleep(Duration::from_millis(20)).await;

    delete(&client, ids[0]).await.unwrap();
    delete(&client, ids[1]).await.unwrap();
    assert!(leftovers(&daemon).is_empty());
    disk.disconnect();
    delete(&client, ids[2]).await.unwrap();
    disk.connect();
    stays(&daemon, &disk.account(ids[2])).await;

    for id in &ids {
        let image = std::fs::read_to_string(disk.account(*id).join("disk.img")).unwrap();
        assert_eq!(image, USED);
    }
    daemon.stop().await;
}

/// Deletes accounts that a move did not bring to the other disk. Their copies there are called
/// as `name` says; every other one is not of that move.
async fn copies_go_with_their_accounts(name: impl Fn(InstanceId) -> String) {
    let disk = Disk::new();
    let names = ["Here", "Foreign", "Away", "Swapped"];
    let (daemon, client, ids) = with_accounts_on(&disk, &names).await;
    // Their disks are in the data folder, on their way to the other disk.
    change(&daemon, "UPDATE instances SET disk_location_id = NULL;");
    let to = Some(disk.location.id);
    let moves: Vec<_> = ids.iter().map(|id| moving(*id, None, to)).collect();
    for record in &moves {
        store(&daemon).begin_disk_move(record).unwrap();
    }
    let copies: Vec<_> = moves
        .iter()
        .enumerate()
        .map(|(index, record)| {
            let is_ours = index % 2 == 0;
            let move_id = if is_ours {
                record.move_id
            } else {
                Uuid::new_v4()
            };
            copy_of(&disk, &name(record.instance), record.instance, move_id)
        })
        .collect();

    delete(&client, ids[0]).await.unwrap();
    delete(&client, ids[1]).await.unwrap();
    assert!(!copies[0].exists());
    assert!(copies[1].join("disk.img").is_file());
    until(|| leftovers(&daemon).is_empty()).await;

    let replaced = Replaced::new(&disk);
    delete(&client, ids[2]).await.unwrap();
    delete(&client, ids[3]).await.unwrap();
    // Under both names a copy may have.
    assert_eq!(leftovers(&daemon).len(), 4);
    replaced.undo();
    until(|| !copies[2].exists() && leftovers(&daemon).len() == 1).await;
    stays(&daemon, &copies[3]).await;
    daemon.stop().await;
}

#[tokio::test]
async fn an_unfinished_copy_goes_with_its_account_and_no_other_move_loses_one() {
    copies_go_with_their_accounts(|id| format!(".moving-{id}")).await;
}

/// Cut short while it switched, or gone back on: the copy has its final name.
#[tokio::test]
async fn a_whole_copy_goes_with_its_account_and_no_other_move_loses_one() {
    copies_go_with_their_accounts(|id| id.to_string()).await;
}

#[tokio::test]
async fn a_copy_of_an_account_that_is_still_there_goes_without_calling_it_deleted() {
    let disk = Disk::new();
    let (daemon, client, ids) = with_accounts_on(&disk, &["Kept", "Deleted"]).await;
    used_once(&client, "Deleted").await;
    let stay = "UPDATE instances SET disk_location_id = NULL WHERE name = 'Kept';";
    change(&daemon, stay);
    let name = format!(".moving-{}", ids[0]);
    let move_id = Uuid::new_v4();
    let copy = copy_of(&disk, &name, ids[0], move_id);
    disk.disconnect();
    // As when its next move begins while the disk of the earlier one is away.
    let left = DiskLeftoverRecord {
        location: disk.location.id,
        folder: name,
        instance: ids[0],
        move_id: Some(move_id),
        path: disk.location.path.clone(),
        account: "Kept".into(),
        deleted_at: jiff::Timestamp::now(),
    };
    store(&daemon).add_disk_leftovers(&[left]).unwrap();
    let mut events = client.subscribe(None).await.unwrap();
    delete(&client, ids[1]).await.unwrap();
    disk.connect();

    let removed = notice(&mut events, NoticeCode::DiskLeftoverRemoved).await;
    assert_eq!(removed.params["accounts"], "Deleted");
    assert!(!copy.exists() && !disk.account(ids[1]).exists());
    assert!(leftovers(&daemon).is_empty());
    daemon.stop().await;
}

#[tokio::test]
async fn removing_all_data_leaves_nothing_on_the_other_disk() {
    let disk = Disk::new();
    let (daemon, client, _) = with_accounts_on(&disk, &["Work", "Other"]).await;
    used_once(&client, "Work").await;

    remove_all_data(&client).await.unwrap();

    until(|| !disk.folder().exists() && leftovers(&daemon).is_empty()).await;
    assert!(disk.mounted.is_dir(), "only the folder made for the disks");
    let preferences: Preferences = client.call::<method::PrefsGet>(()).await.unwrap();
    assert_eq!(preferences.new_account_disk_location, None);
    let made = create_instance(&client, "Next", None).await.instance;
    assert_eq!(made.disk_location, None);
    assert!(store(&daemon).disk_locations().unwrap().is_empty());
    daemon.stop().await;
}

/// As when a move of its disk ends just after the reset looked where that is.
#[tokio::test]
async fn removing_all_data_finds_a_disk_that_moved_while_its_account_stopped() {
    let disk = Disk::new();
    let (daemon, client, ids) = RealDaemon::with_ready_accounts(&["Work"]).await;
    drop(client);
    let daemon = daemon
        .restart_after(endpoints(), |paths| {
            let mut store = Store::open(&paths.state_db()).unwrap();
            store.add_disk_location(&disk.location).unwrap();
        })
        .await;
    let client = daemon.client().await;
    // Stopping takes until its limit then.
    daemon.hypervisor.behavior.lock().unwrap().is_stuck = true;
    start(&client).await.unwrap();
    let mut events = client.subscribe(None).await.unwrap();
    let other = daemon.client().await;
    let removing = tokio::spawn(async move { remove_all_data(&other).await });
    next_event(&mut events, |event| {
        is_state(event, ids[0], |state| *state == InstanceState::Stopping)
    })
    .await;
    std::fs::create_dir(disk.account(ids[0])).unwrap();
    std::fs::write(disk.account(ids[0]).join("disk.img"), "moved").unwrap();
    change(
        &daemon,
        "UPDATE instances SET disk_location_id = (SELECT id FROM disk_locations);",
    );

    removing.await.unwrap().unwrap();

    until(|| !disk.folder().exists()).await;
    assert!(leftovers(&daemon).is_empty());
    daemon.stop().await;
}

#[tokio::test]
async fn removing_all_data_leaves_what_another_computer_has_there() {
    let disk = Disk::new();
    let (daemon, client, id) = with_work_on(&disk).await;
    used_once(&client, "Work").await;
    let foreign = disk.account(InstanceId::generate());
    std::fs::create_dir(&foreign).unwrap();
    std::fs::write(foreign.join("disk.img"), "theirs").unwrap();

    remove_all_data(&client).await.unwrap();

    until(|| !disk.folder().join(".trash").exists()).await;
    assert!(!disk.account(id).exists());
    assert_eq!(std::fs::read(foreign.join("disk.img")).unwrap(), b"theirs");
    assert!(disk.folder().join("location.json").is_file());
    daemon.stop().await;
}

#[tokio::test]
async fn removing_all_data_remembers_what_is_on_a_disk_that_is_away() {
    let disk = Disk::new();
    let (daemon, client, ids) = with_accounts_on(&disk, &["Work", "Other"]).await;
    used_once(&client, "Work").await;
    used_once(&client, "Other").await;
    disk.disconnect();
    let mut events = client.subscribe(None).await.unwrap();

    remove_all_data(&client).await.unwrap();

    let told = notice(&mut events, NoticeCode::DiskLeftover).await;
    assert_eq!(told.params["accounts"], "Work\nOther");
    assert_eq!(leftovers(&daemon).len(), 2);
    disk.connect();
    let removed = notice(&mut events, NoticeCode::DiskLeftoverRemoved).await;
    assert_eq!(removed.params["path"], disk.location.path);
    let mut accounts: Vec<_> = removed.params["accounts"].lines().collect();
    accounts.sort_unstable();
    assert_eq!(accounts, ["Other", "Work"]);
    assert!(ids.iter().all(|id| !disk.account(*id).exists()));
    assert!(is_empty(&disk.folder().join(".trash")));
    assert!(leftovers(&daemon).is_empty());
    daemon.stop().await;
}

#[tokio::test]
async fn a_daemon_that_starts_finishes_what_was_cut_short() {
    let disk = Disk::new();
    let (daemon, client, id) = with_work_on(&disk).await;
    used_once(&client, "Work").await;
    drop(client);
    let made = std::fs::metadata(disk.account(id).join("disk.img")).unwrap();
    let trash = disk.folder().join(".trash");
    let deleted = InstanceId::generate();
    let record = DiskLeftoverRecord {
        location: disk.location.id,
        folder: format!(".trash/{deleted}-1"),
        instance: deleted,
        move_id: None,
        path: disk.location.path.clone(),
        account: "Gone".into(),
        deleted_at: jiff::Timestamp::UNIX_EPOCH,
    };
    let deleted = trash.join(format!("{deleted}-1"));
    // Another computer's, which may still need it, and something of the user's.
    let foreign = trash.join(format!("{}-1", InstanceId::generate()));
    let notes = trash.join("notes");

    let daemon = daemon
        .restart_after(endpoints(), |paths| {
            cm_platform::create_private_dir(&trash).unwrap();
            for folder in [&deleted, &foreign, &notes] {
                std::fs::create_dir(folder).unwrap();
                std::fs::write(folder.join("disk.img"), "").unwrap();
            }
            // A deletion the database knows of, and one it never heard of.
            let mut store = Store::open(&paths.state_db()).unwrap();
            store.add_disk_leftovers(&[record]).unwrap();
            let name = format!("{id}-1");
            std::fs::rename(disk.account(id), trash.join(&name)).unwrap();
            std::fs::rename(paths.instance_dir(id), paths.trash_dir().join(&name)).unwrap();
        })
        .await;
    let client = daemon.client().await;

    until(|| leftovers(&daemon).is_empty() && disk.account(id).is_dir()).await;
    assert!(!deleted.exists());
    tokio::time::sleep(SEVERAL_LOOKS).await;
    assert!(foreign.join("disk.img").is_file());
    assert!(notes.join("disk.img").is_file());
    assert!(is_empty(&daemon.daemon.paths.trash_dir()));
    start(&client).await.unwrap();
    let used = std::fs::metadata(disk.account(id).join("disk.img")).unwrap();
    assert_eq!(used.ino(), made.ino(), "the disk it always had");
    daemon.stop().await;
}

/// Accounts that moved, and did not start since, need the disk they have and the one they had.
#[tokio::test]
async fn a_daemon_that_starts_puts_back_what_a_move_has_on_either_disk() {
    let disk = Disk::new();
    let (daemon, client, ids) = with_accounts_on(&disk, &["From", "To"]).await;
    for name in ["From", "To"] {
        used_once(&client, name).await;
    }
    drop(client);
    let (from, to) = (disk.account(ids[0]), disk.account(ids[1]));
    let mut database = store(&daemon);
    let left = switched_away(&mut database, &disk, ids[0], Some(1));
    // The other one came from the data folder.
    let into_data = format!(
        "UPDATE instances SET disk_location_id = NULL WHERE id = '{}';",
        ids[1]
    );
    change(&daemon, &into_data);
    let brought = DiskMoveRecord {
        step: DiskMoveStep::Switching,
        total_bytes: Some(1),
        ..moving(ids[1], None, Some(disk.location.id))
    };
    database.begin_disk_move(&brought).unwrap();
    database.switch_disk(ids[1], brought.move_id).unwrap();
    drop(database);
    let trash = disk.folder().join(".trash");

    let daemon = daemon
        .restart_after(endpoints(), |paths| {
            let own = ids.iter().map(|id| paths.instance_dir(*id).join("vm"));
            let own: Vec<_> = own.collect();
            copy_disk(&from, &own[0]);
            mark(&from, ids[0], left, "left");
            copy_disk(&to, &own[1]);
            mark(&own[1], ids[1], brought.move_id, "left");
            mark(&to, ids[1], brought.move_id, "current");
            cm_platform::create_private_dir(&trash).unwrap();
            for id in &ids {
                let name = format!("{id}-1");
                std::fs::rename(disk.account(*id), trash.join(&name)).unwrap();
                std::fs::rename(paths.instance_dir(*id), paths.trash_dir().join(&name)).unwrap();
            }
        })
        .await;
    let client = daemon.client().await;

    until(|| from.is_dir() && to.is_dir() && is_empty(&trash)).await;
    assert_eq!(store(&daemon).disk_moves().unwrap().len(), 2);
    tokio::time::sleep(SEVERAL_LOOKS).await;
    for name in ["From", "To"] {
        used_once(&client, name).await;
    }
    daemon.stop().await;
}

/// The accounts use disks that a move of another computer made or left behind.
#[tokio::test]
async fn a_daemon_that_starts_puts_back_a_disk_that_says_it_is_in_use() {
    let disk = Disk::new();
    let names = ["Made", "Left"];
    let (daemon, client, ids) = with_accounts_on(&disk, &names).await;
    for (index, state) in ["current", "left"].into_iter().enumerate() {
        used_once(&client, names[index]).await;
        mark(&disk.account(ids[index]), ids[index], Uuid::new_v4(), state);
        used_once(&client, names[index]).await;
    }
    drop(client);
    let trash = disk.folder().join(".trash");

    let daemon = daemon
        .restart_after(endpoints(), |paths| {
            cm_platform::create_private_dir(&trash).unwrap();
            for id in &ids {
                let name = format!("{id}-1");
                std::fs::rename(disk.account(*id), trash.join(&name)).unwrap();
                std::fs::rename(paths.instance_dir(*id), paths.trash_dir().join(&name)).unwrap();
            }
        })
        .await;
    let client = daemon.client().await;

    until(|| ids.iter().all(|id| disk.account(*id).is_dir()) && is_empty(&trash)).await;
    for name in names {
        used_once(&client, name).await;
    }
    daemon.stop().await;
}

/// The daemon ended while it erased the original of an account that had started from the copy.
#[tokio::test]
async fn an_original_that_was_being_erased_does_not_come_back() {
    let disk = Disk::new();
    let (daemon, client, id) = with_work_on(&disk).await;
    used_once(&client, "Work").await;
    drop(client);
    let mut database = store(&daemon);
    let move_id = switched_away(&mut database, &disk, id, Some(1));
    database
        .save_disk_move(id, move_id, DiskMoveStep::RemovingOld, Some(1), None)
        .unwrap();
    drop(database);
    let (original, trash) = (disk.account(id), disk.folder().join(".trash"));

    let daemon = daemon
        .restart_after(endpoints(), |paths| {
            copy_disk(&original, &paths.instance_dir(id).join("vm"));
            mark(&original, id, move_id, "left");
            std::fs::remove_file(original.join("seed.img")).unwrap();
            cm_platform::create_private_dir(&trash).unwrap();
            std::fs::rename(&original, trash.join(format!("{id}-1"))).unwrap();
        })
        .await;
    let client = daemon.client().await;

    until(|| is_empty(&trash) && store(&daemon).disk_moves().unwrap().is_empty()).await;
    tokio::time::sleep(SEVERAL_LOOKS).await;
    assert!(!original.exists());
    start(&client).await.unwrap();
    daemon.stop().await;
}

fn copy_disk(from: &Path, to: &Path) {
    cm_platform::create_private_dir(to).unwrap();
    for file in std::fs::read_dir(from).unwrap() {
        let file = file.unwrap();
        std::fs::copy(file.path(), to.join(file.file_name())).unwrap();
    }
}
