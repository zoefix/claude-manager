//! The export worker's own check of a company-managed seat (`docs/monitoring.md`, 「帳號副本」):
//! when the daemon never saw the seat an account's Linux is signed in to, the isolated worker
//! reads it from the disk and the export is refused there, leaving nothing behind. Accounts run
//! on cm-instance's fake hypervisor, whose guest plays the Claude sign-in and the copier.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, MutexGuard};

use cm_client::Client;
use cm_daemon::Endpoints;
use cm_daemon::auth::fake::FakeAccountServer;
use cm_instance::testing::{FakeHypervisor, GuestOs};
use cm_model::{BackupPassword, InstanceId};
use cm_proto::{
    ApiError, CreateAccountArchive, ErrorCode, InstanceState, InstanceStatus, InstanceTarget,
    StartInstance, StopInstance, method,
};
use common::eventually;
use common::membership::{self, EMAIL};
use common::real::{RealDaemon, exit_ip_service};

const SEAT: &str = "seat@example.com";

fn endpoints(server: &FakeAccountServer) -> Endpoints {
    Endpoints {
        exit_ip: exit_ip_service(),
        ..membership::endpoints(server, membership::quick())
    }
}

fn os(hypervisor: &Arc<FakeHypervisor>) -> MutexGuard<'_, GuestOs> {
    hypervisor.os.lock().unwrap()
}

async fn status(client: &Client, name: &str) -> InstanceStatus {
    client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: name.into(),
        })
        .await
        .unwrap()
        .status
}

async fn start(client: &Client, name: &str) {
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: name.into(),
            wait: true,
        })
        .await
        .unwrap();
}

async fn stop(client: &Client, name: &str) {
    client
        .call::<method::InstanceStop>(StopInstance {
            instance: name.into(),
            force: false,
        })
        .await
        .unwrap();
}

async fn export(client: &Client, id: InstanceId, folder: &Path) -> ApiError {
    let path = std::fs::canonicalize(folder)
        .unwrap()
        .join(format!("{id}.cmaccount"));
    client
        .call::<method::AccountArchiveCreate>(CreateAccountArchive {
            instance_id: id,
            path: path.to_str().unwrap().into(),
            password: BackupPassword::from("portable account password".to_owned()),
            overwrite: false,
            without_browser: false,
            without_codex_worktrees: false,
            operation: None,
        })
        .await
        .unwrap_err()
}

/// One more worker ran and was stopped; no copy file, export workspace or worker folder is
/// left, and the accounts are as they were.
fn assert_left_nothing(daemon: &RealDaemon, folder: &Path, launches: usize, ids: &[InstanceId]) {
    assert!(
        std::fs::read_dir(folder).unwrap().next().is_none(),
        "no copy file"
    );
    let paths = &daemon.daemon.paths;
    assert_eq!(
        std::fs::read_dir(paths.data_dir().join("account-archive-export"))
            .unwrap()
            .count(),
        0,
        "no export workspace"
    );
    assert_eq!(daemon.hypervisor.launches(), launches + 1);
    let worker = daemon.last_vm();
    assert!(worker.hardware.is_none(), "the export worker ran last");
    assert!(worker.is_stopped());
    assert_eq!(worker.force_stops.load(Ordering::SeqCst), 1);
    let mut left: Vec<String> = std::fs::read_dir(paths.instances_dir())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    let mut accounts: Vec<String> = ids.iter().map(ToString::to_string).collect();
    accounts.sort();
    assert_eq!(left, accounts, "no worker folder beside the accounts");
}

#[tokio::test]
async fn the_worker_refuses_a_seat_the_daemon_never_saw_and_leaves_nothing_behind() {
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    server.set_unmonitored_mailboxes(&[SEAT]);
    server.set_monitoring_refresh(1);
    let (daemon, client, ids) =
        RealDaemon::with_ready_accounts_and(&["Work", "Probe"], endpoints(&server)).await;
    membership::sign_in(&client, &server, EMAIL).await;
    let hypervisor = Arc::clone(&daemon.hypervisor);
    // Work's Linux is made while signed out, so the daemon never sees its seat.
    start(&client, "Work").await;
    stop(&client, "Work").await;
    // Probe, signed in to the seat, shows the list has arrived.
    os(&hypervisor).signed_in_email = Some(SEAT.to_owned());
    start(&client, "Probe").await;
    eventually(|| async { status(&client, "Probe").await.copy_restricted }).await;
    stop(&client, "Probe").await;
    assert!(!status(&client, "Work").await.copy_restricted);

    // Work's disk holds the seat as Claude Code wrote it.
    os(&hypervisor).signed_in_email = Some(" Seat@Example.COM ".to_owned());
    let folder = tempfile::tempdir().unwrap();
    let launches = hypervisor.launches();
    let error = export(&client, ids[0], folder.path()).await;
    assert_eq!(error.code, ErrorCode::AccountCopyRestricted, "{error:?}");
    assert_eq!(
        os(&hypervisor).archive_copier_runs(true),
        1,
        "read by the worker"
    );
    assert_eq!(
        os(&hypervisor).archive_copier_runs(false),
        0,
        "nothing copied"
    );
    assert_left_nothing(&daemon, folder.path(), launches, &ids);
    assert_eq!(status(&client, "Work").await.state, InstanceState::Stopped);

    // Once the company lets this user copy seats, the worker goes on to copy.
    server.set_seat_copy_allowed(EMAIL, true);
    eventually(|| async { !status(&client, "Probe").await.copy_restricted }).await;
    let launches = hypervisor.launches();
    let error = export(&client, ids[0], folder.path()).await;
    assert_ne!(
        error.code,
        ErrorCode::AccountCopyRestricted,
        "the fake guest has no disk to copy: {error:?}"
    );
    assert_eq!(os(&hypervisor).archive_copier_runs(true), 2);
    assert_eq!(os(&hypervisor).archive_copier_runs(false), 1);
    assert_left_nothing(&daemon, folder.path(), launches, &ids);
    daemon.stop().await;
}
