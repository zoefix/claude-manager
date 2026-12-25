//! Reporting team-managed seats, through the daemon against the in-process account server,
//! with accounts on cm-instance's fake hypervisor (whose guest plays the hook's files and
//! event file): a listed seat's Linux and sessions are reported and heartbeats go out; an
//! address that isn't listed never leaves the computer and its Linux is left alone; taking a
//! seat off the list stops the reports and removes the hook; a hook removed inside Linux is
//! put back and the gap reported, while an earlier version's chat plugin beside a current
//! hook is brought up to date once and quietly; signing Linux in to another Claude account
//! ends it all, and to another listed seat hands the hook over cleanly; a refused report keeps
//! its events.
//! The hook's lines are preferred to the chat plugin `cm`'s about the same session, which
//! count only for sessions the hook says nothing about; `cm`'s usage lines go to the server
//! as readings: at most 200 a request, sent again under the same ids when an answer is lost,
//! and left out for a server from before them while the events keep flowing. What `cm` alone
//! sees of the API's safeguards is reported each time, beside the hook's lines, with only its
//! category.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use cm_client::Client;
use cm_daemon::Endpoints;
use cm_daemon::auth::fake::{FakeAccountServer, FakeMonitoringReport};
use cm_instance::{MonitorHooksStatus, MonitorHooksVersion};
use cm_model::{InstanceId, Provider};
use cm_proto::method;
use cm_proto::{AddProvider, InstanceState, InstanceTarget, RemoveProvider, StartInstance};
use common::codex::window;
use common::eventually;
use common::membership::{self, EMAIL};
use common::real::{RealDaemon, exit_ip_service};
use serde_json::Value;

const SEAT: &str = "seat@example.com";
const SECOND_SEAT: &str = "second@example.com";
const OTHER: &str = "other@example.com";
const EVENTS: &str = "/v1/monitoring/events";

struct Setup {
    server: FakeAccountServer,
    daemon: RealDaemon,
    client: Client,
    work: InstanceId,
}

/// A signed-in daemon with the account "Work", whose Linux is signed in to Claude as
/// `signed_in`; the server lists `SEAT` and asks for the list every second.
async fn setup(signed_in: &str) -> Setup {
    setup_listing(signed_in, &[SEAT]).await
}

async fn setup_listing(signed_in: &str, seats: &[&str]) -> Setup {
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    server.set_monitored_mailboxes(seats);
    server.set_monitoring_refresh(1);
    let endpoints = Endpoints {
        exit_ip: exit_ip_service(),
        ..membership::endpoints(&server, membership::quick())
    };
    let (daemon, client, ids) = RealDaemon::with_ready_accounts_and(&["Work"], endpoints).await;
    membership::sign_in(&client, &server, EMAIL).await;
    daemon.hypervisor.os.lock().unwrap().signed_in_email = Some(signed_in.to_owned());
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

async fn stop(client: &Client) {
    client
        .call::<method::InstanceStop>(cm_proto::StopInstance {
            instance: "Work".into(),
            force: false,
        })
        .await
        .unwrap();
}

async fn is_monitored(client: &Client) -> bool {
    client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap()
        .status
        .monitored
}

fn events(server: &FakeAccountServer) -> Vec<Value> {
    server
        .monitoring_reports()
        .into_iter()
        .flat_map(|report| report.events)
        .collect()
}

fn has_event(server: &FakeAccountServer, kind: &str, check: impl Fn(&Value) -> bool) -> bool {
    events(server)
        .iter()
        .any(|event| event["type"] == kind && check(event))
}

/// A line as the hook writes it, timed now.
fn hook_line(event: &str, kind: Option<&str>) -> String {
    session_line("0f6c2a8e-3b1d-4c47-9a63-1e5c0b7d2f90", event, kind)
}

fn session_line(session: &str, event: &str, kind: Option<&str>) -> String {
    serde_json::json!({
        "v": 1,
        "event": event,
        "session": session,
        "project": "my-app",
        "kind": kind,
        "at": jiff::Timestamp::now().as_millisecond(),
    })
    .to_string()
}

const SESSION: &str = "0f6c2a8e-3b1d-4c47-9a63-1e5c0b7d2f90";
/// A session only `cm` writes about, as when the organization's settings switch the hook off.
const CM_ONLY: &str = "5b2d7e1f-0c4a-4e8b-9d3f-6a1c2e4b8d07";

/// A line as the hook (`src: None`) or `cm` (`Some("cm")`) writes it, `offset` ms from `at`.
fn line_at(src: Option<&str>, event: &str, kind: Option<&str>, at: i64, offset: i64) -> String {
    session_line_at(SESSION, src, event, kind, at + offset)
}

fn session_line_at(
    session: &str,
    src: Option<&str>,
    event: &str,
    kind: Option<&str>,
    at: i64,
) -> String {
    let mut line = serde_json::json!({
        "v": 1,
        "event": event,
        "session": session,
        "project": "my-app",
        "kind": kind,
        "at": at,
    });
    if let Some(src) = src {
        line["src"] = src.into();
    }
    line.to_string()
}

/// A usage line as `cm` writes it at the end of a turn.
fn usage_line(requests: u32, cost: Option<f64>) -> String {
    serde_json::json!({
        "v": 1,
        "src": "cm",
        "event": "Usage",
        "session": SESSION,
        "at": jiff::Timestamp::now().as_millisecond(),
        "limits": [
            {"kind": "five_hour", "percentUsed": 42, "resetsAt": "2026-11-15T18:00:00+08:00"},
            {"kind": "seven_day", "percentUsed": 7.5, "resetsAt": null},
        ],
        "requests": requests,
        "costUsd": cost,
    })
    .to_string()
}

/// A line `cm` writes for a refusal (`Some` category, `null` or not) or an automatic switch of
/// the model (`None`).
fn refusal_line(session: &str, event: &str, category: Option<Option<&str>>, at: i64) -> String {
    let mut line = serde_json::json!({
        "v": 2,
        "src": "cm",
        "event": event,
        "session": session,
        "project": "my-app",
        "at": at,
        "desktop": null,
    });
    if let Some(category) = category {
        line["category"] = category.into();
    }
    line.to_string()
}

/// Every usage reading the server took, in the order taken (repeats included).
fn readings(server: &FakeAccountServer) -> Vec<Value> {
    server
        .monitoring_reports()
        .into_iter()
        .flat_map(|report| report.usage)
        .collect()
}

fn ids(values: &[Value]) -> Vec<String> {
    values
        .iter()
        .map(|value| value["id"].as_str().unwrap().to_owned())
        .collect()
}

/// `POST /v1/monitoring/events` requests the server did not take.
fn refused_reports(server: &FakeAccountServer) -> usize {
    let tries = server
        .requests()
        .iter()
        .filter(|request| request.path == EVENTS)
        .count();
    tries - server.monitoring_reports().len()
}

/// The monitoring helper's operations Linux ran from the `from`th script on, in order.
fn monitor_operations(daemon: &RealDaemon, from: usize) -> Vec<String> {
    const MARKER: &str = "# cm-monitor: ";
    daemon.hypervisor.os.lock().unwrap().scripts[from..]
        .iter()
        .filter_map(|script| {
            let start = script.find(MARKER)? + MARKER.len();
            let operation = script[start..].split('\n').next()?;
            Some(operation.to_owned())
        })
        .collect()
}

fn write_hook_lines(daemon: &RealDaemon, lines: &[String]) {
    daemon
        .hypervisor
        .os
        .lock()
        .unwrap()
        .monitor_events
        .extend(lines.iter().cloned());
}

#[tokio::test]
async fn a_listed_seat_reports_its_linux_and_sessions_and_heartbeats() {
    let Setup {
        server,
        daemon,
        client,
        work,
    } = setup(" Seat@Example.com").await;
    start(&client).await;
    let account = work.to_string();
    eventually(|| async {
        has_event(&server, "vm.started", |event| {
            event["email"] == SEAT && event["account"] == account.as_str()
        })
    })
    .await;
    eventually(|| async { is_monitored(&client).await }).await;
    eventually(|| async { daemon.hypervisor.os.lock().unwrap().monitor_files.is_some() }).await;

    write_hook_lines(
        &daemon,
        &[
            hook_line("SessionStart", None),
            hook_line("UserPromptSubmit", None),
            hook_line("PreToolUse", Some("editing")),
            hook_line("PostToolUse", Some("editing")),
            hook_line("PreToolUse", Some("editing")),
        ],
    );
    eventually(|| async {
        has_event(&server, "session.working", |event| {
            event["activity"] == "editing" && event["project"] == "my-app"
        })
    })
    .await;
    let session = events(&server)
        .into_iter()
        .filter(|event| event["session"].is_string())
        .map(|event| {
            (
                event["type"].as_str().unwrap().to_owned(),
                event["activity"].as_str().map(str::to_owned),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        session,
        [
            ("session.started".to_owned(), None),
            ("session.working".to_owned(), Some("thinking".to_owned())),
            ("session.working".to_owned(), Some("editing".to_owned())),
        ],
        "only changes are reported"
    );
    eventually(|| async {
        server
            .monitoring_reports()
            .iter()
            .any(|report| report.events.is_empty() && report.present == [SEAT.to_owned()])
    })
    .await;

    stop(&client).await;
    eventually(|| async { has_event(&server, "vm.stopped", |event| event["email"] == SEAT) }).await;
    assert!(has_event(
        &server,
        "session.ended",
        |event| event["project"] == "my-app"
    ));
    let timeline: Vec<(String, jiff::Timestamp)> = events(&server)
        .iter()
        .filter(|event| event["account"] == account.as_str())
        .map(|event| {
            let at = event["occurredAt"].as_str().unwrap().parse().unwrap();
            (event["type"].as_str().unwrap().to_owned(), at)
        })
        .collect();
    let kinds: Vec<&str> = timeline.iter().map(|(kind, _)| kind.as_str()).collect();
    assert_eq!(kinds.first(), Some(&"vm.started"), "{kinds:?}");
    assert!(
        kinds.ends_with(&["session.ended", "vm.stopped"]),
        "{kinds:?}"
    );
    assert!(
        timeline.windows(2).all(|pair| pair[0].1 < pair[1].1),
        "receivers sorting by time see the same order: {timeline:?}"
    );
    let ids: Vec<Value> = events(&server)
        .iter()
        .map(|event| event["id"].clone())
        .collect();
    let unique: std::collections::HashSet<String> = ids
        .iter()
        .map(|id| id.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(unique.len(), ids.len(), "every event is sent once");
    assert!(
        server
            .monitoring_reports()
            .iter()
            .all(|report| report.dropped == 0),
        "the server took everything"
    );
    daemon.stop().await;
}

#[tokio::test]
async fn an_address_that_is_not_listed_never_leaves_the_computer() {
    let Setup {
        server,
        daemon,
        client,
        ..
    } = setup(OTHER).await;
    start(&client).await;
    eventually(|| async {
        server
            .requests()
            .iter()
            .any(|request| request.path == "/v1/monitoring")
    })
    .await;
    // Long enough for several sends, heartbeats and list refreshes.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(server.monitoring_reports().is_empty(), "nothing to report");
    assert!(!is_monitored(&client).await);
    {
        let os = daemon.hypervisor.os.lock().unwrap();
        for operation in ["status", "install", "remove", "clear", "follow", "renewal"] {
            assert_eq!(os.monitor_runs(operation), 0, "{operation}");
        }
        assert!(os.monitor_files.is_none());
    }

    // The same Linux signed in to the seat afterwards is reported, and still nothing names
    // the other address.
    stop(&client).await;
    daemon.hypervisor.os.lock().unwrap().signed_in_email = Some(SEAT.into());
    start(&client).await;
    eventually(|| async { has_event(&server, "vm.started", |event| event["email"] == SEAT) }).await;
    let other_hash = server.monitoring_hash(OTHER);
    for FakeMonitoringReport { body, .. } in server.monitoring_reports() {
        assert!(!body.contains(OTHER), "{body}");
        assert!(!body.contains(&other_hash), "{body}");
    }
    daemon.stop().await;
}

#[tokio::test]
async fn taking_a_seat_off_the_list_stops_its_reports_and_removes_the_hook() {
    let Setup {
        server,
        daemon,
        client,
        ..
    } = setup(SEAT).await;
    start(&client).await;
    eventually(|| async { has_event(&server, "vm.started", |event| event["email"] == SEAT) }).await;
    eventually(|| async { daemon.hypervisor.os.lock().unwrap().monitor_files.is_some() }).await;
    write_hook_lines(&daemon, &[hook_line("SessionStart", None)]);
    eventually(|| async { has_event(&server, "session.started", |_| true) }).await;

    server.set_monitored_mailboxes(&[]);
    eventually(|| async { !is_monitored(&client).await }).await;
    eventually(|| async {
        let os = daemon.hypervisor.os.lock().unwrap();
        os.monitor_files.is_none() && os.monitor_events.is_empty() && os.monitor_runs("clear") > 0
    })
    .await;
    let reports = server.monitoring_reports().len();
    write_hook_lines(&daemon, &[hook_line("UserPromptSubmit", None)]);
    stop(&client).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let later = &server.monitoring_reports()[reports..];
    assert!(
        later.is_empty(),
        "nothing more is sent about the seat: {later:?}"
    );
    let state = client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap()
        .status
        .state;
    assert_eq!(state, InstanceState::Stopped);
    daemon.stop().await;
}

#[tokio::test]
async fn a_hook_removed_inside_linux_is_put_back_and_the_gap_reported() {
    let Setup {
        server,
        daemon,
        client,
        ..
    } = setup(SEAT).await;
    start(&client).await;
    eventually(|| async { daemon.hypervisor.os.lock().unwrap().monitor_files.is_some() }).await;
    daemon.hypervisor.os.lock().unwrap().monitor_files = None;
    eventually(|| async {
        has_event(&server, "reporting.interrupted", |event| {
            event["email"] == SEAT
        }) && has_event(&server, "reporting.resumed", |event| event["email"] == SEAT)
    })
    .await;
    assert!(daemon.hypervisor.os.lock().unwrap().monitor_files.is_some());
    assert!(is_monitored(&client).await);
    daemon.stop().await;
}

#[tokio::test]
async fn an_earlier_versions_chat_plugin_is_updated_once_without_a_gap() {
    let Setup {
        server,
        daemon,
        client,
        ..
    } = setup(SEAT).await;
    // Set up by an earlier version whose hook and settings were this one's, but not its `cm`.
    {
        let mut os = daemon.hypervisor.os.lock().unwrap();
        let current = MonitorHooksVersion::current();
        os.monitor_files = Some((current.hook, current.settings));
        os.monitor_plugin = Some("0".repeat(64));
    }
    start(&client).await;
    let current = Some(MonitorHooksStatus::current_plugin());
    eventually(|| async { daemon.hypervisor.os.lock().unwrap().monitor_plugin == current }).await;
    let checks = daemon.hypervisor.os.lock().unwrap().monitor_runs("status");
    eventually(|| async {
        daemon.hypervisor.os.lock().unwrap().monitor_runs("status") >= checks + 3
    })
    .await;
    assert_eq!(
        daemon.hypervisor.os.lock().unwrap().monitor_runs("install"),
        1
    );
    assert!(!has_event(&server, "reporting.interrupted", |_| true));
    assert!(is_monitored(&client).await);
    daemon.stop().await;
}

#[tokio::test]
async fn signing_linux_in_to_another_claude_account_ends_the_reports() {
    reports_end_when_linux_signs_in_as(Some(OTHER)).await;
}

#[tokio::test]
async fn signing_linux_out_of_claude_ends_the_reports() {
    reports_end_when_linux_signs_in_as(None).await;
}

/// Nobody works with the seat there any more. An account of a person's own may go on with Codex
/// alone, which no company hears of.
#[tokio::test]
async fn taking_claude_out_of_the_account_ends_the_reports() {
    let Setup {
        server,
        daemon,
        client,
        work,
    } = setup(SEAT).await;
    start(&client).await;
    eventually(|| async { daemon.hypervisor.os.lock().unwrap().monitor_files.is_some() }).await;
    write_hook_lines(&daemon, &[hook_line("SessionStart", None)]);
    eventually(|| async { has_event(&server, "session.started", |_| true) }).await;

    let window = window(&daemon.daemon).await;
    let add = AddProvider {
        instance: work.to_string(),
        provider: Provider::Codex,
    };
    let added = window.call::<method::InstanceAddProvider>(add).await;
    added.unwrap();
    let remove = RemoveProvider {
        instance: work.to_string(),
        provider: Provider::Claude,
        deletes_records: false,
    };
    let removed = window.call::<method::InstanceRemoveProvider>(remove).await;
    removed.unwrap();
    eventually(|| async {
        has_event(&server, "claude.signed_out", |event| event["email"] == SEAT)
    })
    .await;
    assert!(has_event(&server, "session.ended", |event| event["email"] == SEAT));
    eventually(|| async { !is_monitored(&client).await }).await;
    eventually(|| async { daemon.hypervisor.os.lock().unwrap().monitor_files.is_none() }).await;

    // Nor are its next starts reported, with the sign-in still in its records.
    let reports = events(&server).len();
    stop(&client).await;
    start(&client).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(events(&server).len(), reports);
    assert!(daemon.hypervisor.os.lock().unwrap().monitor_files.is_none());
    daemon.stop().await;
}

async fn reports_end_when_linux_signs_in_as(next: Option<&str>) {
    let Setup {
        server,
        daemon,
        client,
        ..
    } = setup(SEAT).await;
    start(&client).await;
    eventually(|| async { daemon.hypervisor.os.lock().unwrap().monitor_files.is_some() }).await;
    write_hook_lines(&daemon, &[hook_line("SessionStart", None)]);
    eventually(|| async { has_event(&server, "session.started", |_| true) }).await;

    daemon.hypervisor.os.lock().unwrap().signed_in_email = next.map(str::to_owned);
    eventually(|| async {
        has_event(&server, "claude.signed_out", |event| event["email"] == SEAT)
    })
    .await;
    assert!(has_event(&server, "session.ended", |event| event["email"] == SEAT));
    eventually(|| async { !is_monitored(&client).await }).await;
    eventually(|| async { daemon.hypervisor.os.lock().unwrap().monitor_files.is_none() }).await;
    let other_hash = server.monitoring_hash(OTHER);
    for FakeMonitoringReport { body, .. } in server.monitoring_reports() {
        assert!(!body.contains(OTHER), "{body}");
        assert!(!body.contains(&other_hash), "{body}");
    }
    daemon.stop().await;
}

// Several threads, as the daemon runs: the new seat's task may run before the removal's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn signing_linux_in_to_another_listed_seat_hands_the_hook_over_cleanly() {
    let Setup {
        server,
        daemon,
        client,
        ..
    } = setup_listing(SEAT, &[SEAT, SECOND_SEAT]).await;
    start(&client).await;
    eventually(|| async { daemon.hypervisor.os.lock().unwrap().monitor_files.is_some() }).await;
    write_hook_lines(&daemon, &[hook_line("SessionStart", None)]);
    eventually(|| async { has_event(&server, "session.started", |_| true) }).await;

    let from = daemon.hypervisor.os.lock().unwrap().scripts.len();
    daemon.hypervisor.os.lock().unwrap().signed_in_email = Some(SECOND_SEAT.into());
    eventually(|| async {
        has_event(&server, "claude.signed_out", |event| event["email"] == SEAT)
            && has_event(&server, "vm.started", |event| event["email"] == SECOND_SEAT)
    })
    .await;
    eventually(|| async {
        let operations = monitor_operations(&daemon, from);
        daemon.hypervisor.os.lock().unwrap().monitor_files.is_some()
            && operations
                .iter()
                .skip_while(|operation| *operation != "remove")
                .any(|operation| operation == "install")
    })
    .await;
    // The new seat's hook is checked and installed only once the old one is gone, so it
    // can't be removed under it.
    let operations: Vec<String> = monitor_operations(&daemon, from)
        .into_iter()
        .filter(|operation| operation != "follow" && operation != "renewal")
        .collect();
    let removed = operations
        .iter()
        .position(|operation| operation == "remove");
    let removed = removed.unwrap_or_else(|| panic!("{operations:?}"));
    assert!(removed <= 1, "at most the check under way: {operations:?}");
    assert_eq!(
        operations[removed..removed + 4],
        ["remove", "clear", "status", "install"],
        "{operations:?}"
    );

    write_hook_lines(
        &daemon,
        &[session_line(
            "7d1e2c3b-4a5f-4e6d-8c7b-9a0b1c2d3e4f",
            "SessionStart",
            None,
        )],
    );
    eventually(|| async {
        has_event(&server, "session.started", |event| {
            event["email"] == SECOND_SEAT
                && event["session"] == "7d1e2c3b-4a5f-4e6d-8c7b-9a0b1c2d3e4f"
        })
    })
    .await;
    assert!(!has_event(&server, "reporting.interrupted", |_| true));
    assert!(is_monitored(&client).await);
    daemon.stop().await;
}

#[tokio::test]
async fn a_refused_report_keeps_its_events_until_the_server_takes_them() {
    let Setup {
        server,
        daemon,
        client,
        ..
    } = setup(SEAT).await;
    server.fail_next(EVENTS, "invalid_request");
    server.fail_next(EVENTS, "invalid_request");
    start(&client).await;
    eventually(|| async { has_event(&server, "vm.started", |event| event["email"] == SEAT) }).await;
    let tries = server
        .requests()
        .iter()
        .filter(|request| request.path == EVENTS)
        .count();
    assert!(tries >= 3, "refused twice, then taken: {tries}");
    let started = events(&server)
        .iter()
        .filter(|event| event["type"] == "vm.started")
        .count();
    assert_eq!(started, 1);
    daemon.stop().await;
}

#[tokio::test]
async fn the_hooks_lines_are_preferred_to_cms_and_usage_lines_become_readings() {
    let Setup {
        server,
        daemon,
        client,
        work,
    } = setup(SEAT).await;
    start(&client).await;
    eventually(|| async { daemon.hypervisor.os.lock().unwrap().monitor_files.is_some() }).await;

    let at = jiff::Timestamp::now().as_millisecond();
    let cm = Some("cm");
    write_hook_lines(
        &daemon,
        &[
            // `cm` first; the hook's copy runs in a process of its own and comes later.
            line_at(cm, "SessionStart", None, at, 0),
            line_at(None, "SessionStart", None, at, 80),
            line_at(cm, "UserPromptSubmit", None, at, 100),
            line_at(None, "UserPromptSubmit", None, at, 180),
            // A tool `cm` didn't hear of; then a line of `cm`'s alone.
            line_at(None, "PreToolUse", Some("editing"), at, 200),
            line_at(cm, "Stop", None, at, 250),
            line_at(cm, "PreToolUse", Some("running"), at, 300),
            line_at(None, "PreToolUse", Some("running"), at, 380),
            usage_line(1, Some(0.37)),
            line_at(None, "Stop", None, at, 400),
            session_line_at(CM_ONLY, cm, "SessionStart", None, at + 500),
            session_line_at(CM_ONLY, cm, "UserPromptSubmit", None, at + 510),
        ],
    );
    eventually(|| async {
        has_event(&server, "session.idle", |_| true)
            && has_event(&server, "session.working", |event| {
                event["session"] == CM_ONLY
            })
            && !readings(&server).is_empty()
    })
    .await;
    let session = |id: &str| -> Vec<(String, Option<String>)> {
        events(&server)
            .into_iter()
            .filter(|event| event["session"] == id)
            .map(|event| {
                (
                    event["type"].as_str().unwrap().to_owned(),
                    event["activity"].as_str().map(str::to_owned),
                )
            })
            .collect()
    };
    let expected = |changes: &[(&str, Option<&str>)]| -> Vec<(String, Option<String>)> {
        changes
            .iter()
            .map(|(kind, activity)| ((*kind).to_owned(), activity.map(str::to_owned)))
            .collect()
    };
    assert_eq!(
        session(SESSION),
        expected(&[
            ("session.started", None),
            ("session.working", Some("thinking")),
            ("session.working", Some("editing")),
            ("session.working", Some("running")),
            ("session.idle", None),
        ]),
        "each change once, as the hook wrote it"
    );
    assert_eq!(
        session(CM_ONLY),
        expected(&[
            ("session.started", None),
            ("session.working", Some("thinking")),
        ]),
        "`cm` speaks for a session the hook says nothing about"
    );

    let readings = readings(&server);
    assert_eq!(readings.len(), 1, "{readings:?}");
    let reading = &readings[0];
    let device = server
        .requests()
        .iter()
        .rev()
        .find(|request| request.path == EVENTS)
        .and_then(|request| request.device.clone())
        .unwrap();
    assert!(uuid::Uuid::parse_str(reading["id"].as_str().unwrap()).is_ok());
    let sent_at: jiff::Timestamp = reading["at"].as_str().unwrap().parse().unwrap();
    assert!((jiff::Timestamp::now() - sent_at).get_seconds() < 60);
    assert_eq!(
        *reading,
        serde_json::json!({
            "id": reading["id"],
            "email": SEAT,
            "account": work.to_string(),
            "device": device,
            "session": SESSION,
            "at": reading["at"],
            "limits": [
                {"kind": "five_hour", "percentUsed": 42, "resetsAt": "2026-11-15T10:00:00Z"},
                {"kind": "seven_day", "percentUsed": 7.5, "resetsAt": null},
            ],
            "requests": 1,
            "costUsd": 0.37,
        })
    );
    assert!(
        server
            .monitoring_reports()
            .iter()
            .all(|report| report.dropped == 0 && report.usage_dropped == 0),
        "the server took everything"
    );
    daemon.stop().await;
}

#[tokio::test]
async fn readings_go_200_a_request_and_a_lost_answer_sends_the_same_ids_again() {
    const READINGS: usize = 450;
    let Setup {
        server,
        daemon,
        client,
        ..
    } = setup(SEAT).await;
    start(&client).await;
    eventually(|| async { daemon.hypervisor.os.lock().unwrap().monitor_files.is_some() }).await;
    server.lose_monitoring_answers(1);
    let lines: Vec<String> = (0..READINGS).map(|_| usage_line(1, Some(0.01))).collect();
    write_hook_lines(&daemon, &lines);
    eventually(|| async {
        let stored: usize = server
            .monitoring_reports()
            .iter()
            .map(|report| report.usage_stored)
            .sum();
        stored == READINGS
    })
    .await;
    let reports: Vec<FakeMonitoringReport> = server
        .monitoring_reports()
        .into_iter()
        .filter(|report| !report.usage.is_empty())
        .collect();
    assert!(
        reports.iter().all(|report| report.usage.len() <= 200),
        "{:?}",
        reports
            .iter()
            .map(|report| report.usage.len())
            .collect::<Vec<_>>()
    );
    // The lines may still have been arriving: the next request has the same readings
    // first, and maybe some that came since.
    let (lost, again) = (ids(&reports[0].usage), ids(&reports[1].usage));
    assert!(
        again.starts_with(&lost),
        "sent again under the same ids after the answer was lost: {lost:?} {again:?}"
    );
    assert_eq!(
        reports[1].usage_stored,
        again.len() - lost.len(),
        "and counted once"
    );
    let unique: std::collections::HashSet<String> = ids(&readings(&server)).into_iter().collect();
    assert_eq!(unique.len(), READINGS);
    assert_eq!(refused_reports(&server), 0);
    daemon.stop().await;
}

#[tokio::test]
async fn a_server_from_before_readings_still_gets_the_events() {
    let Setup {
        server,
        daemon,
        client,
        ..
    } = setup(SEAT).await;
    server.set_monitoring_takes_usage(false);
    start(&client).await;
    eventually(|| async { has_event(&server, "vm.started", |event| event["email"] == SEAT) }).await;
    eventually(|| async { daemon.hypervisor.os.lock().unwrap().monitor_files.is_some() }).await;
    let at = jiff::Timestamp::now().as_millisecond();
    write_hook_lines(
        &daemon,
        &[
            line_at(Some("cm"), "SessionStart", None, at, 0),
            usage_line(0, None),
        ],
    );
    eventually(|| async {
        has_event(&server, "session.started", |_| true) && refused_reports(&server) == 1
    })
    .await;

    // Later readings aren't tried again: the events go on alone.
    write_hook_lines(
        &daemon,
        &[
            usage_line(1, Some(0.2)),
            line_at(Some("cm"), "UserPromptSubmit", None, at, 1),
        ],
    );
    eventually(|| async { has_event(&server, "session.working", |_| true) }).await;
    let reports = server.monitoring_reports().len();
    eventually(|| async { server.monitoring_reports().len() >= reports + 3 }).await;
    assert_eq!(
        refused_reports(&server),
        1,
        "{:?}",
        server.monitoring_reports()
    );
    assert!(readings(&server).is_empty());
    daemon.stop().await;
}

#[tokio::test]
async fn every_refusal_cm_saw_is_reported_beside_the_hooks_lines_with_only_its_category() {
    let Setup {
        server,
        daemon,
        client,
        ..
    } = setup(SEAT).await;
    start(&client).await;
    eventually(|| async { daemon.hypervisor.os.lock().unwrap().monitor_files.is_some() }).await;

    let at = jiff::Timestamp::now().as_millisecond();
    let cm = Some("cm");
    write_hook_lines(
        &daemon,
        &[
            line_at(None, "SessionStart", None, at, 0),
            line_at(cm, "SessionStart", None, at, 0),
            line_at(None, "UserPromptSubmit", None, at, 10),
            refusal_line(SESSION, "AutoModelSwitch", None, at + 20),
            refusal_line(SESSION, "Refusal", Some(Some("cyber")), at + 30),
            refusal_line(SESSION, "Refusal", Some(Some("cyber")), at + 30),
            refusal_line(SESSION, "Refusal", Some(None), at + 31),
            // Not the server's shape: the category goes, the refusal stays.
            refusal_line(SESSION, "Refusal", Some(Some("Cyber")), at + 32),
            // Malformed: the whole line goes.
            refusal_line(SESSION, "AutoModelSwitch", Some(Some("cyber")), at + 33),
            line_at(cm, "Stop", None, at, 40),
            line_at(None, "Stop", None, at, 45),
            // A session nothing was heard of starts with it.
            refusal_line(CM_ONLY, "Refusal", Some(Some("bio")), at + 50),
        ],
    );
    eventually(|| async {
        has_event(&server, "session.idle", |_| true)
            && has_event(&server, "session.refused", |event| {
                event["session"] == CM_ONLY
            })
    })
    .await;
    let all = events(&server);
    let of = |id: &str| -> Vec<(String, Option<Value>)> {
        all.iter()
            .filter(|event| event["session"] == id)
            .map(|event| {
                (
                    event["type"].as_str().unwrap().to_owned(),
                    event.get("category").cloned(),
                )
            })
            .collect()
    };
    let expected = |changes: &[(&str, Option<Value>)]| -> Vec<(String, Option<Value>)> {
        changes
            .iter()
            .map(|(kind, category)| ((*kind).to_owned(), category.clone()))
            .collect()
    };
    assert_eq!(
        of(SESSION),
        expected(&[
            ("session.started", None),
            ("session.working", None),
            ("session.refusal_suspected", None),
            ("session.refused", Some("cyber".into())),
            ("session.refused", Some("cyber".into())),
            ("session.refused", Some(Value::Null)),
            ("session.refused", Some(Value::Null)),
            ("session.idle", None),
        ]),
        "each refusal, the category on session.refused alone"
    );
    assert_eq!(
        of(CM_ONLY),
        expected(&[
            ("session.started", None),
            ("session.refused", Some("bio".into())),
        ])
    );
    for event in all
        .iter()
        .filter(|event| event["type"] == "session.refused")
    {
        assert_eq!(event["project"], "my-app");
        assert_eq!(event["activity"], Value::Null);
        assert_eq!(event["reason"], Value::Null);
    }
    let times: Vec<jiff::Timestamp> = all
        .iter()
        .map(|event| event["occurredAt"].as_str().unwrap().parse().unwrap())
        .collect();
    assert!(
        times.windows(2).all(|pair| pair[0] < pair[1]),
        "strictly later each time: {times:?}"
    );
    assert!(
        server
            .monitoring_reports()
            .iter()
            .all(|report| report.dropped == 0),
        "the server took everything"
    );
    daemon.stop().await;
}

#[tokio::test]
async fn a_server_from_before_refusals_gets_everything_else_and_nothing_waits_behind_them() {
    let Setup {
        server,
        daemon,
        client,
        ..
    } = setup(SEAT).await;
    server.set_monitoring_takes_refusals(false);
    start(&client).await;
    eventually(|| async { daemon.hypervisor.os.lock().unwrap().monitor_files.is_some() }).await;

    let at = jiff::Timestamp::now().as_millisecond();
    write_hook_lines(
        &daemon,
        &[
            line_at(None, "SessionStart", None, at, 0),
            refusal_line(SESSION, "AutoModelSwitch", None, at + 10),
            refusal_line(SESSION, "Refusal", Some(Some("cyber")), at + 20),
            line_at(None, "Stop", None, at, 30),
        ],
    );
    eventually(|| async { has_event(&server, "session.idle", |_| true) }).await;
    assert_eq!(refused_reports(&server), 1, "found out once");
    let dropped = |server: &FakeAccountServer| -> usize {
        server
            .monitoring_reports()
            .iter()
            .map(|report| report.dropped)
            .sum()
    };
    assert_eq!(dropped(&server), 2, "the two it doesn't know, alone");

    // The next one goes without its category at once.
    write_hook_lines(
        &daemon,
        &[refusal_line(SESSION, "Refusal", Some(Some("bio")), at + 40)],
    );
    eventually(|| async { dropped(&server) == 3 }).await;
    assert_eq!(refused_reports(&server), 1);
    assert!(
        server
            .monitoring_reports()
            .iter()
            .all(|report| !report.body.contains("\"category\"")),
        "{:?}",
        server.monitoring_reports()
    );
    daemon.stop().await;
}
