//! Account copies the company delivers, end to end against the in-process stand-in for the
//! server: listed, downloaded (resuming a broken download), claimed, imported with its proxy
//! as an ordinary one of the user's, and reported; a proxy the server sets through the
//! delivery is no longer taken (the mailbox list sets them now, `tests/company_proxy.rs`); a
//! delivery for the other platform is never touched, a failure is reported with its code, a
//! hand-imported copy is the same, and no password reaches the log. A file of its own, because
//! the log subscriber is process-wide.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use cm_client::Client;
use cm_daemon::auth::fake::FakeAccountServer;
use cm_model::{BackupPassword, ProxyCredentials};
use cm_platform::SecretStore;
use cm_proto::{
    CreateAccountArchive, DeleteInstance, DeliveryState, ErrorCode, Event, InstancePatch,
    InstanceView, NewInstance, NewProxy, OpenAccountArchive, ResourcesPatch, UpdateInstance,
    method,
};
use common::membership::{self, EMAIL};
use common::{TestDaemon, eventually, fast_timing, next_event};

const HOST: &str = "hidden-proxy.delivery.test";
const PORT: u16 = 41_234;
const USER: &str = "delivery-proxy-user";
const PASSWORD: &str = "delivery-proxy-pass";
const NEW_HOST: &str = "replacement-proxy.delivery.test";
const NEW_PORT: u16 = 41_235;
const NEW_USER: &str = "replacement-user";
const NEW_PASSWORD: &str = "replacement-pass";
const ARCHIVE_PASSWORD: &str = "delivered archive password";

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Captured {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

fn platform() -> &'static str {
    if cfg!(windows) {
        "windows-x64"
    } else {
        "macos-arm64"
    }
}

fn other_platform() -> &'static str {
    if cfg!(windows) {
        "macos-arm64"
    } else {
        "windows-x64"
    }
}

fn password() -> BackupPassword {
    BackupPassword::from(ARCHIVE_PASSWORD.to_owned())
}

/// Exports the account `name`, whose proxy is the one the test hides, into `folder`.
async fn export(client: &Client, proxy: cm_model::ProxyId, name: &str, folder: &Path) -> PathBuf {
    let instance = client
        .call::<method::InstanceCreate>(NewInstance {
            name: name.into(),
            proxy_id: Some(proxy),
            color: None,
            timezone: Some("Asia/Taipei".into()),
            locale: None,
            follow_proxy_region: None,
            resources: ResourcesPatch::default(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            has_claude: true,
            has_codex: false,
        })
        .await
        .unwrap()
        .instance;
    let path = std::fs::canonicalize(folder)
        .unwrap()
        .join(format!("{name}.cmaccount"));
    client
        .call::<method::AccountArchiveCreate>(CreateAccountArchive {
            instance_id: instance.id,
            path: path.to_str().unwrap().into(),
            password: password(),
            overwrite: false,
            without_browser: false,
            without_codex_worktrees: false,
            operation: None,
        })
        .await
        .unwrap();
    path
}

async fn instances(client: &Client) -> Vec<InstanceView> {
    client.call::<method::InstanceList>(()).await.unwrap()
}

#[tokio::test]
async fn delivered_accounts_arrive_with_an_ordinary_proxy() {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_env_filter(
            "cm_daemon=trace,cm_instance=trace,cm_netstack=trace,cm_platform=trace,cm_store=trace",
        )
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .without_time()
        .finish();
    tracing::subscriber::set_global_default(subscriber).unwrap();

    // The admin's computer: two accounts behind the proxy the company keeps to itself.
    let source = TestDaemon::start().await;
    let admin = source.client().await;
    let proxy = admin
        .call::<method::ProxyCreate>(NewProxy {
            name: "Company route".into(),
            host: HOST.into(),
            port: PORT,
            link: None,
            credentials: Some(ProxyCredentials {
                username: USER.into(),
                password: PASSWORD.into(),
            }),
            front: None,
        })
        .await
        .unwrap()
        .id;
    let files = tempfile::tempdir().unwrap();
    let delivered = export(&admin, proxy, "Work", files.path()).await;
    let by_hand = export(&admin, proxy, "Home", files.path()).await;
    let bytes = std::fs::read(&delivered).unwrap();

    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    let elsewhere = server.add_delivery(
        EMAIL,
        other_platform(),
        "Work for the other platform.cmaccount",
        bytes.clone(),
        ARCHIVE_PASSWORD,
    );
    let id = server.add_delivery(
        EMAIL,
        platform(),
        "Work 2026-11-16.cmaccount",
        bytes.clone(),
        ARCHIVE_PASSWORD,
    );
    server.cut_next_download(bytes.len() / 2);

    // The employee's computer signs in and gets it without being asked.
    let daemon = membership::daemon(&server, fast_timing()).await;
    let client = daemon.client().await;
    let mut events = client.subscribe(None).await.unwrap();
    membership::sign_in(&client, &server, EMAIL).await;
    let imported = next_event(&mut events, |event| {
        matches!(event, Event::DeliveryChanged(update) if update.state == DeliveryState::Imported)
    })
    .await;
    let Event::DeliveryChanged(update) = imported else {
        unreachable!()
    };
    assert_eq!(update.id, id);
    assert_eq!(update.account_name.as_deref(), Some("Work"));
    eventually(|| async { server.delivery(&id).unwrap().status == "imported" }).await;

    let requests = server.requests();
    let file = format!("/v1/deliveries/{id}/file");
    let downloads: Vec<_> = requests
        .iter()
        .filter(|request| request.path == file)
        .collect();
    assert!(downloads.len() >= 2, "{downloads:?}");
    assert_eq!(
        downloads.last().unwrap().range.as_deref(),
        Some(format!("bytes={}-", bytes.len() / 2).as_str()),
        "the broken download resumed"
    );
    // The start also travels in the address, for a CDN that drops `Range`.
    assert_eq!(
        downloads.last().unwrap().query.as_deref(),
        Some(format!("offset={}", bytes.len() / 2).as_str())
    );
    assert!(
        requests
            .iter()
            .all(|request| !request.path.contains(&elsewhere)),
        "the other platform's delivery is never touched"
    );
    assert_eq!(server.delivery(&elsewhere).unwrap().status, "pending");

    let views = instances(&client).await;
    assert_eq!(views.len(), 1);
    let work = views[0].clone();
    // Its proxy arrives as an ordinary one: only the mailbox list makes it the company's.
    assert!(!work.proxy_hidden && !work.managed);
    assert_eq!(work.instance.name.as_str(), "Work");
    let record = server.delivery(&id).unwrap();
    assert_eq!(
        record.account_id.as_deref(),
        Some(work.instance.id.to_string().as_str())
    );
    assert_eq!(record.account_name.as_deref(), Some("Work"));
    assert!(!record.has_file);
    let listed = client.call::<method::ProxyList>(()).await.unwrap();
    assert_eq!(listed.len(), 1);
    let route = listed[0].clone();
    assert_eq!(Some(route.id), work.instance.proxy_id);
    assert_eq!(route.name.as_str(), "Company route");
    assert_eq!(
        (route.host.to_string().as_str(), route.port.get()),
        (HOST, PORT)
    );
    assert!(route.has_credentials);
    let credentials = daemon.secrets.proxy_credentials(route.id).unwrap().unwrap();
    assert_eq!(credentials.username, USER);
    assert!(daemon.secrets.hidden_proxy(route.id).unwrap().is_none());
    assert_eq!(
        std::fs::read_dir(daemon.paths.data_dir().join("deliveries"))
            .unwrap()
            .count(),
        0,
        "the downloaded copy is gone"
    );

    // The user may switch it like any other.
    let mine = client
        .call::<method::ProxyCreate>(NewProxy {
            name: "Mine".into(),
            host: "127.0.0.1".into(),
            port: 1080,
            credentials: None,
            link: None,
            front: None,
        })
        .await
        .unwrap()
        .id;
    let switched = client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: work.instance.id,
            patch: InstancePatch {
                proxy_id: Some(mine),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
    assert_eq!(switched.instance.proxy_id, Some(mine));

    // A replacement through the delivery is no longer taken: the mailbox list sets proxies now.
    server.set_delivery_proxy(&id, NEW_HOST, NEW_PORT, Some((NEW_USER, NEW_PASSWORD)));
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    assert_eq!(server.delivery(&id).unwrap().applied_revision, None);
    assert_eq!(
        instances(&client).await[0].instance.proxy_id,
        Some(mine),
        "nothing changed"
    );
    assert!(
        server
            .requests()
            .iter()
            .all(|request| request.path != "/v1/managed-accounts"),
        "the old replacement endpoint is not read"
    );

    // A copy imported by hand is the same: its proxy gets the next free name.
    let home = client
        .call::<method::AccountArchiveImport>(OpenAccountArchive {
            path: by_hand.to_str().unwrap().into(),
            password: password(),
            operation: None,
        })
        .await
        .unwrap();
    let home = instances(&client)
        .await
        .into_iter()
        .find(|view| view.instance.id == home.id)
        .unwrap();
    assert!(!home.proxy_hidden && !home.managed);
    let names: Vec<String> = client
        .call::<method::ProxyList>(())
        .await
        .unwrap()
        .into_iter()
        .map(|proxy| proxy.name.as_str().to_owned())
        .collect();
    assert_eq!(names, ["Company route", "Company route (2)", "Mine"]);

    // A copy that can't be opened is reported with its code and tried again later.
    let broken = server.add_delivery(
        EMAIL,
        platform(),
        "Broken.cmaccount",
        bytes.clone(),
        "not the archive password",
    );
    let failed = next_event(&mut events, |event| {
        matches!(event, Event::DeliveryChanged(update) if update.id == broken && update.state == DeliveryState::Failed)
    })
    .await;
    let Event::DeliveryChanged(failed) = failed else {
        unreachable!()
    };
    assert_eq!(
        failed.error.as_ref().unwrap().code,
        ErrorCode::BackupWrongPassword
    );
    eventually(|| async {
        let record = server.delivery(&broken).unwrap();
        record.attempts >= 1 && record.last_code.as_deref() == Some("backup_wrong_password")
    })
    .await;
    assert_eq!(instances(&client).await.len(), 2);

    // Deleting the delivered account leaves the proxies to the user.
    client
        .call::<method::InstanceDelete>(DeleteInstance {
            id: work.instance.id,
            confirm: work.instance.command(),
            delete_proxy: false,
        })
        .await
        .unwrap();
    assert!(
        client
            .call::<method::ProxyList>(())
            .await
            .unwrap()
            .iter()
            .any(|proxy| proxy.id == route.id)
    );

    let log = captured.text();
    for secret in [
        PASSWORD,
        NEW_PASSWORD,
        ARCHIVE_PASSWORD,
        "not the archive password",
    ] {
        assert!(!log.contains(secret), "the log shows {secret}");
    }
    assert!(
        log.contains("imported a delivered account"),
        "the log is captured"
    );
}
