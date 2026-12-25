//! The git guard inside the daemon: it follows the shared folders and the account that may
//! change each one, announces what it takes out, and answers `guard.list` and
//! `guard.restore`. Simulated accounts, and a temporary home folder and project folder.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::Path;
use std::time::Duration;

use cm_daemon::{Endpoints, Options, RuntimeChoice};
use cm_proto::method;
use cm_proto::{
    ErrorCode, Event, GuardItemKind, GuardItemState, GuardTarget, InstanceState, NoticeCode,
    StartInstance, StopInstance,
};
use common::{
    TestDaemon, canonical, eventually, fast_timing, next_event, ready_instance, share,
    test_shortcuts,
};
use tempfile::TempDir;

async fn start_daemon() -> TestDaemon {
    let dir = TempDir::new().unwrap();
    let shortcuts = test_shortcuts(dir.path(), "/bin/zsh");
    let home = shortcuts.home.clone();
    TestDaemon::launch_with(dir, |paths, secrets, open_app| Options {
        paths: paths.clone(),
        runtime: RuntimeChoice::Fake,
        secrets,
        home,
        timing: fast_timing(),
        shortcuts,
        endpoints: Endpoints::unchecked(),
        open_app,
    })
    .await
}

fn git_folder(path: &Path) {
    std::fs::create_dir_all(path.join("objects")).unwrap();
    std::fs::create_dir_all(path.join("refs")).unwrap();
    std::fs::write(path.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::write(path.join("config"), "[core]\n\tbare = false\n").unwrap();
}

/// Whether the guard's record of some folder says an account can change it.
fn is_guarding_a_writer(daemon: &TestDaemon) -> bool {
    let folders = daemon.paths.data_dir().join("guard/folders");
    std::fs::read_dir(folders).is_ok_and(|entries| {
        entries.filter_map(Result::ok).any(|entry| {
            std::fs::read_to_string(entry.path()).is_ok_and(|text| text.contains("\"epoch\":{"))
        })
    })
}

/// The guard's record of a folder, if it has one.
fn record_of(daemon: &TestDaemon, folder: &Path) -> Option<serde_json::Value> {
    let folders = daemon.paths.data_dir().join("guard/folders");
    std::fs::read_dir(folders)
        .ok()?
        .filter_map(Result::ok)
        .find_map(|entry| {
            let text = std::fs::read_to_string(entry.path()).ok()?;
            let record: serde_json::Value = serde_json::from_str(&text).ok()?;
            (record["path"].as_str() == folder.to_str()).then_some(record)
        })
}

#[tokio::test(flavor = "multi_thread")]
#[cfg_attr(target_os = "linux", ignore = "macOS only: Linux watches no folder")]
async fn a_running_writer_cannot_plant_git_configuration() {
    let daemon = start_daemon().await;
    let client = daemon.client().await;
    let mut events = client.subscribe(None).await.unwrap();
    let account = ready_instance(&client, "Work").await;
    let id = account.instance.id;
    // Not in the checkout: a Claude Manager that runs meanwhile and shares the checkout guards it
    // too, and would take out first what is planted here.
    let project = TempDir::new().unwrap();
    git_folder(&project.path().join(".git"));
    share(&client, project.path(), id).await;

    client
        .call::<method::InstanceStart>(StartInstance {
            instance: id.to_string(),
            wait: true,
        })
        .await
        .unwrap();
    eventually(|| async { is_guarding_a_writer(&daemon) }).await;

    let config = project.path().join(".git/config");
    std::fs::write(
        &config,
        "[core]\n\tbare = false\n\tfsmonitor = /tmp/planted\n",
    )
    .unwrap();
    let event = next_event(&mut events, |event| {
        matches!(event, Event::Notice(notice) if notice.code == NoticeCode::GitConfigReverted)
    })
    .await;
    let Event::Notice(notice) = event else {
        unreachable!()
    };
    assert_eq!(notice.instance, Some(id));
    assert_eq!(notice.params["keys"], "core.fsmonitor");
    assert_eq!(notice.params["account"], "claude1");
    let repo = canonical(project.path());
    assert_eq!(notice.params["repo"], repo.to_str().unwrap());
    assert_eq!(notice.params["folder"], repo.to_str().unwrap());
    assert_eq!(
        std::fs::read_to_string(&config).unwrap(),
        "[core]\n\tbare = false\n"
    );

    let items = client.call::<method::GuardList>(()).await.unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, notice.params["id"]);
    assert_eq!(items[0].kind, GuardItemKind::Config);
    assert!(items[0].restorable);

    let restored = client
        .call::<method::GuardRestore>(GuardTarget {
            id: items[0].id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(restored.state, GuardItemState::Restored);
    assert!(
        std::fs::read_to_string(&config)
            .unwrap()
            .contains("fsmonitor")
    );
    let again = client
        .call::<method::GuardRestore>(GuardTarget {
            id: items[0].id.clone(),
        })
        .await
        .unwrap_err();
    assert_eq!(again.code, ErrorCode::GuardNotRestorable);
    assert_eq!(again.param("state"), Some("restored"));
    let missing = client
        .call::<method::GuardRestore>(GuardTarget { id: "x1".into() })
        .await
        .unwrap_err();
    assert_eq!(missing.code, ErrorCode::NotFound);

    client
        .call::<method::InstanceStop>(StopInstance {
            instance: id.to_string(),
            force: false,
        })
        .await
        .unwrap();
    next_event(&mut events, |event| {
        matches!(event, Event::InstanceStatus(change) if change.instance == id && change.status.state == InstanceState::Stopped)
    })
    .await;
    // Once the closing check is done, changes are the user's own again.
    eventually(|| async { !is_guarding_a_writer(&daemon) }).await;
    std::fs::write(&config, "[core]\n\tpager = less\n").unwrap();
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(
        std::fs::read_to_string(&config).unwrap(),
        "[core]\n\tpager = less\n"
    );
    assert_eq!(client.call::<method::GuardList>(()).await.unwrap().len(), 1);
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
#[cfg_attr(target_os = "linux", ignore = "macOS only: Linux watches no folder")]
async fn a_folder_shared_while_its_account_runs_keeps_its_git_file() {
    let daemon = start_daemon().await;
    let client = daemon.client().await;
    let mut events = client.subscribe(None).await.unwrap();
    let account = ready_instance(&client, "Work").await;
    let id = account.instance.id;
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: id.to_string(),
            wait: true,
        })
        .await
        .unwrap();
    // As `git worktree add` or `git init --separate-git-dir` leave it, shared right after: the
    // git folder is elsewhere. Not in the checkout, for the same reason as above.
    let gitdir = TempDir::new().unwrap();
    git_folder(gitdir.path());
    let project = TempDir::new().unwrap();
    let pointer = format!("gitdir: {}\n", gitdir.path().display());
    std::fs::write(project.path().join(".git"), &pointer).unwrap();
    share(&client, project.path(), id).await;

    let repo = canonical(project.path());
    let git_file = repo.join(".git");
    eventually(|| async {
        record_of(&daemon, &repo).is_some_and(|record| {
            record["epoch"].is_object()
                && record["files"][git_file.to_str().unwrap()]["kind"] == "link"
        })
    })
    .await;
    assert_eq!(std::fs::read_to_string(&git_file).unwrap(), pointer);
    assert!(
        client
            .call::<method::GuardList>(())
            .await
            .unwrap()
            .is_empty()
    );

    // Once the account has the folder, a pointer out of it is still taken out.
    std::fs::create_dir_all(repo.join("sub")).unwrap();
    std::fs::write(repo.join("sub/.git"), &pointer).unwrap();
    let event = next_event(&mut events, |event| {
        matches!(event, Event::Notice(notice) if notice.code == NoticeCode::GitLinkQuarantined)
    })
    .await;
    let Event::Notice(notice) = event else {
        unreachable!()
    };
    assert_eq!(notice.instance, Some(id));
    assert!(!repo.join("sub/.git").exists());
    assert_eq!(std::fs::read_to_string(&git_file).unwrap(), pointer);
    let items = client.call::<method::GuardList>(()).await.unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].kind, GuardItemKind::Link);
    daemon.stop().await;
}
