//! The `cm` binary without a terminal, against an in-process daemon.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::os::unix::fs::symlink;
use std::path::Path;
use std::time::Duration;

use cm_proto::method;
use cm_proto::{AddFolder, NewInstance, ResourcesPatch};
use common::{TestDaemon, cm_binary, output, project_dir};

const STEP: Duration = Duration::from_millis(10);

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn exit_codes_pass_through() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let cases: &[(&[&str], i32)] = &[
        (&["true"], 0),
        (&["sh", "-c", "exit 7"], 7),
        (&["no-such-command-for-cm"], 127),
        (&["sh", "-c", "kill -INT $$"], 130),
    ];
    for (argv, expected) in cases {
        let mut command = daemon.cm(project.path());
        command.args(["shell", "Test", "--"]).args(*argv);
        let result = output(command).await;
        assert_eq!(
            result.status.code(),
            Some(*expected),
            "{argv:?}: {result:?}"
        );
    }
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stdout_and_stderr_stay_separate() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let mut command = daemon.cm(project.path());
    command.args(["shell", "Test", "--", "sh", "-c", "echo out; echo err >&2"]);
    let result = output(command).await;
    assert_eq!(result.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&result.stdout), "out\n");
    assert_eq!(String::from_utf8_lossy(&result.stderr), "err\n");
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn piped_input_reaches_the_program_with_end_of_input() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let mut command = daemon.cm(project.path());
    command
        .args(["shell", "Test", "--", "cat"])
        .write_stdin("hi");
    let result = output(command).await;
    assert_eq!(result.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&result.stdout), "hi");
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn large_input_echoed_back_does_not_stall() {
    const TOTAL: usize = 16 << 20;
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let mut command = daemon.cm(project.path());
    command
        .args(["shell", "Test", "--", "cat"])
        .write_stdin(vec![b'x'; TOTAL])
        .timeout(Duration::from_secs(60));
    let result = output(command).await;
    assert_eq!(result.status.code(), Some(0), "stalled or failed");
    assert_eq!(result.stdout.len(), TOTAL);
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shortcut_names_run_claude_in_their_account() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let links = tempfile::TempDir::new().unwrap();
    let shortcut = links.path().join("claude1");
    symlink(cm_binary(), &shortcut).unwrap();
    let mut command = assert_cmd::Command::new(&shortcut);
    command
        .current_dir(project.path())
        .envs(daemon.env())
        .args(["-p", "say hi", "--verbose"]);
    let result = output(command).await;
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert_eq!(
        String::from_utf8_lossy(&result.stdout),
        "fake claude -p say hi --verbose\n"
    );
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn codex_runs_in_an_account_that_has_it() {
    let (daemon, project) = TestDaemon::with_codex(STEP).await;
    let mut command = daemon.cm(project.path());
    command.args(["codex", "Test", "--", "resume", "01a2", "--search"]);
    let result = output(command).await;
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert_eq!(
        String::from_utf8_lossy(&result.stdout),
        "fake codex resume 01a2 --search\n"
    );
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shortcut_names_run_codex_in_their_account() {
    let (daemon, project) = TestDaemon::with_codex(STEP).await;
    let links = tempfile::TempDir::new().unwrap();
    let shortcut = links.path().join("codex1");
    symlink(cm_binary(), &shortcut).unwrap();
    let run = |folder: &Path| {
        let mut command = assert_cmd::Command::new(&shortcut);
        command
            .current_dir(folder)
            .envs(daemon.env())
            .args(["exec", "say hi", "--json"]);
        output(command)
    };
    let result = run(project.path()).await;
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert_eq!(
        String::from_utf8_lossy(&result.stdout),
        "fake codex exec say hi --json\n"
    );

    // What the account goes by is `claude1`; it is told of as it was opened.
    let elsewhere = project_dir();
    let refused = run(elsewhere.path()).await;
    assert_eq!(refused.status.code(), Some(125), "{refused:?}");
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(stderr.contains("isn't shared with codex1"), "{stderr}");
    assert!(stderr.contains("--account codex1"), "{stderr}");
    daemon.stop().await;
}

/// Names may not look like a command, but one from before `codexN` was a command stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shortcut_goes_by_its_number_whatever_accounts_are_called() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    daemon.add_account("Second", true, project.path()).await;
    rusqlite::Connection::open(daemon.paths.state_db())
        .unwrap()
        .execute("UPDATE instances SET name = 'codex2' WHERE slot = 1", [])
        .unwrap();
    let links = tempfile::TempDir::new().unwrap();
    let shortcut = links.path().join("codex2");
    symlink(cm_binary(), &shortcut).unwrap();
    let mut command = assert_cmd::Command::new(&shortcut);
    command
        .current_dir(project.path())
        .envs(daemon.env())
        .arg("--version");
    let result = output(command).await;
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert_eq!(
        String::from_utf8_lossy(&result.stdout),
        "fake codex --version\n"
    );
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_account_without_codex_says_so_and_does_not_start() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let mut by_name = daemon.cm(project.path());
    by_name.args(["codex", "Test"]);
    // One that is left, or was made by hand.
    let links = tempfile::TempDir::new().unwrap();
    let shortcut = links.path().join("codex1");
    symlink(cm_binary(), &shortcut).unwrap();
    let mut by_shortcut = assert_cmd::Command::new(&shortcut);
    by_shortcut.current_dir(project.path()).envs(daemon.env());
    for command in [by_name, by_shortcut] {
        let result = output(command).await;
        assert_eq!(result.status.code(), Some(125), "{result:?}");
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            stderr.contains("This account doesn't have Codex"),
            "{stderr}"
        );
    }
    let mut command = daemon.cm(project.path());
    command.args(["list", "--json"]);
    let listed: serde_json::Value = serde_json::from_slice(&output(command).await.stdout).unwrap();
    assert_eq!(listed[0]["status"]["state"]["kind"], "stopped", "{listed}");
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unshared_folders_fail_with_the_command_to_fix_them() {
    let (daemon, _project) = TestDaemon::with_account(STEP).await;
    let elsewhere = project_dir();
    let mut command = daemon.cm(elsewhere.path());
    command.args(["shell", "Test", "--", "true"]);
    let result = output(command).await;
    assert_eq!(result.status.code(), Some(125));
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(stderr.contains("isn't shared with claude1"), "{stderr}");
    assert!(stderr.contains("cm folder add "), "{stderr}");
    assert!(stderr.contains("--account claude1"), "{stderr}");
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_that_would_cover_the_sandboxs_own_is_refused_for_just_that() {
    let (daemon, _project) = TestDaemon::with_account(STEP).await;
    let mut command = daemon.cm(Path::new("/usr/bin"));
    command.args(["shell", "Test", "--", "true"]);
    let result = output(command).await;
    assert_eq!(result.status.code(), Some(125));
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(stderr.contains("“/usr/bin” can't be shared"), "{stderr}");
    assert!(stderr.contains("the sandbox's own /usr"), "{stderr}");
    assert!(!stderr.contains("Claude Manager's own"), "{stderr}");
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_of_claude_managers_own_is_refused_as_that() {
    let (daemon, _project) = TestDaemon::with_account(STEP).await;
    let mut command = daemon.cm(daemon.paths.data_dir());
    command.args(["claude", "Test", "--", "hi"]);
    let result = output(command).await;
    assert_eq!(result.status.code(), Some(125));
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(stderr.contains("can't be shared"), "{stderr}");
    assert!(stderr.contains("Claude Manager's own"), "{stderr}");
    assert!(!stderr.contains("the sandbox's own"), "{stderr}");
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[cfg_attr(
    target_os = "linux",
    ignore = "macOS only: Linux homes lie in an account's own /home"
)]
async fn the_home_folder_is_like_any_other_folder() {
    let (daemon, _project) = TestDaemon::with_account(STEP).await;
    let mut command = daemon.cm(&std::env::home_dir().unwrap());
    command.args(["shell", "Test", "--", "true"]);
    let result = output(command).await;
    assert_eq!(result.status.code(), Some(125));
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(stderr.contains("isn't shared with claude1"), "{stderr}");
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lists_accounts_as_a_table_and_as_json() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let mut command = daemon.cm(project.path());
    command.arg("list");
    let result = output(command).await;
    let table = String::from_utf8_lossy(&result.stdout).into_owned();
    let lines: Vec<&str> = table.lines().collect();
    assert_eq!(
        lines[0],
        "ACCOUNT  COMMAND  STATUS   PROXY  SESSIONS  SIGNED IN AS"
    );
    assert_eq!(lines[1], "Test     claude1  Stopped  fake   0         —");

    let mut command = daemon.cm(project.path());
    command.args(["list", "--json"]);
    let result = output(command).await;
    let views: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(views[0]["instance"]["slot"], 1);
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn manages_proxies_folders_and_settings() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let run = |args: &'static [&'static str]| {
        let mut command = daemon.cm(project.path());
        command.args(args);
        output(command)
    };
    let added = run(&["proxy", "add", "second", "[::1]:1081"]).await;
    assert_eq!(added.status.code(), Some(0), "{added:?}");
    let listed = run(&["proxy", "list"]).await;
    assert!(String::from_utf8_lossy(&listed.stdout).contains("[::1]:1081"));
    let bad = run(&["proxy", "add", "bad", "example.com"]).await;
    assert_eq!(bad.status.code(), Some(125));
    let removed = run(&["proxy", "remove", "second"]).await;
    assert_eq!(removed.status.code(), Some(0));
    let in_use = run(&["proxy", "remove", "fake"]).await;
    assert_eq!(in_use.status.code(), Some(125));
    assert!(String::from_utf8_lossy(&in_use.stderr).contains("still in use"));

    let folders = run(&["folder", "list"]).await;
    assert!(String::from_utf8_lossy(&folders.stdout).contains("claude1"));

    let set = run(&["config", "set", "idle-stop-minutes", "45"]).await;
    assert_eq!(
        String::from_utf8_lossy(&set.stdout),
        "idle-stop-minutes = 45\n"
    );
    let get = run(&["config", "get", "idle-stop-minutes"]).await;
    assert_eq!(String::from_utf8_lossy(&get.stdout), "45\n");
    let unknown = run(&["config", "set", "colour", "red"]).await;
    assert_eq!(unknown.status.code(), Some(125));
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleting_without_a_terminal_needs_the_confirmation_flag() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let mut command = daemon.cm(project.path());
    command.args(["delete", "Test"]);
    let refused = output(command).await;
    assert_eq!(refused.status.code(), Some(125));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("--confirm claude1"));

    let mut command = daemon.cm(project.path());
    command.args(["delete", "Test", "--confirm", "claude1"]);
    let deleted = output(command).await;
    assert_eq!(deleted.status.code(), Some(0), "{deleted:?}");
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_daemon_is_a_manager_error() {
    let dir = tempfile::TempDir::new().unwrap();
    let mut command = assert_cmd::Command::new(cm_binary());
    command
        .env("CM_HOME", dir.path())
        .env("CM_PROFILE", "dev")
        .env("CM_DAEMON_BIN", "/nonexistent/cm-daemon")
        .arg("status");
    let result = output(command).await;
    assert_eq!(result.status.code(), Some(125));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn overlapping_folders_need_consent() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let client = daemon.client().await;
    client
        .call::<method::InstanceCreate>(NewInstance {
            name: "Two".into(),
            proxy_id: None,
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
    let sub = project.path().join("sub");
    std::fs::create_dir(&sub).unwrap();
    let run = |args: Vec<String>| {
        let mut command = daemon.cm(project.path());
        command.args(args);
        output(command)
    };
    let sub_arg = sub.to_str().unwrap().to_owned();

    let covered = run(vec![
        "folder".into(),
        "add".into(),
        sub_arg.clone(),
        "--account".into(),
        "Test".into(),
    ])
    .await;
    assert_eq!(covered.status.code(), Some(0), "{covered:?}");
    assert!(
        String::from_utf8_lossy(&covered.stdout).contains("is already inside the shared folder")
    );

    let refused = run(vec![
        "folder".into(),
        "add".into(),
        sub_arg,
        "--account".into(),
        "Two".into(),
    ])
    .await;
    assert_eq!(refused.status.code(), Some(125));
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(stderr.contains("is inside the shared folder"), "{stderr}");
    assert!(stderr.contains("--account claude2"), "{stderr}");

    let parent = project_dir();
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
    let parent_arg = parent.path().to_str().unwrap().to_owned();
    let needs_flag = run(vec!["folder".into(), "add".into(), parent_arg.clone()]).await;
    assert_eq!(needs_flag.status.code(), Some(125));
    assert!(String::from_utf8_lossy(&needs_flag.stderr).contains("--replace"));
    let replaced = run(vec![
        "folder".into(),
        "add".into(),
        parent_arg,
        "--replace".into(),
    ])
    .await;
    assert_eq!(replaced.status.code(), Some(0), "{replaced:?}");
    assert!(String::from_utf8_lossy(&replaced.stdout).contains("It replaces"));
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lists_components_and_checks_proxies() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let mut command = daemon.cm(project.path());
    command.args(["components", "list"]);
    let listed = output(command).await;
    assert_eq!(listed.status.code(), Some(0), "{listed:?}");
    let table = String::from_utf8_lossy(&listed.stdout).into_owned();
    let lines: Vec<&str> = table.lines().collect();
    assert_eq!(
        lines,
        [
            "COMPONENT           STATUS         VERSION  SIZE",
            "Sandbox base image  Not installed  —        —",
        ],
        "{table}"
    );

    // A port nothing listens on any more.
    let closed = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let mut command = daemon.cm(project.path());
    command.args(["proxy", "add", "closed", &closed.to_string()]);
    assert_eq!(output(command).await.status.code(), Some(0));
    let mut command = daemon.cm(project.path());
    command.args(["proxy", "test", "closed"]);
    let tested = output(command).await;
    assert_eq!(tested.status.code(), Some(125), "{tested:?}");
    let stderr = String::from_utf8_lossy(&tested.stderr);
    assert!(stderr.contains("proxy server “closed”"), "{stderr}");
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn makes_an_account_only_read_a_shared_folder_and_back() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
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
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            has_claude: true,
            has_codex: false,
        })
        .await
        .unwrap();
    let path = project.path().to_str().unwrap().to_owned();
    let run = |args: Vec<&str>| {
        let mut command = daemon.cm(project.path());
        command.args(args);
        output(command)
    };
    let shared = run(vec!["folder", "add", &path, "--account", "Two"]).await;
    assert_eq!(shared.status.code(), Some(0), "{shared:?}");
    let read_only_of = |listed: &std::process::Output| {
        let stdout = String::from_utf8_lossy(&listed.stdout).into_owned();
        assert!(stdout.contains("READ-ONLY"), "{stdout}");
        let row = stdout
            .lines()
            .find(|line| line.contains("claude1, claude2"))
            .unwrap_or_else(|| panic!("{stdout}"))
            .to_owned();
        row.split("claude1, claude2")
            .nth(1)
            .unwrap()
            .trim()
            .to_owned()
    };
    // Both accounts it is shared with may change it.
    assert!(read_only_of(&run(vec!["folder", "list"]).await).starts_with('—'));

    let reading = run(vec!["folder", "read-only", &path, "claude2"]).await;
    assert_eq!(reading.status.code(), Some(0), "{reading:?}");
    assert!(String::from_utf8_lossy(&reading.stdout).starts_with("claude2 now only reads"));
    assert!(read_only_of(&run(vec!["folder", "list"]).await).starts_with("claude2"));

    let writing = run(vec!["folder", "read-only", &path, "claude2", "--off"]).await;
    assert_eq!(writing.status.code(), Some(0), "{writing:?}");
    assert!(String::from_utf8_lossy(&writing.stdout).starts_with("claude2 can change"));
    assert!(read_only_of(&run(vec!["folder", "list"]).await).starts_with('—'));

    let no_account = run(vec!["folder", "read-only", &path]).await;
    assert_ne!(no_account.status.code(), Some(0));
    let removed = run(vec!["folder", "writer", &path, "claude2"]).await;
    assert_ne!(
        removed.status.code(),
        Some(0),
        "the one-writer command is gone"
    );
    let elsewhere = project_dir();
    let unknown = run(vec![
        "folder",
        "read-only",
        elsewhere.path().to_str().unwrap(),
        "claude1",
    ])
    .await;
    assert_eq!(unknown.status.code(), Some(125), "{unknown:?}");
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn launch_options_reach_new_claude_sessions_but_not_other_invocations() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let run = |args: &'static [&'static str]| {
        let mut command = daemon.cm(project.path());
        command.args(args);
        output(command)
    };
    let edited = run(&[
        "edit",
        "Test",
        "--launch-option",
        "chrome=on",
        "--launch-option",
        "skip-permissions=on",
    ])
    .await;
    assert_eq!(edited.status.code(), Some(0), "{edited:?}");
    assert!(String::from_utf8_lossy(&edited.stdout).contains("opened from now on"));
    let listed = run(&["list", "--json"]).await;
    let views: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert_eq!(
        views[0]["instance"]["claudeOptions"],
        serde_json::json!(["chrome", "fullscreen", "skip-permissions"]),
        "with the fullscreen interface every new account has"
    );

    let links = tempfile::TempDir::new().unwrap();
    let shortcut = links.path().join("claude1");
    symlink(cm_binary(), &shortcut).unwrap();
    let claude = |args: &'static [&'static str]| {
        let mut command = assert_cmd::Command::new(&shortcut);
        command
            .current_dir(project.path())
            .envs(daemon.env())
            .args(args);
        output(command)
    };
    let session = claude(&["-p", "say hi"]).await;
    assert_eq!(
        String::from_utf8_lossy(&session.stdout),
        "fake claude --chrome --dangerously-skip-permissions \
         --settings={\"skipDangerousModePermissionPrompt\":true} -p say hi\n"
    );
    let chosen = claude(&["--no-chrome", "--permission-mode", "plan", "-p", "hi"]).await;
    assert_eq!(
        String::from_utf8_lossy(&chosen.stdout),
        "fake claude --no-chrome --permission-mode plan -p hi\n"
    );
    for (args, expected) in [
        (&["--version"][..], "fake claude --version\n"),
        (&["mcp", "list"], "fake claude mcp list\n"),
    ] {
        let other = claude(args).await;
        assert_eq!(String::from_utf8_lossy(&other.stdout), expected);
    }

    let off = run(&["edit", "Test", "--launch-option", "skip-permissions=off"]).await;
    assert_eq!(off.status.code(), Some(0), "{off:?}");
    let session = claude(&["-p", "again"]).await;
    assert_eq!(
        String::from_utf8_lossy(&session.stdout),
        "fake claude --chrome -p again\n"
    );

    let unknown = run(&["edit", "Test", "--launch-option", "turbo=on"]).await;
    assert_eq!(unknown.status.code(), Some(125));
    let stderr = String::from_utf8_lossy(&unknown.stderr);
    assert!(stderr.contains("turbo"), "{stderr}");
    assert!(stderr.contains("chrome (--chrome)"), "{stderr}");
    assert!(
        stderr.contains("code-mode (CLAUDE_CODE_EXPERIMENTAL_CODE_MODE=1)"),
        "{stderr}"
    );
    let invalid = run(&["edit", "Test", "--launch-option", "chrome"]).await;
    assert_eq!(invalid.status.code(), Some(125));
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn code_mode_reaches_interactive_claude_sessions_as_a_variable() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let run = |args: &'static [&'static str]| {
        let mut command = daemon.cm(project.path());
        command.args(args);
        output(command)
    };
    let edited = run(&["edit", "Test", "--launch-option", "code_mode=on"]).await;
    assert_eq!(edited.status.code(), Some(0), "{edited:?}");
    let listed = run(&["list", "--json"]).await;
    let views: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert_eq!(
        views[0]["instance"]["claudeOptions"],
        serde_json::json!(["code-mode", "fullscreen"])
    );

    let links = tempfile::TempDir::new().unwrap();
    let shortcut = links.path().join("claude1");
    symlink(cm_binary(), &shortcut).unwrap();
    let claude = |args: &'static [&'static str]| {
        let mut command = assert_cmd::Command::new(&shortcut);
        command
            .current_dir(project.path())
            .envs(daemon.env())
            .args(args);
        output(command)
    };
    let session = claude(&["fix it"]).await;
    assert_eq!(
        String::from_utf8_lossy(&session.stdout),
        "CLAUDE_CODE_EXPERIMENTAL_CODE_MODE=1 fake claude fix it\n"
    );
    for (args, expected) in [
        (&["-p", "say hi"][..], "fake claude -p say hi\n"),
        (&["--version"], "fake claude --version\n"),
        (&["mcp", "list"], "fake claude mcp list\n"),
    ] {
        let other = claude(args).await;
        assert_eq!(String::from_utf8_lossy(&other.stdout), expected, "{args:?}");
    }

    let off = run(&["edit", "Test", "--launch-option", "code-mode=off"]).await;
    assert_eq!(off.status.code(), Some(0), "{off:?}");
    let session = claude(&["again"]).await;
    assert_eq!(
        String::from_utf8_lossy(&session.stdout),
        "fake claude again\n"
    );
    daemon.stop().await;
}
