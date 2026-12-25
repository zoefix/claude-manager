//! What has to wait while an account's disk moves, and accounts that go while a move has left
//! something.

use std::sync::Arc;
use std::time::Duration;

use cm_daemon::testing::{MovePoint, open_desktop};
use cm_proto::{
    ApiError, CreateAccountArchive, DiskMoveOutcome, DiskMoveStage, ErrorCode, InstancePatch,
    InstanceState, RESET_CONFIRMATION, RelocateDisks, ResetParams, ResourcesPatch, UpdateInstance,
    method,
};

use super::files::names;
use super::support::{DATA, FIRST, Place, SECOND, World, assert_moved, until};
use crate::common::disks::{start_account, stop_account};
use crate::common::{backup, canonical};

const BUSY: ErrorCode = ErrorCode::Busy;
const MOVING: ErrorCode = ErrorCode::DiskMoveInProgress;

#[track_caller]
fn assert_refused<T>(answer: Result<T, ApiError>, code: ErrorCode) {
    let Err(error) = answer else {
        panic!("this has to wait for the move");
    };
    assert_eq!(error.code, code, "{error:?}");
}

/// Whatever is asked of the account while its disk moves is refused, and changes nothing.
async fn refuse_all(world: &World) {
    let client = &world.client;
    let elsewhere = tempfile::tempdir().unwrap();
    let elsewhere = canonical(elsewhere.path());

    assert_refused(start_account(client, "Work").await, MOVING);
    assert_refused(world.ask(SECOND).await, MOVING);
    assert_refused(world.remove_old().await, MOVING);
    assert_refused(world.delete().await, MOVING);
    world.back().await.unwrap_err();
    let bigger = UpdateInstance {
        id: world.id,
        patch: InstancePatch {
            resources: ResourcesPatch {
                disk_gib: Some(64),
                ..ResourcesPatch::default()
            },
            ..InstancePatch::default()
        },
    };
    assert_refused(client.call::<method::InstanceUpdate>(bigger).await, MOVING);
    let copy = CreateAccountArchive {
        instance_id: world.id,
        path: backup::text(&elsewhere.join("copy.cmaccount")),
        password: backup::password(backup::PASSWORD),
        overwrite: false,
        without_browser: false,
        without_codex_worktrees: false,
        operation: None,
    };
    let copied = client.call::<method::AccountArchiveCreate>(copy).await;
    assert_refused(copied, MOVING);
    let relocated = RelocateDisks {
        location: world.disks[0].location.id,
        path: world.disks[0].location.path.clone(),
    };
    let relocated = client.call::<method::DiskLocationRelocate>(relocated);
    assert_refused(relocated.await, MOVING);

    let settings = elsewhere.join("settings.cmbackup");
    backup::create(client, &settings).await.unwrap();
    assert_refused(backup::restore(client, &settings).await, BUSY);
    let erased = client.call::<method::SystemReset>(ResetParams {
        confirm: RESET_CONFIRMATION.into(),
    });
    assert_refused(erased.await, MOVING);
    // The others can be used all the same.
    start_account(client, "Other").await.unwrap();
    stop_account(client, "Other").await;
}

#[tokio::test]
async fn a_moving_account_is_left_alone() {
    let mut world = World::new(DATA).await;
    let before = world.stamps(DATA);
    let gate = world.stopped_at(FIRST, MovePoint::Copying).await;
    let state = world.status().await.state;
    let InstanceState::Moving { to, stage, .. } = &state else {
        panic!("{state:?}");
    };
    assert_eq!(*to, world.disks[0].location.path);
    assert_eq!(*stage, DiskMoveStage::Copying);
    refuse_all(&world).await;
    assert_eq!(world.status().await.state, state);
    assert_eq!(world.stamps(DATA), before);
    gate.go_on();
    assert_moved(&world.outcome().await);
    world.settles().await;

    // Nor is there a way back while the copy is only being tried.
    let gate = world.stopped_at(DATA, MovePoint::Confirmed).await;
    refuse_all(&world).await;
    gate.go_on();
    assert_moved(&world.outcome().await);
    world.settles().await;
    world.starts().await;
}

#[tokio::test]
async fn an_account_that_runs_does_not_move() {
    let world = World::new(DATA).await;
    let before = world.stamps(DATA);
    start_account(&world.client, "Work").await.unwrap();
    assert_refused(world.ask(FIRST).await, BUSY);
    assert_eq!(world.record(), None);
    assert_eq!(world.stamps(DATA), before);
    stop_account(&world.client, "Work").await;

    // It is there already.
    assert_refused(world.ask(DATA).await, ErrorCode::InvalidRequest);
    assert_eq!(world.status().await.state, InstanceState::Stopped);
    assert_eq!(world.record(), None);
    world.starts().await;
}

/// An app that was still opening as its account stopped has Linux start again by itself. The
/// account counts as stopped all the while: only Linux itself can say that it uses the disk.
#[tokio::test]
async fn an_account_whose_linux_starts_by_itself_does_not_move() {
    let mut world = World::new(DATA).await;
    let before = world.stamps(DATA);
    let hypervisor = Arc::clone(&world.daemon.hypervisor);
    let launches = hypervisor.launches();
    hypervisor.behavior.lock().unwrap().ssh_delay = Duration::from_secs(2);
    let (data, id) = (world.paths.data_dir().to_owned(), world.id);
    let opening = tokio::spawn(async move { open_desktop(&data, id).await });
    until(|| hypervisor.launches() > launches).await;

    assert_eq!(world.status().await.state, InstanceState::Stopped);
    let outcome = world.moves(FIRST).await;
    let DiskMoveOutcome::Failed { error } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(error.code, BUSY, "{error:?}");
    assert_eq!(world.status().await.state, InstanceState::Stopped);
    assert!(
        opening.await.unwrap().is_some(),
        "the app opens all the same"
    );
    assert_eq!(hypervisor.launches(), launches + 1);
    assert_eq!(world.in_use(), DATA);
    assert_eq!(world.record(), None);
    assert_eq!(world.stamps(DATA), before);
    world.settles().await;
}

/// The other way round: an app that opens while the disk moves does not have Linux start.
#[tokio::test]
async fn no_app_starts_the_linux_of_an_account_that_moves() {
    let mut world = World::new(DATA).await;
    let before = world.stamps(DATA);
    let launches = world.daemon.hypervisor.launches();
    let gate = world.stopped_at(FIRST, MovePoint::Copying).await;
    let opened = open_desktop(world.paths.data_dir(), world.id).await;
    assert!(opened.is_none());
    assert_eq!(world.daemon.hypervisor.launches(), launches);
    assert_eq!(world.stamps(DATA), before);
    gate.go_on();
    assert_moved(&world.outcome().await);
    world.settles().await;
    world.starts().await;
}

/// Both disks of an account that is deleted go, also one that is away then.
#[tokio::test]
async fn an_account_that_goes_leaves_nothing() {
    async fn goes(from: Place, to: Place, is_away: bool) {
        let mut world = World::new(from).await;
        world.moves_unchecked(to).await;
        if is_away {
            world.disks[0].disconnect();
        }
        world.delete().await.unwrap();
        assert!(world.store().instance(world.id).unwrap().is_none());
        if is_away {
            world.disks[0].connect();
        }
        let is_empty = |place| {
            !world.folder(place).exists()
                && !world.staging(place).exists()
                && names(&world.trash(place)).is_empty()
        };
        until(|| is_empty(from) && is_empty(to)).await;
        until(|| world.store().disk_leftovers().unwrap().is_empty()).await;
        assert!(world.store().disk_moves().unwrap().is_empty());
    }
    tokio::join!(
        goes(DATA, FIRST, false),
        goes(FIRST, DATA, false),
        goes(DATA, FIRST, true),
        goes(FIRST, DATA, true),
    );
}
