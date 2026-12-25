//! The `cm` binary inside a pseudo-terminal: prompts, raw mode, resizing, and Ctrl-C.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use cm_proto::method;
use cm_proto::{AddFolder, InstanceState, InstanceTarget, NewInstance, ResourcesPatch};
use common::pty::{Terminal, WAIT};
use common::{TestDaemon, project_dir};

const STEP: Duration = Duration::from_millis(10);

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn offers_to_share_the_current_folder() {
    let (daemon, _project) = TestDaemon::with_account(STEP).await;
    let elsewhere = project_dir();
    let mut terminal = Terminal::run(
        &daemon,
        elsewhere.path(),
        &["shell", "Test", "--", "sh", "-c", "echo shared-ok"],
    );
    terminal.wait_for("[Y/n]").await;
    assert!(terminal.text().contains("claude1"));
    terminal.send(b"y\r");
    terminal.wait_for("shared-ok").await;
    assert_eq!(terminal.exit_code().await, 0);

    let folders = daemon
        .client()
        .await
        .call::<method::FolderList>(())
        .await
        .unwrap();
    assert_eq!(folders.len(), 2, "the folder is now shared");
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn declining_to_share_is_a_manager_error() {
    let (daemon, _project) = TestDaemon::with_account(STEP).await;
    let elsewhere = project_dir();
    let mut terminal = Terminal::run(&daemon, elsewhere.path(), &["shell", "Test", "--", "true"]);
    terminal.wait_for("[Y/n]").await;
    terminal.send(b"n\r");
    assert_eq!(terminal.exit_code().await, 125);
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn resizing_the_terminal_reaches_the_session() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let script = "stty size; while read line; do stty size; done";
    let mut terminal = Terminal::run(
        &daemon,
        project.path(),
        &["shell", "Test", "--", "sh", "-c", script],
    );
    terminal.wait_for("24 80").await;
    terminal.resize(30, 100);
    let deadline = tokio::time::Instant::now() + WAIT;
    while !terminal.text().contains("30 100") {
        assert!(
            tokio::time::Instant::now() < deadline,
            "{:?}",
            terminal.text()
        );
        terminal.send(b"\r");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // Ctrl-D ends the loop's input inside the session.
    terminal.send(b"\x04");
    assert_eq!(terminal.exit_code().await, 0);
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ctrl_c_in_a_session_is_input_for_the_program() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let script = "trap 'echo got-int' INT; echo cm-session-ready; sleep 5; echo after";
    let mut terminal = Terminal::run(
        &daemon,
        project.path(),
        &["shell", "Test", "--", "sh", "-c", script],
    );
    terminal.wait_for("cm-session-ready").await;
    terminal.send(b"\x03");
    terminal.wait_for("got-int").await;
    terminal.wait_for("after").await;
    assert_eq!(
        terminal.exit_code().await,
        0,
        "cm itself was not interrupted"
    );
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ctrl_c_while_starting_detaches_and_the_account_keeps_starting() {
    let (daemon, project) = TestDaemon::with_account(Duration::from_millis(400)).await;
    let mut terminal = Terminal::run(&daemon, project.path(), &["shell", "Test", "--", "true"]);
    terminal.wait_for("Starting").await;
    terminal.send(b"\x03");
    terminal.wait_for("keeps starting").await;
    assert_eq!(terminal.exit_code().await, 130);

    let client = daemon.client().await;
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let view = client
            .call::<method::InstanceGet>(InstanceTarget {
                instance: "Test".into(),
            })
            .await
            .unwrap();
        if view.status.state == InstanceState::Running {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "{:?}",
            view.status.state
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    daemon.stop().await;
}

/// A second account, Two (claude2), on the same proxy as Test.
async fn second_account(daemon: &TestDaemon) {
    let client = daemon.client().await;
    let proxies = client.call::<method::ProxyList>(()).await.unwrap();
    client
        .call::<method::InstanceCreate>(NewInstance {
            name: "Two".into(),
            proxy_id: Some(proxies[0].id),
            color: None,
            timezone: Some("UTC".into()),
            locale: None,
            follow_proxy_region: None,
            resources: ResourcesPatch::default(),
            share_sessions: true,
            sync_host_sessions: false,
            claude_version: None,
            has_claude: true,
            has_codex: false,
        })
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_inside_a_shared_one_offers_the_whole_folder() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    second_account(&daemon).await;
    let sub = project.path().join("sub");
    std::fs::create_dir(&sub).unwrap();
    let mut terminal = Terminal::run(
        &daemon,
        project.path(),
        &["folder", "add", sub.to_str().unwrap(), "--account", "Two"],
    );
    terminal.wait_for("[y/N]").await;
    assert!(terminal.text().contains("claude2 would get all of"));
    terminal.send(b"y\r");
    assert_eq!(terminal.exit_code().await, 0);

    let folders = daemon
        .client()
        .await
        .call::<method::FolderList>(())
        .await
        .unwrap();
    assert_eq!(folders.len(), 1, "no overlapping share");
    assert_eq!(folders[0].instances.len(), 2);
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replacing_shared_folders_needs_a_yes() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let parent = project_dir();
    let client = daemon.client().await;
    for name in ["a", "b"] {
        let child = parent.path().join(name);
        std::fs::create_dir(&child).unwrap();
        client
            .call::<method::FolderAdd>(AddFolder {
                path: child.to_str().unwrap().into(),
                instances: vec!["Test".into()],
                replace: false,
            })
            .await
            .unwrap();
    }
    let args = ["folder", "add", parent.path().to_str().unwrap()];
    let mut declined = Terminal::run(&daemon, project.path(), &args);
    declined.wait_for("[y/N]").await;
    declined.send(b"\r");
    assert_eq!(declined.exit_code().await, 125, "the default is no");
    let folders = client.call::<method::FolderList>(()).await.unwrap();
    assert_eq!(folders.len(), 3, "nothing changed");

    let mut accepted = Terminal::run(&daemon, project.path(), &args);
    accepted.wait_for("[y/N]").await;
    accepted.send(b"y\r");
    accepted.wait_for("It replaces").await;
    assert_eq!(accepted.exit_code().await, 0);
    let folders = client.call::<method::FolderList>(()).await.unwrap();
    assert_eq!(folders.len(), 2, "the parent replaced both");
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_inside_another_accounts_folder_offers_that_folder() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    second_account(&daemon).await;
    let sub = project.path().join("sub");
    std::fs::create_dir(&sub).unwrap();
    let mut terminal = Terminal::run(
        &daemon,
        &sub,
        &["shell", "Two", "--", "sh", "-c", "echo shared-ok"],
    );
    terminal.wait_for("[Y/n]").await;
    let project_name = project.path().file_name().unwrap().to_str().unwrap();
    assert!(
        terminal.text().contains(project_name),
        "{}",
        terminal.text()
    );
    terminal.send(b"y\r");
    terminal.wait_for("shared-ok").await;
    assert_eq!(terminal.exit_code().await, 0);
    let folders = daemon
        .client()
        .await
        .call::<method::FolderList>(())
        .await
        .unwrap();
    assert_eq!(
        folders.len(),
        1,
        "the covering folder was shared, not a new one"
    );
    daemon.stop().await;
}

const LINK_SECRET: &str = "S3cret-pass";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_proxy_link_is_asked_for_without_showing_it() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let mut terminal = Terminal::run(
        &daemon,
        project.path(),
        &["proxy", "add", "linked", "--link", "-"],
    );
    terminal.wait_for("Proxy link: ").await;
    terminal.send(format!("nonsense:{LINK_SECRET}\r").as_bytes());
    terminal.wait_for("can’t be used").await;
    assert!(
        !terminal.text().contains(LINK_SECRET),
        "{}",
        terminal.text()
    );
    assert_eq!(terminal.exit_code().await, 125);
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn outbound_json_typed_over_several_lines_is_read_whole() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let mut terminal = Terminal::run(
        &daemon,
        project.path(),
        &["proxy", "add", "linked", "--link", "-"],
    );
    terminal.wait_for("Proxy link: ").await;
    let json = format!(
        "{{\r  \"protocol\": \"socks\",\r  \"settings\": {{\r    \"address\": \"127.0.0.1\",\r    \
         \"port\": 1082,\r    \"user\": \"alice\",\r    \"pass\": \"{LINK_SECRET}\"\r  }}\r}}\r"
    );
    terminal.send(json.as_bytes());
    // Only the whole object makes a proxy; the first line alone is no link at all.
    terminal
        .wait_for("Added proxy server linked (127.0.0.1:1082).")
        .await;
    assert!(
        !terminal.text().contains(LINK_SECRET),
        "{}",
        terminal.text()
    );
    assert_eq!(terminal.exit_code().await, 0);
    daemon.stop().await;
}
