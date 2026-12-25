//! Copies of company-managed Claude seats, through the daemon against the in-process account
//! server (`docs/monitoring.md`, 「帳號副本」): an account signed in to a listed mailbox (its
//! monitoring on or off) can't be exported by a user the company doesn't let copy seats, also
//! offline, signed out of Claude Manager or without a list, with the list kept from before; one
//! whose Linux signed out of Claude can be again; a copy naming such a seat is refused at
//! inspect and import; every copy imported from a file is watched for good, whatever it names:
//! it is stopped whenever its Linux shows such a seat and can't start, also after a restart,
//! until the user is let copy seats, and is blocked again if that ends; a company delivery is
//! never watched. Accounts run on cm-instance's fake hypervisor, whose guest plays the Claude
//! sign-in.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::io::{Read, Write};
use std::iter;
use std::path::{Path, PathBuf};

use cm_client::Client;
use cm_daemon::Endpoints;
use cm_daemon::auth::fake::FakeAccountServer;
use cm_model::{BackupPassword, HardwareArch, HardwareProfile, InstanceId};
use cm_proto::{
    ApiError, CreateAccountArchive, DeliveryState, ErrorCode, Event, InstancePatch, InstanceState,
    InstanceStatus, InstanceTarget, NoticeCode, OpenAccountArchive, StartInstance, StopInstance,
    UpdateInstance, method,
};
use common::membership::{self, EMAIL};
use common::real::{RealDaemon, exit_ip_service};
use common::{TestDaemon, create_instance, eventually, fast_timing, next_event};

const SEAT: &str = "seat@example.com";
/// A personal Claude account, on no list.
const OWN: &str = "own@example.com";
const PASSWORD: &str = "portable account password";

/// Copies are made one at a time in a process.
static ARCHIVES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn password() -> BackupPassword {
    BackupPassword::from(PASSWORD.to_owned())
}

fn open(path: &Path) -> OpenAccountArchive {
    OpenAccountArchive {
        path: path.to_str().unwrap().into(),
        password: password(),
        operation: None,
    }
}

fn endpoints(server: &FakeAccountServer) -> Endpoints {
    Endpoints {
        exit_ip: exit_ip_service(),
        ..membership::endpoints(server, membership::quick())
    }
}

/// A server with the user and `SEAT` listed (its monitoring off unless `is_monitored`), asked
/// for the list every second.
async fn server_listing(is_monitored: bool) -> FakeAccountServer {
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    if is_monitored {
        server.set_monitored_mailboxes(&[SEAT]);
    } else {
        server.set_unmonitored_mailboxes(&[SEAT]);
    }
    server.set_monitoring_refresh(1);
    server
}

/// A signed-in daemon with the ready account "Work", whose Linux is signed in to `SEAT`.
async fn signed_in_daemon(server: &FakeAccountServer) -> (RealDaemon, Client) {
    let (daemon, client, _) =
        RealDaemon::with_ready_accounts_and(&["Work"], endpoints(server)).await;
    membership::sign_in(&client, server, EMAIL).await;
    daemon.hypervisor.os.lock().unwrap().signed_in_email = Some(SEAT.to_owned());
    (daemon, client)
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

async fn start(client: &Client, name: &str) -> Result<InstanceStatus, ApiError> {
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: name.into(),
            wait: true,
        })
        .await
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

async fn export(client: &Client, id: InstanceId, folder: &Path) -> Result<PathBuf, ApiError> {
    let path = std::fs::canonicalize(folder)
        .unwrap()
        .join(format!("{id}.cmaccount"));
    client
        .call::<method::AccountArchiveCreate>(CreateAccountArchive {
            instance_id: id,
            path: path.to_str().unwrap().into(),
            password: password(),
            overwrite: false,
            without_browser: false,
            without_codex_worktrees: false,
            operation: None,
        })
        .await
        .map(|_| path)
}

/// A copy of a fresh account `name`, as an App from before 0.1.38 makes it: without the
/// Claude address. Its hardware is one the fake hypervisor can create Linux for.
async fn old_copy(folder: &Path, name: &str) -> PathBuf {
    let source = TestDaemon::start().await;
    let client = source.client().await;
    let instance = create_instance(&client, name, None).await.instance;
    let path = export(&client, instance.id, folder).await.unwrap();
    source.stop().await;
    let hardware = HardwareProfile::generate(HardwareArch::host(), [0x55; 32], &[]).unwrap();
    rewrite(&path, |manifest| {
        manifest["instance"]["hardware"] = serde_json::to_value(&hardware).unwrap();
    });
    path
}

/// The copy at `path` as an App whose worker read `email` in its Linux makes it: the address
/// in the account record, everything else the same.
fn stamp(path: &Path, email: &str) {
    rewrite(path, |manifest| {
        manifest["instance"]["claudeEmail"] = email.into();
    });
}

/// Changes the manifest of the copy at `path` and encrypts it again with the same password.
fn rewrite(path: &Path, edit: impl FnOnce(&mut serde_json::Value)) {
    let secret = password().secret().clone();
    let decryptor = age::Decryptor::new(std::fs::File::open(path).unwrap()).unwrap();
    let identity = age::scrypt::Identity::new(secret.clone());
    let mut plain = Vec::new();
    decryptor
        .decrypt(iter::once(&identity as &dyn age::Identity))
        .unwrap()
        .read_to_end(&mut plain)
        .unwrap();
    assert_eq!(&plain[..8], b"CMACCT1\0");
    let length = u32::from_be_bytes(plain[8..12].try_into().unwrap()) as usize;
    let mut manifest: serde_json::Value = serde_json::from_slice(&plain[12..12 + length]).unwrap();
    edit(&mut manifest);
    let json = serde_json::to_vec(&manifest).unwrap();
    let mut stamped = b"CMACCT1\0".to_vec();
    stamped.extend(u32::try_from(json.len()).unwrap().to_be_bytes());
    stamped.extend(json);
    stamped.extend(&plain[12 + length..]);
    let mut recipient = age::scrypt::Recipient::new(secret);
    recipient.set_work_factor(4);
    let encryptor =
        age::Encryptor::with_recipients(iter::once(&recipient as &dyn age::Recipient)).unwrap();
    let mut writer = encryptor
        .wrap_output(std::fs::File::create(path).unwrap())
        .unwrap();
    writer.write_all(&stamped).unwrap();
    writer.finish().unwrap();
}

/// The proxy "Work" has, for another account.
async fn give_proxy(client: &Client, id: InstanceId) {
    let proxy = client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap()
        .instance
        .proxy_id;
    client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id,
            patch: InstancePatch {
                proxy_id: proxy,
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
}

fn refused(result: Result<impl std::fmt::Debug, ApiError>) -> bool {
    result.is_err_and(|error| error.code == ErrorCode::AccountCopyRestricted)
}

/// Waits for the notice that `id` was stopped as a blocked copy.
async fn stopped_as_a_copy(events: &mut cm_client::EventStream, id: InstanceId) {
    let notice = next_event(events, |event| {
        matches!(event, Event::Notice(notice) if notice.code == NoticeCode::AccessEnded
            && notice.instance == Some(id))
    })
    .await;
    let Event::Notice(notice) = notice else {
        unreachable!()
    };
    assert_eq!(
        notice.params.get("reason").map(String::as_str),
        Some("account_copy_restricted")
    );
}

#[tokio::test]
async fn an_account_signed_in_to_a_listed_seat_cant_be_exported_even_offline() {
    let _archives = ARCHIVES.lock().await;
    let server = server_listing(true).await;
    let (daemon, client) = signed_in_daemon(&server).await;
    let work = status(&client, "Work").await;
    assert!(!work.copy_restricted && !work.copy_blocked);
    start(&client, "Work").await.unwrap();
    eventually(|| async { status(&client, "Work").await.copy_restricted }).await;
    stop(&client, "Work").await;
    let id = client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap()
        .instance
        .id;
    let files = tempfile::tempdir().unwrap();
    assert!(refused(export(&client, id, files.path()).await));
    assert!(
        std::fs::read_dir(files.path()).unwrap().next().is_none(),
        "nothing was written"
    );
    assert!(
        !status(&client, "Work").await.copy_blocked,
        "it still starts"
    );

    // Offline after a restart: the list and the sign-in kept from before still say so.
    server.set_unreachable(true);
    let daemon = daemon.restart(endpoints(&server)).await;
    let client = daemon.client().await;
    eventually(|| async { status(&client, "Work").await.copy_restricted }).await;
    assert!(refused(export(&client, id, files.path()).await));

    // Once the company lets this user copy seats, the next list lifts it.
    server.set_unreachable(false);
    server.set_seat_copy_allowed(EMAIL, true);
    eventually(|| async { !status(&client, "Work").await.copy_restricted }).await;
    daemon.stop().await;
}

#[tokio::test]
async fn an_old_copy_holding_a_listed_seat_stops_at_its_first_boot_until_allowed() {
    let _archives = ARCHIVES.lock().await;
    let files = tempfile::tempdir().unwrap();
    let path = old_copy(files.path(), "Portable").await;
    let server = server_listing(false).await;
    let (daemon, client) = signed_in_daemon(&server).await;
    let imported = client
        .call::<method::AccountArchiveImport>(open(&path))
        .await
        .unwrap();
    give_proxy(&client, imported.id).await;
    let name = imported.name.as_str().to_owned();
    assert!(
        !status(&client, &name).await.copy_blocked,
        "unknown until its first boot"
    );

    let mut events = client.subscribe(None).await.unwrap();
    start(&client, &name).await.unwrap();
    stopped_as_a_copy(&mut events, imported.id).await;
    eventually(|| async {
        let status = status(&client, &name).await;
        status.copy_blocked && status.copy_restricted && status.state == InstanceState::Stopped
    })
    .await;
    assert!(refused(start(&client, &name).await));
    assert!(
        daemon.daemon.paths.instance_dir(imported.id).exists(),
        "nothing is deleted"
    );

    // Still blocked after a restart, before any list arrives.
    server.set_unreachable(true);
    let daemon = daemon.restart(endpoints(&server)).await;
    let client = daemon.client().await;
    assert!(refused(start(&client, &name).await));
    eventually(|| async { status(&client, &name).await.copy_blocked }).await;

    server.set_unreachable(false);
    server.set_seat_copy_allowed(EMAIL, true);
    eventually(|| async { !status(&client, &name).await.copy_blocked }).await;
    start(&client, &name).await.unwrap();
    assert!(!status(&client, &name).await.copy_blocked);
    daemon.stop().await;
}

#[tokio::test]
async fn a_copy_naming_a_listed_seat_is_refused_but_a_delivered_one_is_not() {
    let _archives = ARCHIVES.lock().await;
    let files = tempfile::tempdir().unwrap();
    let path = old_copy(files.path(), "Portable").await;
    stamp(&path, " Seat@Example.com");
    let older = old_copy(files.path(), "Older").await;
    let delivered = old_copy(files.path(), "Delivered").await;
    stamp(&delivered, SEAT);
    let delivered = std::fs::read(&delivered).unwrap();

    let server = server_listing(false).await;
    let daemon = membership::daemon(&server, fast_timing()).await;
    let client = daemon.client().await;
    membership::sign_in(&client, &server, EMAIL).await;
    eventually(|| async {
        refused(
            client
                .call::<method::AccountArchiveInspect>(open(&path))
                .await,
        )
    })
    .await;
    assert!(refused(
        client
            .call::<method::AccountArchiveImport>(open(&path))
            .await
    ));
    assert!(
        client
            .call::<method::InstanceList>(())
            .await
            .unwrap()
            .is_empty()
    );
    // A copy that doesn't name its seat comes in, to be checked when it first boots.
    client
        .call::<method::AccountArchiveInspect>(open(&older))
        .await
        .unwrap();
    let older = client
        .call::<method::AccountArchiveImport>(open(&older))
        .await
        .unwrap();

    // The company's delivery of the same copy is never checked.
    let mut events = client.subscribe(None).await.unwrap();
    let delivery = server.add_delivery(
        EMAIL,
        if cfg!(windows) {
            "windows-x64"
        } else {
            "macos-arm64"
        },
        "Delivered.cmaccount",
        delivered,
        PASSWORD,
    );
    next_event(&mut events, |event| {
        matches!(event, Event::DeliveryChanged(update)
            if update.id == delivery && update.state == DeliveryState::Imported)
    })
    .await;
    let accounts = client.call::<method::InstanceList>(()).await.unwrap();
    assert_eq!(accounts.len(), 2);
    let delivered = accounts
        .iter()
        .find(|view| view.instance.id != older.id)
        .unwrap();
    assert!(!delivered.status.copy_blocked);

    server.set_seat_copy_allowed(EMAIL, true);
    eventually(|| async {
        client
            .call::<method::AccountArchiveInspect>(open(&path))
            .await
            .is_ok()
    })
    .await;
    client
        .call::<method::AccountArchiveImport>(open(&path))
        .await
        .unwrap();
    daemon.stop().await;
}

#[tokio::test]
async fn a_copy_naming_its_own_account_is_still_watched_and_blocked_once_it_shows_a_seat() {
    let _archives = ARCHIVES.lock().await;
    let files = tempfile::tempdir().unwrap();
    let path = old_copy(files.path(), "Portable").await;
    // The address a copy names is only ever a reason to refuse it, never to trust it.
    stamp(&path, OWN);
    let server = server_listing(false).await;
    let (daemon, client) = signed_in_daemon(&server).await;
    daemon.hypervisor.os.lock().unwrap().signed_in_email = Some(OWN.to_owned());
    let imported = client
        .call::<method::AccountArchiveImport>(open(&path))
        .await
        .unwrap();
    give_proxy(&client, imported.id).await;
    let name = imported.name.as_str().to_owned();
    start(&client, &name).await.unwrap();
    eventually(|| async { status(&client, &name).await.signed_in_as.as_deref() == Some(OWN) })
        .await;
    let running = status(&client, &name).await;
    assert!(!running.copy_blocked && !running.copy_restricted);
    stop(&client, &name).await;

    // Its browser kept the seat's sign-in: one `claude /login` later, the next reading of
    // Linux's sign-in blocks it.
    daemon.hypervisor.os.lock().unwrap().signed_in_email = Some(SEAT.to_owned());
    let mut events = client.subscribe(None).await.unwrap();
    let _ = start(&client, &name).await;
    stopped_as_a_copy(&mut events, imported.id).await;
    eventually(|| async {
        let status = status(&client, &name).await;
        status.copy_blocked && status.state == InstanceState::Stopped
    })
    .await;
    assert!(refused(start(&client, &name).await));

    // Let copy seats, it may start again; once that ends, the next list blocks it again as
    // its Linux was last seen.
    server.set_seat_copy_allowed(EMAIL, true);
    eventually(|| async { !status(&client, &name).await.copy_blocked }).await;
    server.set_seat_copy_allowed(EMAIL, false);
    eventually(|| async { status(&client, &name).await.copy_blocked }).await;
    let daemon = daemon.restart(endpoints(&server)).await;
    let client = daemon.client().await;
    assert!(refused(start(&client, &name).await), "after a restart too");
    assert!(daemon.daemon.paths.instance_dir(imported.id).exists());
    daemon.stop().await;
}

#[tokio::test]
async fn an_account_whose_linux_signed_out_of_claude_is_no_longer_taken_for_a_seat() {
    let _archives = ARCHIVES.lock().await;
    let server = server_listing(false).await;
    let (daemon, client, ids) =
        RealDaemon::with_ready_accounts_and(&["Work", "Seat"], endpoints(&server)).await;
    membership::sign_in(&client, &server, EMAIL).await;
    daemon.hypervisor.os.lock().unwrap().signed_in_email = Some(SEAT.to_owned());
    for name in ["Work", "Seat"] {
        start(&client, name).await.unwrap();
        eventually(|| async { status(&client, name).await.copy_restricted }).await;
        stop(&client, name).await;
    }
    let files = tempfile::tempdir().unwrap();
    assert!(refused(export(&client, ids[0], files.path()).await));

    // `claude /logout` in Work's Linux: its next start reads nobody.
    daemon.hypervisor.os.lock().unwrap().signed_in_email = None;
    start(&client, "Work").await.unwrap();
    eventually(|| async { !status(&client, "Work").await.copy_restricted }).await;
    stop(&client, "Work").await;
    assert!(
        !refused(export(&client, ids[0], files.path()).await),
        "not refused as a seat"
    );

    // What was kept across a restart forgot it too, while Seat is still taken for one.
    let daemon = daemon.restart(endpoints(&server)).await;
    let client = daemon.client().await;
    eventually(|| async { status(&client, "Seat").await.copy_restricted }).await;
    assert!(!status(&client, "Work").await.copy_restricted);
    daemon.stop().await;
}

#[tokio::test]
async fn the_last_list_holds_without_a_list_and_signed_out_until_a_new_one_replaces_it() {
    let _archives = ARCHIVES.lock().await;
    let files = tempfile::tempdir().unwrap();
    let stamped = old_copy(files.path(), "Portable").await;
    stamp(&stamped, SEAT);
    let server = server_listing(true).await;
    let (daemon, client) = signed_in_daemon(&server).await;
    start(&client, "Work").await.unwrap();
    eventually(|| async {
        let work = status(&client, "Work").await;
        work.copy_restricted && work.monitored
    })
    .await;
    stop(&client, "Work").await;
    let id = client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap()
        .instance
        .id;

    // The server has no list any more: the seat isn't monitored, still not to be copied.
    server.set_monitoring_list_missing(true);
    eventually(|| async { !status(&client, "Work").await.monitored }).await;
    assert!(status(&client, "Work").await.copy_restricted);
    assert!(refused(export(&client, id, files.path()).await));

    // Signed out of Claude Manager, and after a restart signed out.
    client.call::<method::AuthLogout>(()).await.unwrap();
    assert!(refused(export(&client, id, files.path()).await));
    let daemon = daemon.restart(endpoints(&server)).await;
    let client = daemon.client().await;
    assert!(refused(
        client
            .call::<method::AccountArchiveInspect>(open(&stamped))
            .await
    ));

    // Another user's list, whitelisted, replaces it as soon as it arrives.
    server.set_monitoring_list_missing(false);
    server.create_user("other@example.com");
    server.set_seat_copy_allowed("other@example.com", true);
    membership::sign_in(&client, &server, "other@example.com").await;
    eventually(|| async {
        client
            .call::<method::AccountArchiveInspect>(open(&stamped))
            .await
            .is_ok()
    })
    .await;
    assert!(!status(&client, "Work").await.copy_restricted);
    daemon.stop().await;
}
