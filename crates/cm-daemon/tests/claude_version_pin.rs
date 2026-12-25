//! The Claude Code release an account is held to, through the daemon with the account on
//! cm-instance's fake hypervisor: chosen when creating the account and checked by the daemon,
//! installed and recorded at the start, changed in the settings for the next start (the
//! account says a restart is pending meanwhile), and a release that does not exist reported by
//! name in the account's setup.
//!
//! Accounts that start use the fixture machine profile: one made through `instance.create`
//! first runs the disk initializer.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_client::Client;
use cm_model::{ClaudeVersion, InstanceId};
use cm_proto::method;
use cm_proto::{
    ApiError, ClaudeCodeStatus, ClaudeVersionChange, ErrorCode, InstancePatch, InstanceState,
    InstanceStatus, InstanceTarget, InstanceView, NewInstance, ResourcesPatch, SetupState,
    StartInstance, UpdateInstance,
};
use common::eventually;
use common::real::RealDaemon;

fn version(text: &str) -> ClaudeVersion {
    ClaudeVersion::parse(text).unwrap()
}

async fn create(client: &Client, claude_version: Option<&str>) -> Result<InstanceView, ApiError> {
    client
        .call::<method::InstanceCreate>(NewInstance {
            name: "Work".into(),
            proxy_id: None,
            color: None,
            timezone: Some("UTC".into()),
            locale: None,
            follow_proxy_region: None,
            resources: ResourcesPatch::default(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: claude_version.map(str::to_owned),
            has_claude: true,
            has_codex: false,
        })
        .await
}

async fn view(client: &Client) -> InstanceView {
    client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap()
}

async fn status(client: &Client) -> InstanceStatus {
    view(client).await.status
}

async fn start(client: &Client) {
    let status = client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    assert_eq!(status.state, InstanceState::Running);
}

async fn restart(client: &Client) {
    client
        .call::<method::InstanceRestart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
}

async fn change(
    client: &Client,
    id: InstanceId,
    change: ClaudeVersionChange,
) -> Result<InstanceView, ApiError> {
    client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id,
            patch: InstancePatch {
                claude_version: Some(change),
                ..InstancePatch::default()
            },
        })
        .await
}

/// Waits until the account reports Claude Code as `wanted` and its setup is done.
async fn settled(client: &Client, wanted: &ClaudeCodeStatus) {
    eventually(|| async {
        let status = status(client).await;
        status.claude_code.as_ref() == Some(wanted) && status.setup == Some(SetupState::Done)
    })
    .await;
}

fn claude_code(installed: &str, pinned: Option<&str>) -> ClaudeCodeStatus {
    ClaudeCodeStatus {
        version: Some(installed.to_owned()),
        pinned: pinned.map(version),
    }
}

#[tokio::test]
async fn the_daemon_checks_the_version_it_is_given() {
    let daemon = RealDaemon::start().await;
    let client = daemon.client().await;
    let refused = create(&client, Some("2.1")).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidClaudeVersion);
    assert_eq!(refused.param("version"), Some("2.1"));
    let refused = create(&client, Some("2.1.300")).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ClaudeVersionTooOld);
    assert_eq!(refused.param("version"), Some("2.1.300"));
    assert_eq!(refused.param("minimum"), Some("2.1.325"));
    let refused = create(&client, Some("2.1.325; reboot")).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidClaudeVersion);
    let pinned = create(&client, Some(" 2.1.330 ")).await.unwrap();
    assert_eq!(pinned.instance.claude_version, Some(version("2.1.330")));
    assert_eq!(
        pinned.instance.slot.get(),
        1,
        "the refusals created nothing"
    );

    let id = pinned.instance.id;
    let refused = change(&client, id, ClaudeVersionChange::Pin("2.1.324".into()))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::ClaudeVersionTooOld);
    let refused = change(&client, id, ClaudeVersionChange::Pin("latest".into()))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidClaudeVersion);
    assert_eq!(
        view(&client).await.instance.claude_version,
        Some(version("2.1.330"))
    );
    let latest = change(&client, id, ClaudeVersionChange::Latest)
        .await
        .unwrap();
    assert_eq!(latest.instance.claude_version, None);
    assert!(
        !latest.status.pending_restart,
        "a stopped account just starts with it"
    );
}

#[tokio::test]
async fn a_new_account_follows_the_latest_unless_asked() {
    let daemon = RealDaemon::start().await;
    let client = daemon.client().await;
    assert_eq!(
        create(&client, None).await.unwrap().instance.claude_version,
        None
    );
}

#[tokio::test]
async fn a_pinned_account_starts_on_its_release_and_changes_at_the_next_start() {
    let (daemon, client, id) =
        RealDaemon::with_ready_fixture_account("Work", Some(version("2.1.330"))).await;
    start(&client).await;
    settled(&client, &claude_code("2.1.330", Some("2.1.330"))).await;
    assert_eq!(
        daemon.hypervisor.os.lock().unwrap().claude_pin.as_deref(),
        Some("2.1.330")
    );

    // Changed while running: it waits for the next start, and says so.
    let changed = change(&client, id, ClaudeVersionChange::Pin("2.1.331".into()))
        .await
        .unwrap();
    assert!(changed.status.pending_restart);
    assert_eq!(
        status(&client).await.claude_code,
        Some(claude_code("2.1.330", Some("2.1.330")))
    );
    restart(&client).await;
    settled(&client, &claude_code("2.1.331", Some("2.1.331"))).await;
    assert!(!status(&client).await.pending_restart);

    // The latest again: the pin goes, nothing is reinstalled.
    let runs = daemon.hypervisor.os.lock().unwrap().installer_runs();
    let changed = change(&client, id, ClaudeVersionChange::Latest)
        .await
        .unwrap();
    assert_eq!(changed.instance.claude_version, None);
    restart(&client).await;
    settled(&client, &claude_code("2.1.331", None)).await;
    let os = daemon.hypervisor.os.lock().unwrap();
    assert_eq!(os.claude_pin, None);
    assert_eq!(os.installer_runs(), runs);
}

#[tokio::test]
async fn a_release_that_does_not_exist_is_named_in_the_setup() {
    let (daemon, client, _) =
        RealDaemon::with_ready_fixture_account("Work", Some(version("2.1.998"))).await;
    daemon
        .hypervisor
        .os
        .lock()
        .unwrap()
        .unreleased_claude_versions = vec!["2.1.998".into()];
    start(&client).await;
    eventually(|| async { matches!(status(&client).await.setup, Some(SetupState::Failed { .. })) })
        .await;
    let Some(SetupState::Failed { error }) = status(&client).await.setup else {
        unreachable!("the setup failed");
    };
    assert_eq!(error.code, ErrorCode::ClaudeVersionUnavailable);
    assert_eq!(error.param("version"), Some("2.1.998"));
    assert_eq!(error.param("account"), Some("claude1"));
    assert_eq!(daemon.hypervisor.os.lock().unwrap().installer_runs(), 1);
}
