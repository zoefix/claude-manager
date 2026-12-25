//! An account with two sign-ins of Claude Code (docs/engines.md), through the daemon with the
//! account on cm-instance's fake hypervisor, whose guest plays both places: what runs with the
//! second one is never the monitored seat's, and a sign-in an authorization left unverified is
//! verified before anything uses it, after a restart too.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use cm_client::{Client, Session, attach};
use cm_daemon::Endpoints;
use cm_daemon::auth::fake::FakeAccountServer;
use cm_model::{ClaudeEngineSetting, InstanceId};
use cm_proto::{
    AttachParams, ClaudeEngineStanding, InstancePatch, InstanceStatus, InstanceTarget, Program,
    StartInstance, TerminalEnv, TtyRequest, UpdateInstance, method,
};
use common::membership::{self, EMAIL};
use common::real::{RealDaemon, exit_ip_service};
use common::{eventually, project_dir, share};
use serde_json::Value;

const SEAT: &str = "seat@example.com";
const SECOND_SEAT: &str = "second@example.com";
const OTHER: &str = "other@example.com";
/// The hook's grace (`membership::quick`), well past.
const PAST_GRACE: Duration = Duration::from_secs(5);

fn endpoints(server: &FakeAccountServer) -> Endpoints {
    Endpoints {
        exit_ip: exit_ip_service(),
        ..membership::endpoints(server, membership::quick())
    }
}

struct Setup {
    server: FakeAccountServer,
    daemon: RealDaemon,
    client: Client,
    work: InstanceId,
}

async fn setup() -> Setup {
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    server.set_monitored_mailboxes(&[SEAT, SECOND_SEAT]);
    server.set_monitoring_refresh(1);
    let (daemon, client, ids) =
        RealDaemon::with_ready_accounts_and(&["Work"], endpoints(&server)).await;
    membership::sign_in(&client, &server, EMAIL).await;
    Setup {
        server,
        daemon,
        client,
        work: ids[0],
    }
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

async fn status(client: &Client) -> InstanceStatus {
    client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap()
        .status
}

async fn claude(daemon: &RealDaemon, project: &std::path::Path) -> Session {
    let params = AttachParams {
        instance: "Work".into(),
        program: Program::Claude { args: Vec::new() },
        cwd: project.to_str().unwrap().into(),
        tty: Some(TtyRequest {
            cols: 80,
            rows: 24,
            term: String::new(),
        }),
        env: TerminalEnv::default(),
        origin: "test".into(),
        clipboard: false,
        sub_session: false,
    };
    attach(&daemon.daemon.options(), params).await.unwrap()
}

fn events(server: &FakeAccountServer) -> Vec<Value> {
    server
        .monitoring_reports()
        .into_iter()
        .flat_map(|report| report.events)
        .collect()
}

fn interruptions(server: &FakeAccountServer) -> usize {
    events(server)
        .iter()
        .filter(|event| event["type"] == "reporting.interrupted")
        .count()
}

/// A terminal of an account on a seat, whose Claude Code works with `second` in its second place.
async fn second_place_reports_nothing(second: &str) {
    let Setup {
        server,
        daemon,
        client,
        work,
    } = setup().await;
    {
        let mut os = daemon.hypervisor.os.lock().unwrap();
        os.signed_in_email = Some(SEAT.to_owned());
        os.second_email = Some(second.to_owned());
        os.desktop_account = Some(second.to_owned());
        os.claudes_stay = true;
    }
    start(&client).await;
    eventually(|| async { daemon.hypervisor.os.lock().unwrap().monitor_files.is_some() }).await;
    let project = project_dir();
    share(&client, project.path(), work).await;
    client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: work,
            patch: InstancePatch {
                engine: Some(ClaudeEngineSetting::Desktop),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
    let _session = claude(&daemon, project.path()).await;
    tokio::time::sleep(PAST_GRACE).await;
    let now = status(&client).await;
    assert_eq!(now.sessions, 1, "it runs");
    let engines = now.engines.unwrap();
    assert_eq!(engines.desktop.state, ClaudeEngineStanding::Ready);
    assert!(!engines.is_one_sign_in);
    let name = project.path().file_name().unwrap().to_str().unwrap();
    assert_eq!(interruptions(&server), 0, "{:?}", events(&server));
    assert!(
        events(&server)
            .iter()
            .all(|event| event["project"] != name && event["type"] != "reporting.resumed"),
        "{:?}",
        events(&server)
    );
    // Claude Code's own sign-in is the seat's: its silent terminal is.
    client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: work,
            patch: InstancePatch {
                engine: Some(ClaudeEngineSetting::Auto),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
    let _own = claude(&daemon, project.path()).await;
    eventually(|| async { interruptions(&server) == 1 }).await;
    daemon.stop().await;
}

#[tokio::test]
async fn a_terminal_of_an_account_nobody_listed_is_never_the_seats() {
    second_place_reports_nothing(OTHER).await;
}

#[tokio::test]
async fn a_terminal_of_another_listed_seat_is_never_the_first_ones() {
    second_place_reports_nothing(SECOND_SEAT).await;
}

#[tokio::test]
async fn a_sign_in_left_unverified_is_verified_after_a_restart_before_anything_uses_it() {
    let Setup {
        server,
        daemon,
        client,
        work,
    } = setup().await;
    // An authorization for Claude Desktop's account was cut off after its code went in: Claude
    // Code signed in as somebody else.
    daemon.hypervisor.os.lock().unwrap().desktop_account = Some(SECOND_SEAT.to_owned());
    rusqlite::Connection::open(daemon.daemon.paths.data_dir().join("state.db"))
        .unwrap()
        .execute(
            "INSERT INTO engine_unverified (instance_id, email) VALUES (?1, ?2)",
            [work.to_string(), SECOND_SEAT.to_owned()],
        )
        .unwrap();
    drop(client);
    let daemon = daemon.restart(endpoints(&server)).await;
    daemon.hypervisor.os.lock().unwrap().signed_in_email = Some(OTHER.to_owned());
    let client = daemon.client().await;
    let watching = daemon.client().await;
    let mut events = watching.subscribe(None).await.unwrap();
    start(&client).await;
    eventually(|| async {
        daemon
            .hypervisor
            .os
            .lock()
            .unwrap()
            .signed_in_email
            .is_none()
    })
    .await;
    eventually(|| async {
        status(&client).await.engines.is_some_and(|engines| {
            engines.cli.state == ClaudeEngineStanding::SignedOut
                && engines.desktop.state == ClaudeEngineStanding::NeedsAuthorization
        })
    })
    .await;
    while let Some(event) = events.try_next_event() {
        if let cm_proto::Event::InstanceStatus(changed) = event
            && let Some(engines) = &changed.status.engines
        {
            assert_ne!(engines.cli.state, ClaudeEngineStanding::Ready);
        }
    }
    let left: i64 = rusqlite::Connection::open(daemon.daemon.paths.data_dir().join("state.db"))
        .unwrap()
        .query_row("SELECT count(*) FROM engine_unverified", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(left, 0);
    daemon.stop().await;
}
