//! Account lifecycle against an in-process daemon with the simulated runtime.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use cm_daemon::{Timing, acquire_lock};
use cm_model::{Preferences, Profile, Slot};
use cm_proto::method;
use cm_proto::{
    BootPhase, DeleteInstance, ErrorCode, Event, InstancePatch, InstanceState, InstanceTarget,
    NoticeCode, PROTOCOL_VERSION, PreferencesPatch, ProxyTarget, ResourcesPatch, StartInstance,
    StopAll, StopInstance, UpdateInstance,
};
use common::{
    TestDaemon, create_instance, create_proxy, eventually, fast_timing, is_state, next_event,
    ready_instance,
};

fn start(instance: &str, wait: bool) -> StartInstance {
    StartInstance {
        instance: instance.into(),
        wait,
    }
}

fn stop(instance: &str) -> StopInstance {
    StopInstance {
        instance: instance.into(),
        force: false,
    }
}

#[tokio::test]
async fn welcomes_clients_with_version_profile_and_language() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let welcome = client.welcome();
    assert_eq!(welcome.protocol, PROTOCOL_VERSION);
    assert_eq!(welcome.profile, Profile::Dev);
    assert_eq!(welcome.pid, std::process::id());
    let status = client.call::<method::SystemStatus>(()).await.unwrap();
    assert_eq!(status.runtime, cm_proto::RuntimeKind::Fake);
    assert!(!status.recovered_from_crash);
    daemon.stop().await;
}

#[tokio::test]
async fn only_one_daemon_runs_per_data_folder() {
    let daemon = TestDaemon::start().await;
    assert!(acquire_lock(&daemon.paths).unwrap().is_none());
    let dir = daemon.stop().await;
    let paths = cm_platform::Paths::with_root(cm_model::Profile::Dev, dir.path().join("data"));
    // Released once the daemon is gone (a child another test is forking may hold a copy of
    // the lock's descriptor for a moment; see `take_lock`).
    common::take_lock(&paths).await;
}

#[tokio::test]
async fn lifecycle_events_arrive_in_order() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let mut events = client.subscribe(None).await.unwrap();
    let first = events.next_event().await.unwrap();
    assert!(
        matches!(first, Event::Snapshot(_)),
        "a snapshot comes first"
    );

    let view = ready_instance(&client, "Work").await;
    let id = view.instance.id;
    assert_eq!(view.instance.slot, Slot::FIRST);
    next_event(
        &mut events,
        |event| matches!(event, Event::InstanceChanged(changed) if changed.instance.id == id),
    )
    .await;

    let status = client
        .call::<method::InstanceStart>(start("claude1", true))
        .await
        .unwrap();
    assert_eq!(status.state, InstanceState::Running);

    let mut phases = Vec::new();
    loop {
        match next_event(&mut events, |event| event.instance() == Some(id)).await {
            Event::InstanceStatus(change) => match change.status.state {
                InstanceState::Starting { phase } => {
                    if phases.last() != Some(&phase) {
                        phases.push(phase);
                    }
                }
                InstanceState::Running => break,
                other => panic!("unexpected state {other:?}"),
            },
            Event::InstanceProgress(_) => {}
            other => panic!("unexpected event {other:?}"),
        }
    }
    assert_eq!(
        phases,
        [
            BootPhase::CheckingProxy,
            BootPhase::PreparingDisk,
            BootPhase::StartingLinux,
            BootPhase::WaitingForLinux,
            BootPhase::FirstTimeSetup,
            BootPhase::ConnectingFolders,
            BootPhase::Ready,
        ]
    );

    let stopped = client
        .call::<method::InstanceStop>(stop("Work"))
        .await
        .unwrap();
    assert_eq!(stopped.state, InstanceState::Stopped);
    next_event(&mut events, |event| {
        is_state(event, id, |state| *state == InstanceState::Stopping)
    })
    .await;
    next_event(&mut events, |event| {
        is_state(event, id, |state| *state == InstanceState::Stopped)
    })
    .await;
    daemon.stop().await;
}

#[tokio::test]
async fn starting_without_a_proxy_fails_with_a_clear_error() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    create_instance(&client, "Bare", None).await;
    let error = client
        .call::<method::InstanceStart>(start("Bare", true))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::ProxyNotSet);
    assert_eq!(error.param("account"), Some("claude1"));
    let view = client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: "1".into(),
        })
        .await
        .unwrap();
    assert!(matches!(view.status.state, InstanceState::Failed { .. }));
    assert_eq!(view.status.last_error.unwrap().code, ErrorCode::ProxyNotSet);
    daemon.stop().await;
}

#[tokio::test]
async fn a_second_start_joins_the_one_in_progress() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = ready_instance(&client, "Work").await.instance.id;
    let mut events = client.subscribe(None).await.unwrap();

    let (first, second) = tokio::join!(
        client.call::<method::InstanceStart>(start("Work", true)),
        client.call::<method::InstanceStart>(start("claude1", true)),
    );
    assert_eq!(first.unwrap().state, InstanceState::Running);
    assert_eq!(second.unwrap().state, InstanceState::Running);

    let mut boots = 0;
    loop {
        let event = next_event(&mut events, |event| event.instance() == Some(id)).await;
        if is_state(&event, id, |state| {
            *state
                == InstanceState::Starting {
                    phase: BootPhase::CheckingProxy,
                }
        }) {
            boots += 1;
        }
        if is_state(&event, id, |state| *state == InstanceState::Running) {
            break;
        }
    }
    assert_eq!(boots, 1, "both starts share one boot");
    daemon.stop().await;
}

#[tokio::test]
async fn stopping_during_a_start_cancels_it() {
    let daemon = TestDaemon::start_with_timing(Timing {
        fake_step: Duration::from_millis(200),
        ..fast_timing()
    })
    .await;
    let client = daemon.client().await;
    ready_instance(&client, "Work").await;

    let (started, stopped) = tokio::join!(
        client.call::<method::InstanceStart>(start("Work", true)),
        async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            client.call::<method::InstanceStop>(stop("Work")).await
        }
    );
    assert_eq!(started.unwrap_err().code, ErrorCode::Cancelled);
    assert_eq!(stopped.unwrap().state, InstanceState::Stopped);
    daemon.stop().await;
}

#[tokio::test]
async fn a_change_that_waits_for_a_restart_says_so_even_when_the_account_is_slow() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = ready_instance(&client, "Work").await.instance.id;
    client
        .call::<method::InstanceStart>(start("Work", true))
        .await
        .unwrap();
    let slow = Duration::from_millis(300);
    cm_daemon::testing::slow_changes(daemon.paths.data_dir(), id, slow).unwrap();
    let mut events = client.subscribe(None).await.unwrap();

    let view = client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id,
            patch: InstancePatch {
                resources: ResourcesPatch {
                    memory_mib: Some(2048),
                    ..ResourcesPatch::default()
                },
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
    assert!(view.status.pending_restart);
    let told = next_event(&mut events, |event| {
        matches!(event, Event::InstanceChanged(_))
    })
    .await;
    assert_eq!(told, Event::InstanceChanged(Box::new(view)));
}

#[tokio::test]
async fn two_changes_at_once_are_both_right_in_the_end_however_slow_the_account() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = ready_instance(&client, "Work").await.instance.id;
    client
        .call::<method::InstanceStart>(start("Work", true))
        .await
        .unwrap();
    // Longer than an answer waits for the account.
    let slow = Duration::from_millis(1200);
    cm_daemon::testing::slow_changes(daemon.paths.data_dir(), id, slow).unwrap();
    let mut events = client.subscribe(None).await.unwrap();

    let change = |resources| {
        let patch = InstancePatch {
            resources,
            ..InstancePatch::default()
        };
        client.call::<method::InstanceUpdate>(UpdateInstance { id, patch })
    };
    let (memory, cpus) = tokio::join!(
        change(ResourcesPatch {
            memory_mib: Some(2048),
            ..ResourcesPatch::default()
        }),
        change(ResourcesPatch {
            cpus: Some(2),
            ..ResourcesPatch::default()
        }),
    );
    memory.unwrap();
    cpus.unwrap();

    let account = async || {
        let instance = "Work".into();
        let answer = client.call::<method::InstanceGet>(InstanceTarget { instance });
        answer.await.unwrap()
    };
    eventually(|| async { account().await.status.pending_restart }).await;
    let now = account().await;
    let resources = now.instance.resources;
    assert_eq!((resources.memory_mib, resources.cpus), (2048, 2));
    // The app goes by the events, one after the other.
    let mut shown = None;
    let follow = async {
        while shown.as_ref() != Some(&now) {
            match next_event(&mut events, |event| event.instance() == Some(id)).await {
                Event::InstanceChanged(view) => shown = Some(*view),
                Event::InstanceStatus(changed) => {
                    if let Some(view) = &mut shown {
                        view.status = changed.status;
                    }
                }
                _ => {}
            }
        }
    };
    // One limit for all of it: the account's traffic is told every second.
    let caught_up = tokio::time::timeout(common::patience(), follow).await;
    assert!(caught_up.is_ok(), "the app still shows {shown:?}");
    daemon.stop().await;
}

#[tokio::test]
async fn deleting_needs_the_command_as_confirmation_and_stops_first() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let view = ready_instance(&client, "Work").await;
    let id = view.instance.id;
    client
        .call::<method::InstanceStart>(start("Work", false))
        .await
        .unwrap();

    let error = client
        .call::<method::InstanceDelete>(DeleteInstance {
            id,
            confirm: "Work".into(),
            delete_proxy: false,
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::ConfirmationMismatch);
    assert_eq!(error.param("expected"), Some("claude1"));

    let mut events = client.subscribe(None).await.unwrap();
    client
        .call::<method::InstanceDelete>(DeleteInstance {
            id,
            confirm: "claude1".into(),
            delete_proxy: true,
        })
        .await
        .unwrap();
    next_event(
        &mut events,
        |event| matches!(event, Event::InstanceRemoved(removed) if removed.id == id),
    )
    .await;
    next_event(&mut events, |event| matches!(event, Event::ProxyRemoved(_))).await;
    assert!(
        client
            .call::<method::InstanceList>(())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        client
            .call::<method::ProxyList>(())
            .await
            .unwrap()
            .is_empty()
    );
    let error = client
        .call::<method::InstanceStart>(start("Work", false))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    daemon.stop().await;
}

#[tokio::test]
async fn deleting_and_starting_at_once_leaves_no_account_behind() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = ready_instance(&client, "Work").await.instance.id;
    let (started, deleted) = tokio::join!(
        client.call::<method::InstanceStart>(start("Work", true)),
        client.call::<method::InstanceDelete>(DeleteInstance {
            id,
            confirm: "claude1".into(),
            delete_proxy: false,
        }),
    );
    deleted.unwrap();
    if let Err(error) = started {
        assert!(
            matches!(
                error.code,
                ErrorCode::Cancelled | ErrorCode::NotFound | ErrorCode::Busy
            ),
            "{error:?}"
        );
    }
    assert!(
        client
            .call::<method::InstanceList>(())
            .await
            .unwrap()
            .is_empty()
    );
    daemon.stop().await;
}

#[tokio::test]
async fn slots_are_never_reused() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    create_instance(&client, "One", None).await;
    let two = create_instance(&client, "Two", None).await;
    client
        .call::<method::InstanceDelete>(DeleteInstance {
            id: two.instance.id,
            confirm: "claude2".into(),
            delete_proxy: false,
        })
        .await
        .unwrap();
    let three = create_instance(&client, "Three", None).await;
    assert_eq!(three.instance.slot.get(), 3);
    daemon.stop().await;
}

#[tokio::test]
async fn validation_errors_carry_specific_codes() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let proxy = create_proxy(&client, "tokyo").await;
    create_instance(&client, "Work", Some(proxy)).await;
    let attempt = |name: &str, timezone: &str| cm_proto::NewInstance {
        name: name.into(),
        proxy_id: Some(proxy),
        color: None,
        timezone: Some(timezone.into()),
        locale: None,
        follow_proxy_region: None,
        resources: cm_proto::ResourcesPatch::default(),
        share_sessions: true,
        sync_host_sessions: false,
        claude_version: None,
        has_claude: true,
        has_codex: false,
    };
    let cases = [
        (attempt("claude7", "UTC"), ErrorCode::InvalidName),
        (attempt("42", "UTC"), ErrorCode::InvalidName),
        (attempt("work", "UTC"), ErrorCode::NameTaken),
        (attempt("Home", "Mars/Base"), ErrorCode::InvalidTimezone),
    ];
    for (params, code) in cases {
        let error = client
            .call::<method::InstanceCreate>(params)
            .await
            .unwrap_err();
        assert_eq!(error.code, code);
    }
    let error = client
        .call::<method::ProxyDelete>(ProxyTarget { id: proxy })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::ProxyInUse);
    assert_eq!(error.param("accounts"), Some("claude1"));
    assert_eq!(error.param("proxy"), Some("tokyo"));
    daemon.stop().await;
}

#[tokio::test]
async fn idle_accounts_stop_on_their_own() {
    let daemon = TestDaemon::start_with_timing(Timing {
        idle_unit: Duration::from_millis(100),
        ..fast_timing()
    })
    .await;
    let client = daemon.client().await;
    client
        .call::<method::PrefsUpdate>(PreferencesPatch {
            idle_stop_minutes: Some(1),
            ..PreferencesPatch::default()
        })
        .await
        .unwrap();
    let id = ready_instance(&client, "Work").await.instance.id;
    let mut events = client.subscribe(None).await.unwrap();
    client
        .call::<method::InstanceStart>(start("Work", true))
        .await
        .unwrap();
    next_event(&mut events, |event| {
        matches!(event, Event::Notice(notice) if notice.code == NoticeCode::IdleStopped && notice.instance == Some(id))
    })
    .await;
    let view = client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap();
    assert_eq!(view.status.state, InstanceState::Stopped);
    daemon.stop().await;
}

#[tokio::test]
async fn idle_stop_can_be_turned_off() {
    let daemon = TestDaemon::start_with_timing(Timing {
        idle_unit: Duration::from_millis(20),
        ..fast_timing()
    })
    .await;
    let client = daemon.client().await;
    let preferences = client
        .call::<method::PrefsUpdate>(PreferencesPatch {
            idle_stop_minutes: Some(0),
            ..PreferencesPatch::default()
        })
        .await
        .unwrap();
    assert_eq!(preferences.idle_stop_minutes, 0);
    ready_instance(&client, "Work").await;
    client
        .call::<method::InstanceStart>(start("Work", true))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let status = client.call::<method::SystemStatus>(()).await.unwrap();
    assert_eq!(status.running, 1);
    daemon.stop().await;
}

#[tokio::test]
async fn preferences_are_validated_and_persisted() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let error = client
        .call::<method::PrefsUpdate>(PreferencesPatch {
            idle_stop_minutes: Some(100_000),
            ..PreferencesPatch::default()
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    client
        .call::<method::PrefsUpdate>(PreferencesPatch {
            language: Some(cm_model::LanguagePreference::ZhTw),
            ..PreferencesPatch::default()
        })
        .await
        .unwrap();
    let dir = daemon.stop().await;

    let daemon = TestDaemon::start_in(dir, fast_timing()).await;
    let client = daemon.client().await;
    let preferences: Preferences = client.call::<method::PrefsGet>(()).await.unwrap();
    assert_eq!(preferences.language, cm_model::LanguagePreference::ZhTw);
    assert_eq!(client.welcome().language, cm_model::Language::ZhTw);
    daemon.stop().await;
}

#[tokio::test]
async fn shutting_down_refuses_while_busy_unless_forced() {
    let mut daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    ready_instance(&client, "Work").await;
    client
        .call::<method::InstanceStart>(start("Work", true))
        .await
        .unwrap();
    let error = client
        .call::<method::SystemShutdown>(cm_proto::ShutdownParams { force: false })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Busy);

    let mut events = client.subscribe(None).await.unwrap();
    client
        .call::<method::SystemShutdown>(cm_proto::ShutdownParams { force: true })
        .await
        .unwrap();
    next_event(&mut events, |event| matches!(event, Event::DaemonStopping)).await;
    daemon.wait().await;
    let state = std::fs::read_to_string(daemon.paths.daemon_state()).unwrap();
    assert!(state.contains("\"cleanShutdown\":true"), "{state}");
    assert!(!daemon.paths.socket().exists());
}

#[tokio::test]
async fn stop_all_stops_every_account() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    ready_instance(&client, "One").await;
    ready_instance(&client, "Two").await;
    client
        .call::<method::InstanceStart>(start("One", true))
        .await
        .unwrap();
    client
        .call::<method::InstanceStart>(start("Two", true))
        .await
        .unwrap();
    assert_eq!(
        client
            .call::<method::SystemStatus>(())
            .await
            .unwrap()
            .running,
        2
    );
    client
        .call::<method::InstanceStopAll>(StopAll { force: true })
        .await
        .unwrap();
    eventually(|| async {
        client
            .call::<method::SystemStatus>(())
            .await
            .unwrap()
            .running
            == 0
    })
    .await;
    daemon.stop().await;
}

/// A client that subscribes now is not told `notice`: a change made after its snapshot comes
/// first. What a daemon says by itself as it starts can come between the two on a busy computer.
async fn expect_told_no_more(daemon: &TestDaemon, notice: NoticeCode) {
    let client = daemon.client().await;
    let mut events = client.subscribe(None).await.unwrap();
    assert!(matches!(
        events.next_event().await,
        Some(Event::Snapshot(_))
    ));
    create_proxy(&client, "marker").await;
    let event = next_event(&mut events, |event| match event {
        Event::ProxyChanged(_) => true,
        Event::Notice(told) => told.code == notice,
        _ => false,
    })
    .await;
    assert!(matches!(event, Event::ProxyChanged(_)), "told again");
}

#[tokio::test]
async fn a_crash_is_reported_once() {
    let dir = tempfile::TempDir::new().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(
        data.join("daemon-state.json"),
        br#"{"cleanShutdown":false}"#,
    )
    .unwrap();

    let daemon = TestDaemon::start_in(dir, fast_timing()).await;
    let client = daemon.client().await;
    assert!(
        client
            .call::<method::SystemStatus>(())
            .await
            .unwrap()
            .recovered_from_crash
    );

    let mut first = client.subscribe(None).await.unwrap();
    assert!(matches!(first.next_event().await, Some(Event::Snapshot(_))));
    assert!(matches!(
        first.next_event().await,
        Some(Event::Notice(notice)) if notice.code == NoticeCode::DaemonRecovered
    ));

    expect_told_no_more(&daemon, NoticeCode::DaemonRecovered).await;

    let dir = daemon.stop().await;
    let daemon = TestDaemon::start_in(dir, fast_timing()).await;
    let client = daemon.client().await;
    assert!(
        !client
            .call::<method::SystemStatus>(())
            .await
            .unwrap()
            .recovered_from_crash
    );
    daemon.stop().await;
}

#[tokio::test]
async fn accounts_stopped_for_an_update_are_reported_once() {
    let dir = tempfile::TempDir::new().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(
        data.join("daemon-state.json"),
        br#"{"cleanShutdown":true,"stoppedForUpdate":true}"#,
    )
    .unwrap();

    let daemon = TestDaemon::start_in(dir, fast_timing()).await;
    let client = daemon.client().await;
    assert!(
        !client
            .call::<method::SystemStatus>(())
            .await
            .unwrap()
            .recovered_from_crash,
        "an update is not a crash"
    );
    let mut first = client.subscribe(None).await.unwrap();
    assert!(matches!(first.next_event().await, Some(Event::Snapshot(_))));
    assert!(matches!(
        first.next_event().await,
        Some(Event::Notice(notice)) if notice.code == NoticeCode::DaemonUpdated
    ));

    expect_told_no_more(&daemon, NoticeCode::DaemonUpdated).await;
    daemon.stop().await;
}

#[tokio::test]
async fn subscriptions_can_follow_one_account() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    ready_instance(&client, "One").await;
    let two = ready_instance(&client, "Two").await.instance.id;
    let watcher = daemon.client().await;
    let mut events = watcher.subscribe(Some("claude2".into())).await.unwrap();
    let Some(Event::Snapshot(snapshot)) = events.next_event().await else {
        panic!("expected a snapshot");
    };
    assert_eq!(snapshot.instances.len(), 1);
    assert_eq!(snapshot.instances[0].instance.id, two);

    client
        .call::<method::InstanceStart>(start("One", true))
        .await
        .unwrap();
    client
        .call::<method::InstanceStart>(start("Two", true))
        .await
        .unwrap();
    let event = next_event(&mut events, |event| event.instance().is_some()).await;
    assert_eq!(
        event.instance(),
        Some(two),
        "events about claude1 are filtered out"
    );
    daemon.stop().await;
}
