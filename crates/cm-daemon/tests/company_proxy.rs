//! Company-managed proxies through the mailbox list, end to end against the in-process account
//! server, with accounts on cm-instance's fake hypervisor. An account whose Linux is signed in
//! to a listed seat gets a hidden copy of the user's proxy at once (the user's own stays with
//! the other accounts) and can't change it; the company's replacement, SOCKS5 or a VLESS link,
//! is applied within a heartbeat and acknowledged, and a running account switches at once; a
//! link that can't be read is never acknowledged; a restart acknowledges a revision again
//! without applying it again; the account stays company-managed once monitoring stops; and
//! neither the views nor the log show the company's proxy. A file of its own, because the log
//! subscriber is process-wide.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cm_client::Client;
use cm_daemon::Endpoints;
use cm_daemon::auth::fake::FakeAccountServer;
use cm_instance::testing::{MockSocks, SocksReply};
use cm_model::ProxyId;
use cm_platform::SecretStore;
use cm_proto::{
    ApiError, CredentialsChange, ErrorCode, FrontChange, InstancePatch, InstanceTarget,
    InstanceView, NewInstance, ProxyLocationChange, ProxyPatch, ProxyTarget, ResourcesPatch,
    StartInstance, StopInstance, UpdateInstance, UpdateProxy, method,
};
use common::eventually;
use common::membership::{self, EMAIL};
use common::real::{RealDaemon, exit_ip_service};

const SEAT: &str = "seat@example.com";
const USER: &str = "company-proxy-user";
const PASSWORD: &str = "company-proxy-pass";
const UUID: &str = "5f3c1b2a-8d4e-4f6a-9b7c-0e1d2c3b4a59";
const NODE: &str = "company-node.example.com";
const BAD_LINK: &str = "nonsense://company-unreadable-secret";
/// Far more than the heartbeat (300 ms in tests) and the apply take.
const HEARTBEAT_BOUND: Duration = Duration::from_secs(5);

fn vless() -> String {
    format!(
        "vless://{UUID}@{NODE}:8443?encryption=none&security=tls&sni={NODE}&type=ws\
         &path=%2Fcompany-path#Company"
    )
}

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

fn endpoints(server: &FakeAccountServer) -> Endpoints {
    Endpoints {
        exit_ip: exit_ip_service(),
        ..membership::endpoints(server, membership::quick())
    }
}

async fn view(client: &Client, name: &str) -> InstanceView {
    client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: name.into(),
        })
        .await
        .unwrap()
}

async fn listed(client: &Client) -> Vec<ProxyId> {
    client
        .call::<method::ProxyList>(())
        .await
        .unwrap()
        .into_iter()
        .map(|proxy| proxy.id)
        .collect()
}

async fn start(client: &Client) {
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
}

async fn stop(client: &Client) {
    client
        .call::<method::InstanceStop>(StopInstance {
            instance: "Work".into(),
            force: false,
        })
        .await
        .unwrap();
}

fn hidden(daemon: &RealDaemon, id: ProxyId) -> String {
    let bytes = daemon.daemon.secrets.hidden_proxy(id).unwrap().unwrap();
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn dns_connects(socks: &MockSocks) -> usize {
    socks
        .connects()
        .iter()
        .filter(|connect| connect.port == 53)
        .count()
}

/// Everything the user might try on a company-managed account's proxy.
async fn refusals(client: &Client, account: &InstanceView, mine: ProxyId) -> Vec<ApiError> {
    let hidden = account.instance.proxy_id;
    let correction = serde_json::from_value(serde_json::json!({
        "exitIp": "198.51.100.7", "country": "Japan", "countryCode": "JP",
        "region": null, "city": "Tokyo", "timezone": "Asia/Tokyo"
    }))
    .unwrap();
    let mut refused = vec![
        client
            .call::<method::InstanceUpdate>(UpdateInstance {
                id: account.instance.id,
                patch: InstancePatch {
                    proxy_id: Some(mine),
                    ..InstancePatch::default()
                },
            })
            .await
            .unwrap_err(),
        client
            .call::<method::InstanceUpdate>(UpdateInstance {
                id: account.instance.id,
                patch: InstancePatch {
                    proxy_location_override: Some(ProxyLocationChange::Set(correction)),
                    ..InstancePatch::default()
                },
            })
            .await
            .unwrap_err(),
    ];
    if let Some(hidden) = hidden {
        refused.push(
            client
                .call::<method::ProxyUpdate>(UpdateProxy {
                    id: hidden,
                    patch: ProxyPatch {
                        host: Some("127.0.0.1".into()),
                        ..ProxyPatch::default()
                    },
                    credentials: CredentialsChange::Keep,
                    front: FrontChange::Keep,
                })
                .await
                .unwrap_err(),
        );
        refused.push(
            client
                .call::<method::ProxyDelete>(ProxyTarget { id: hidden })
                .await
                .unwrap_err(),
        );
        refused.push(
            client
                .call::<method::InstanceCreate>(NewInstance {
                    name: "Borrower".into(),
                    proxy_id: Some(hidden),
                    color: None,
                    timezone: None,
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
                .unwrap_err(),
        );
    }
    refused
}

#[tokio::test]
async fn a_listed_seat_hands_the_account_proxy_to_the_company() {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_env_filter("cm_daemon=trace,cm_instance=debug,cm_store=trace")
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .without_time()
        .finish();
    tracing::subscriber::set_global_default(subscriber).unwrap();

    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    server.set_monitored_mailboxes(&[SEAT]);
    server.set_monitoring_refresh(1);
    // The backend offers proxies from 0.1.32 on; this build may still say 0.1.31.
    server.set_mailbox_proxy_floor(cm_proto::VERSION);
    let (daemon, client, _) =
        RealDaemon::with_ready_accounts_and(&["Work", "Home"], endpoints(&server)).await;
    let mine = view(&client, "Home").await.instance.proxy_id.unwrap();
    membership::sign_in(&client, &server, EMAIL).await;
    daemon.hypervisor.os.lock().unwrap().signed_in_email = Some(SEAT.to_owned());
    start(&client).await;

    // Once its seat is seen, the account keeps a hidden copy of the user's proxy.
    eventually(|| async {
        let work = view(&client, "Work").await;
        work.proxy_hidden && work.managed && work.instance.proxy_id != Some(mine)
    })
    .await;
    let work = view(&client, "Work").await;
    assert!(work.status.monitored);
    assert!(work.instance.proxy_location_override.is_none());
    let copied = work.instance.proxy_id.unwrap();
    assert_eq!(
        listed(&client).await,
        [mine],
        "the copy is not listed; the user's own stays"
    );
    let home = view(&client, "Home").await;
    assert_eq!(home.instance.proxy_id, Some(mine));
    assert!(!home.proxy_hidden && !home.managed);
    let port = daemon.socks.address().port();
    assert!(hidden(&daemon, copied).contains(&format!("\"port\":{port}")));
    let vm = daemon.last_vm();
    assert!(vm.ask_dns("copy.example").await.is_some(), "same way out");
    for refusal in refusals(&client, &work, mine).await {
        assert_eq!(refusal.code, ErrorCode::ProxyManaged, "{refusal:?}");
    }

    // The company sets a SOCKS5 proxy: the running account takes it at once and says so.
    let second = MockSocks::with_credentials(USER, PASSWORD).await;
    second.reply("8.8.8.8", 53, SocksReply::Echo);
    let set_at = Instant::now();
    server.set_mailbox_proxy(
        SEAT,
        "127.0.0.1",
        second.address().port(),
        Some((USER, PASSWORD)),
    );
    eventually(|| async { server.mailbox_proxy(SEAT).unwrap().applied == 1 }).await;
    assert!(set_at.elapsed() < HEARTBEAT_BOUND, "{:?}", set_at.elapsed());
    let stored = hidden(&daemon, copied);
    assert!(stored.contains(USER) && stored.contains(PASSWORD));
    let work = view(&client, "Work").await;
    assert_eq!(work.instance.proxy_id, Some(copied), "it keeps its id");
    assert!(work.proxy_hidden && work.managed);
    let old_route = dns_connects(&daemon.socks);
    assert!(vm.ask_dns("after.example").await.is_some());
    assert!(dns_connects(&second) > 0, "the running account switched");
    assert_eq!(dns_connects(&daemon.socks), old_route);

    // A link that can't be read changes nothing and is never acknowledged.
    server.set_mailbox_proxy_link(SEAT, BAD_LINK);
    let reports = server.monitoring_reports().len();
    eventually(|| async { server.monitoring_reports().len() >= reports + 4 }).await;
    assert_eq!(server.mailbox_proxy(SEAT).unwrap().applied, 1);
    assert!(hidden(&daemon, copied).contains(USER));

    // A VLESS link replaces it like any other (stopped: nodes run in Xray-core, which tests
    // don't have).
    stop(&client).await;
    let set_at = Instant::now();
    server.set_mailbox_proxy_link(SEAT, &vless());
    eventually(|| async { server.mailbox_proxy(SEAT).unwrap().applied == 3 }).await;
    assert!(set_at.elapsed() < HEARTBEAT_BOUND, "{:?}", set_at.elapsed());
    let stored: serde_json::Value = serde_json::from_str(&hidden(&daemon, copied)).unwrap();
    assert_eq!(stored["version"], 2);
    assert_eq!(stored["host"], NODE);
    assert!(stored["core"]["outbounds"].to_string().contains(UUID));
    assert_eq!(view(&client, "Work").await.instance.proxy_id, Some(copied));
    assert_eq!(listed(&client).await, [mine]);

    // After a restart, the same revision offered again (its acknowledgment lost) is only
    // acknowledged: the secret changed behind the daemon's back stays as it is.
    let tampered = format!(
        r#"{{"host":"127.0.0.1","port":{},"username":"tamper-marker","password":"x"}}"#,
        second.address().port()
    );
    daemon
        .daemon
        .secrets
        .set_hidden_proxy(copied, tampered.as_bytes())
        .unwrap();
    server.forget_mailbox_acknowledgment(SEAT);
    let acknowledged = server.mailbox_acknowledgments().len();
    let daemon = daemon.restart(endpoints(&server)).await;
    let client = daemon.client().await;
    // The seat carries over the restart, though its Linux is off.
    eventually(|| async { server.mailbox_proxy(SEAT).unwrap().applied == 3 }).await;
    let again = server.mailbox_acknowledgments().split_off(acknowledged);
    assert!(
        !again.is_empty() && again.iter().all(|ack| *ack == (SEAT.to_owned(), 3)),
        "{again:?}"
    );
    assert!(hidden(&daemon, copied).contains("tamper-marker"));

    // Monitoring stops; the account stays the company's.
    server.set_monitored_mailboxes(&[]);
    eventually(|| async { !view(&client, "Work").await.status.monitored }).await;
    let work = view(&client, "Work").await;
    assert!(work.proxy_hidden && work.managed);
    assert_eq!(work.instance.proxy_id, Some(copied));
    for refusal in refusals(&client, &work, mine).await {
        assert_eq!(refusal.code, ErrorCode::ProxyManaged, "{refusal:?}");
    }
    let shown = serde_json::to_string(&work).unwrap();
    for secret in [USER, NODE, UUID, &second.address().port().to_string()] {
        assert!(!shown.contains(secret), "the view shows {secret}");
    }
    daemon.stop().await;

    let log = String::from_utf8_lossy(&captured.0.lock().unwrap()).into_owned();
    for secret in [
        USER,
        PASSWORD,
        UUID,
        NODE,
        BAD_LINK,
        "company-unreadable-secret",
        "company-path",
        "tamper-marker",
        SEAT,
    ] {
        assert!(!log.contains(secret), "the log shows {secret}");
    }
    let unread = log
        .lines()
        .filter(|line| line.contains("the company's proxy could not be read"))
        .collect::<Vec<_>>();
    assert_eq!(unread.len(), 1, "said once: {unread:?}");
    assert!(unread[0].contains("unsupported_scheme"), "{}", unread[0]);
    assert!(
        log.contains("applied the company's proxy"),
        "the log is captured"
    );
}
