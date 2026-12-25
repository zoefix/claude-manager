//! `cm backup` without a terminal: passwords arrive on standard input, one per line.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::Duration;

use cm_model::LanguagePreference;
use cm_proto::method;
use cm_proto::{NewInstance, PreferencesPatch, ResourcesPatch};
use common::{TestDaemon, output};

const STEP: Duration = Duration::from_millis(10);
const PASSWORD: &str = "correct horse battery staple";

/// Runs `cm backup …` against `daemon` with `input` on standard input.
async fn backup(
    daemon: &TestDaemon,
    cwd: &Path,
    args: &[&str],
    input: &str,
) -> (Option<i32>, String, String) {
    let mut command = daemon.cm(cwd);
    command
        .arg("backup")
        .args(args)
        .write_stdin(input.to_owned());
    let result = output(command).await;
    (
        result.status.code(),
        String::from_utf8_lossy(&result.stdout).into_owned(),
        String::from_utf8_lossy(&result.stderr).into_owned(),
    )
}

fn twice(password: &str) -> String {
    format!("{password}\n{password}\n")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn backs_up_inspects_and_restores_into_another_setup() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let files = tempfile::TempDir::new().unwrap();
    let file = files.path().join("settings.cmbackup");

    // A relative name is taken from the current folder.
    let (status, stdout, stderr) = backup(
        &daemon,
        files.path(),
        &["create", "settings.cmbackup"],
        &twice(PASSWORD),
    )
    .await;
    assert_eq!(status, Some(0), "{stderr}");
    assert!(stdout.contains("Saved the backup to "), "{stdout}");
    assert!(stdout.contains("claude1  Test     fake"), "{stdout}");
    assert!(stdout.contains("Shared folders: 1"), "{stdout}");
    assert_eq!(std::fs::metadata(&file).unwrap().mode() & 0o777, 0o600);
    assert!(!stdout.contains(PASSWORD) && !stderr.contains(PASSWORD));

    let path = file.to_str().unwrap();
    let (status, stdout, _) = backup(
        &daemon,
        project.path(),
        &["inspect", path],
        &format!("{PASSWORD}\n"),
    )
    .await;
    assert_eq!(status, Some(0));
    assert!(stdout.contains("Backup made "), "{stdout}");
    assert!(stdout.contains("Proxy servers: 1"), "{stdout}");

    let target = TestDaemon::start(STEP).await;
    target
        .client()
        .await
        .call::<method::PrefsUpdate>(PreferencesPatch {
            language: Some(LanguagePreference::ZhTw),
            ..PreferencesPatch::default()
        })
        .await
        .unwrap();
    let (status, _, stderr) = backup(
        &target,
        project.path(),
        &["restore", path],
        &format!("{PASSWORD}\n"),
    )
    .await;
    assert_eq!(status, Some(125), "a prompt is impossible without --yes");
    assert!(stderr.contains("--yes"), "{stderr}");

    let (status, stdout, stderr) = backup(
        &target,
        project.path(),
        &["restore", path, "--yes"],
        &format!("{PASSWORD}\n"),
    )
    .await;
    assert_eq!(status, Some(0), "{stderr}");
    assert!(stdout.contains("備份時間："), "{stdout}");
    assert!(stdout.contains("已從備份還原設定。"), "{stdout}");
    assert!(stdout.contains("新帳號"), "{stdout}");
    assert!(stdout.contains("第一次啟動時會自動設定"), "{stdout}");

    let mut list = target.cm(project.path());
    list.arg("list");
    let listed = String::from_utf8_lossy(&output(list).await.stdout).into_owned();
    assert!(
        listed.contains("Test") && listed.contains("claude1"),
        "{listed}"
    );
    target.stop().await;
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn explains_password_and_file_problems() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let files = tempfile::TempDir::new().unwrap();
    let file = files.path().join("settings.cmbackup");
    let path = file.to_str().unwrap();

    let (status, _, stderr) =
        backup(&daemon, project.path(), &["create", path], &twice("short")).await;
    assert_eq!(status, Some(125));
    assert!(
        stderr.contains("too short") && stderr.contains("12"),
        "{stderr}"
    );
    assert!(!file.exists());

    let mismatched = format!("{PASSWORD}\n{PASSWORD}!\n");
    let (status, _, stderr) = backup(&daemon, project.path(), &["create", path], &mismatched).await;
    assert_eq!(status, Some(125));
    assert!(stderr.contains("don't match"), "{stderr}");

    let (status, _, _) = backup(&daemon, project.path(), &["create", path], &twice(PASSWORD)).await;
    assert_eq!(status, Some(0));
    let (status, _, stderr) =
        backup(&daemon, project.path(), &["create", path], &twice(PASSWORD)).await;
    assert_eq!(status, Some(125));
    assert!(stderr.contains("already exists"), "{stderr}");
    assert!(stderr.contains("--overwrite"), "{stderr}");
    let (status, _, _) = backup(
        &daemon,
        project.path(),
        &["create", path, "--overwrite"],
        &twice(PASSWORD),
    )
    .await;
    assert_eq!(status, Some(0));

    let (status, _, stderr) = backup(
        &daemon,
        project.path(),
        &["inspect", path],
        "not the password\n",
    )
    .await;
    assert_eq!(status, Some(125));
    assert!(stderr.contains("password is incorrect"), "{stderr}");
    assert!(!stderr.contains("not the password"), "{stderr}");
    daemon.stop().await;
}

/// Adds an account that has Codex alone.
async fn add_codex(daemon: &TestDaemon, name: &str) {
    let account = NewInstance {
        name: name.into(),
        proxy_id: None,
        color: None,
        timezone: Some("UTC".into()),
        locale: None,
        follow_proxy_region: None,
        resources: ResourcesPatch::default(),
        share_sessions: false,
        sync_host_sessions: false,
        claude_version: None,
        has_claude: false,
        has_codex: true,
    };
    let client = daemon.client().await;
    let created = client.call::<method::InstanceCreate>(account).await;
    created.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_account_with_codex_alone_goes_by_its_own_command() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    add_codex(&daemon, "Alone").await;
    let files = tempfile::TempDir::new().unwrap();
    let file = files.path().join("settings.cmbackup");
    let path = file.to_str().unwrap();
    let (status, stdout, stderr) =
        backup(&daemon, project.path(), &["create", path], &twice(PASSWORD)).await;
    assert_eq!(status, Some(0), "{stderr}");
    assert!(stdout.contains("claude1  Test     fake"), "{stdout}");
    assert!(stdout.contains("codex2   Alone    —"), "{stdout}");
    daemon.stop().await;

    let (target, project) = TestDaemon::with_account(STEP).await;
    add_codex(&target, "Here already").await;
    let (status, stdout, stderr) = backup(
        &target,
        project.path(),
        &["restore", path, "--yes"],
        &format!("{PASSWORD}\n"),
    )
    .await;
    assert_eq!(status, Some(0), "{stderr}");
    for note in ["claude1 in the backup, but", "codex2 in the backup, but"] {
        assert!(stdout.contains(note), "{stdout}");
    }
    assert!(!stdout.contains("claude2"), "{stdout}");
    target.stop().await;
}
