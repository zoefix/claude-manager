//! Accounts as real account runtimes (cm-instance) on a fake hypervisor with an in-process SSH
//! guest: boot phases, setup, sessions, live folder sharing, crashes, idling, deletion, and
//! shutdown, all through the daemon's protocol.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::atomic::Ordering;
use std::time::Duration;

use cm_client::{Client, SessionEvent, attach};
use cm_model::InstanceId;
use cm_proto::method;
use cm_proto::{
    AddFolder, AttachParams, BootPhase, DeleteInstance, ErrorCode, Event, ExitStatus, FolderTarget,
    InstancePatch, InstanceState, NoticeCode, PreferencesPatch, Program, ProxyHealth, SetupState,
    StartInstance, StopInstance, TerminalEnv, TtyRequest, UpdateInstance,
};
use common::real::{RealDaemon, until};
use common::{canonical, create_instance, next_event, project_dir};

fn start(wait: bool) -> StartInstance {
    StartInstance {
        instance: "Work".into(),
        wait,
    }
}

async fn session_output(
    daemon: &RealDaemon,
    program: Program,
    cwd: &std::path::Path,
    tty: bool,
) -> (Vec<u8>, ExitStatus, Vec<BootPhase>) {
    let params = AttachParams {
        instance: "Work".into(),
        program,
        cwd: cwd.to_str().unwrap().into(),
        tty: tty.then(|| TtyRequest {
            cols: 80,
            rows: 24,
            term: String::new(),
        }),
        env: TerminalEnv::default(),
        origin: "test".into(),
        clipboard: false,
        sub_session: false,
    };
    let mut session = attach(&daemon.daemon.options(), params).await.unwrap();
    let (mut output, mut phases) = (Vec::new(), Vec::new());
    loop {
        match tokio::time::timeout(common::WAIT, session.next_event())
            .await
            .unwrap()
            .unwrap()
        {
            SessionEvent::Progress(phase) => phases.push(phase),
            SessionEvent::Stdout(bytes) | SessionEvent::Stderr(bytes) => {
                output.extend_from_slice(&bytes)
            }
            SessionEvent::Exit(status) => return (output, status, phases),
            SessionEvent::Failed(error) => panic!("the session failed: {error:?}"),
            SessionEvent::Clipboard(_) => panic!("this client takes no copies"),
            SessionEvent::ImagePasted { .. } => panic!("this client sent no image"),
            SessionEvent::Ready | SessionEvent::Notice(_) => {}
        }
    }
}

#[tokio::test]
async fn starts_through_the_boot_phases_then_sets_up_claude_code() {
    let daemon = RealDaemon::start().await;
    let client = daemon.client().await;
    let proxy = daemon.proxy(&client, "local").await;
    let view = create_instance(&client, "Work", Some(proxy)).await;
    let id = view.instance.id;
    let mut events = client.subscribe(None).await.unwrap();

    let status = client
        .call::<method::InstanceStart>(start(true))
        .await
        .unwrap();
    assert_eq!(status.state, InstanceState::Running);
    let mut phases = Vec::new();
    loop {
        let event = next_event(&mut events, |event| event.instance() == Some(id)).await;
        if let Event::InstanceStatus(change) = event {
            match change.status.state {
                InstanceState::Starting { phase } if phases.last() != Some(&phase) => {
                    phases.push(phase);
                }
                InstanceState::Running => break,
                _ => {}
            }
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
    next_event(&mut events, |event| {
        matches!(event, Event::InstanceStatus(change)
            if change.instance == id && change.status.setup == Some(SetupState::Done))
    })
    .await;
    let health = client
        .call::<method::InstanceGet>(cm_proto::InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap()
        .status
        .proxy_health;
    assert_eq!(health, Some(ProxyHealth::Healthy));
    // The startup probe went through the account's proxy.
    assert!(
        daemon
            .socks
            .connects()
            .iter()
            .any(|connect| connect.port == 53)
    );
    let vm = daemon.last_vm();
    assert_eq!(
        *vm.gateway_answered_before_start.lock().unwrap(),
        Some(true)
    );
    daemon.stop().await;
}

#[tokio::test]
async fn an_account_without_a_proxy_does_not_start() {
    let daemon = RealDaemon::start().await;
    let client = daemon.client().await;
    create_instance(&client, "Work", None).await;
    let error = client
        .call::<method::InstanceStart>(start(true))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::ProxyNotSet);
    assert_eq!(daemon.hypervisor.launches(), 0);
    daemon.stop().await;
}

#[tokio::test]
async fn a_proxy_that_rejects_the_credentials_fails_the_start() {
    let daemon = RealDaemon::start().await;
    let client = daemon.client().await;
    let picky = cm_instance::testing::MockSocks::with_credentials("user", "right").await;
    let proxy = client
        .call::<method::ProxyCreate>(cm_proto::NewProxy {
            name: "picky".into(),
            host: "127.0.0.1".into(),
            port: picky.address().port(),
            link: None,
            credentials: Some(cm_model::ProxyCredentials {
                username: "user".into(),
                password: "wrong".into(),
            }),
            front: None,
        })
        .await
        .unwrap();
    create_instance(&client, "Work", Some(proxy.id)).await;
    let error = client
        .call::<method::InstanceStart>(start(true))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::ProxyAuthFailed);
    assert_eq!(error.param("proxy"), Some("picky"));
    assert_eq!(picky.auth_failures(), 1);
    assert_eq!(daemon.hypervisor.launches(), 0);
    daemon.stop().await;
}

#[tokio::test]
async fn sessions_run_in_linux_at_the_same_path() {
    let daemon = RealDaemon::start().await;
    let client = daemon.client().await;
    let proxy = daemon.proxy(&client, "local").await;
    let view = create_instance(&client, "Work", Some(proxy)).await;
    let project = project_dir();
    common::share(&client, project.path(), view.instance.id).await;

    // The account starts on demand; `claude` waits for its setup.
    let (output, status, phases) = session_output(
        &daemon,
        Program::Claude {
            args: vec!["--version".into()],
        },
        project.path(),
        true,
    )
    .await;
    assert_eq!(without_tools(&output), "claude --version\n");
    assert_eq!(status, ExitStatus::Code(0));
    assert!(phases.contains(&BootPhase::StartingLinux), "{phases:?}");

    let (output, status, _) = session_output(
        &daemon,
        Program::Shell {
            argv: Some(vec!["echo".into(), "hello".into()]),
        },
        project.path(),
        false,
    )
    .await;
    assert_eq!(output, b"hello");
    assert_eq!(status, ExitStatus::Code(0));
    let (_, status, _) = session_output(
        &daemon,
        Program::Shell {
            argv: Some(vec!["fail".into(), "7".into()]),
        },
        project.path(),
        false,
    )
    .await;
    assert_eq!(status, ExitStatus::Code(7));

    let vm = daemon.last_vm();
    let commands = vm.os.lock().unwrap().commands.clone();
    let cwd = cm_guest_quote(&canonical(project.path()));
    assert!(
        commands.iter().any(|command| command.contains(&cwd)),
        "{commands:?}"
    );
    daemon.stop().await;
}

fn cm_guest_quote(path: &std::path::Path) -> String {
    format!("'{}'", path.to_str().unwrap().replace('\'', "'\\''"))
}

/// What the fake guest's `claude` printed, without what any `claude` is given first: the tools
/// it may use unasked, and the file Linux wrote its MCP servers to.
fn without_tools(output: &[u8]) -> String {
    let text = String::from_utf8_lossy(output);
    let words: Vec<&str> = text.splitn(4, ' ').collect();
    let [claude, allowed, config, rest] = words[..] else {
        panic!("no tools: {text}");
    };
    assert!(allowed.starts_with("--allowedTools=mcp__"), "{text}");
    assert!(config.starts_with("--mcp-config=/home/"), "{text}");
    format!("{claude} {rest}")
}

/// What the fake guest's `claude` printed for its `--settings`: the JSON that follows it.
fn printed_settings(output: &[u8]) -> serde_json::Value {
    let text = String::from_utf8_lossy(output);
    let at = text.find("--settings").expect("a --settings") + "--settings".len();
    let rest = text[at..].trim_start_matches(['=', ' ']);
    serde_json::Deserializer::from_str(rest)
        .into_iter::<serde_json::Value>()
        .next()
        .unwrap()
        .unwrap()
}

/// The command line of the last session that ran `claude`.
fn last_claude_command(daemon: &RealDaemon) -> String {
    let vm = daemon.last_vm();
    let os = vm.os.lock().unwrap();
    os.commands
        .iter()
        .rev()
        .find(|command| {
            command.contains("'/usr/local/libexec/cm/session'") && command.contains("'claude'")
        })
        .cloned()
        .unwrap()
}

const SHELL_PREFIX: &str = "'CLAUDE_CODE_SHELL_PREFIX=/usr/local/libexec/cm/claude-shell'";
const GUARD: &str = "/usr/bin/python3 -IS /usr/local/libexec/cm/build-guard";

#[tokio::test]
async fn claude_sessions_bring_the_build_guard_once_linux_has_it_in_place() {
    let (daemon, _, ids) = RealDaemon::with_ready_accounts(&["Work"]).await;
    let client = daemon.client().await;
    let project = project_dir();
    common::share(&client, project.path(), ids[0]).await;
    // As a chat tab starts it: with settings of its own.
    let chat = || Program::Claude {
        args: vec![
            "--settings".into(),
            r#"{"env":{"CM_RENDEZVOUS":"/home/u/.cache/cm/s-1.json"}}"#.into(),
            "--resume".into(),
            "s".into(),
        ],
    };

    // This boot cannot put the guard in place, so its sessions go without it.
    daemon.hypervisor.os.lock().unwrap().build_install_failures = 1;
    let (output, status, _) = session_output(&daemon, chat(), project.path(), true).await;
    assert_eq!(status, ExitStatus::Code(0));
    // Reading attached files is allowed all the same.
    let attachments = serde_json::json!({"allow": ["Read(~/.cache/cm/attachments/**)"]});
    assert_eq!(
        printed_settings(&output),
        serde_json::json!({
            "env": {"CM_RENDEZVOUS": "/home/u/.cache/cm/s-1.json"},
            "permissions": attachments,
        })
    );
    assert!(!last_claude_command(&daemon).contains("CLAUDE_CODE_SHELL_PREFIX"));
    client
        .call::<method::InstanceStop>(StopInstance {
            instance: "Work".into(),
            force: false,
        })
        .await
        .unwrap();

    let (output, status, _) = session_output(&daemon, chat(), project.path(), true).await;
    assert_eq!(status, ExitStatus::Code(0));
    let text = String::from_utf8_lossy(&output);
    assert_eq!(text.matches("--settings").count(), 1, "{text}");
    assert!(text.ends_with(" --resume s\n"), "{text}");
    let settings = printed_settings(&output);
    assert_eq!(
        settings["env"]["CM_RENDEZVOUS"],
        "/home/u/.cache/cm/s-1.json"
    );
    assert_eq!(
        settings["env"]["CLAUDE_CODE_SHELL_PREFIX"],
        "/usr/local/libexec/cm/claude-shell"
    );
    assert_eq!(settings["hooks"]["PreToolUse"][0]["matcher"], "Bash");
    assert_eq!(
        settings["hooks"]["PreToolUse"][0]["hooks"][0]["command"],
        format!("{GUARD} bash")
    );
    assert_eq!(settings["permissions"], attachments);
    assert!(last_claude_command(&daemon).contains(SHELL_PREFIX));
    let place = daemon.hypervisor.os.lock().unwrap().build_place.clone();
    assert_eq!(place.as_deref(), Some("host"));

    // A terminal tab's `claude`, and one that prints a single answer.
    for args in [Vec::new(), vec!["-p".to_owned(), "hi".to_owned()]] {
        let (output, _, _) =
            session_output(&daemon, Program::Claude { args }, project.path(), false).await;
        assert_eq!(
            printed_settings(&output)["hooks"]["SessionStart"][0]["hooks"][0]["command"],
            format!("{GUARD} session")
        );
        assert!(last_claude_command(&daemon).contains(SHELL_PREFIX));
    }

    // Not a session, and a `claude` typed into a shell: as they were.
    let version = Program::Claude {
        args: vec!["--version".into()],
    };
    let (output, _, _) = session_output(&daemon, version, project.path(), false).await;
    assert_eq!(without_tools(&output), "claude --version\n");
    assert!(!last_claude_command(&daemon).contains("CLAUDE_CODE_SHELL_PREFIX"));
    let typed = Program::Shell {
        argv: Some(vec!["claude".into(), "-c".into()]),
    };
    let (output, _, _) = session_output(&daemon, typed, project.path(), false).await;
    assert_eq!(String::from_utf8_lossy(&output), "claude -c\n");
    assert!(!last_claude_command(&daemon).contains("CLAUDE_CODE_SHELL_PREFIX"));
    daemon.stop().await;
}

#[tokio::test]
async fn shared_folders_reach_a_running_account_at_once() {
    let daemon = RealDaemon::start().await;
    let client = daemon.client().await;
    let proxy = daemon.proxy(&client, "local").await;
    let view = create_instance(&client, "Work", Some(proxy)).await;
    // As the App makes every account: its conversations are kept in step with this computer.
    client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: view.instance.id,
            patch: InstancePatch {
                sync_host_sessions: Some(true),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
    client
        .call::<method::InstanceStart>(start(true))
        .await
        .unwrap();
    let vm = daemon.last_vm();
    let shared_paths = || -> Vec<std::path::PathBuf> {
        let sets = vm.share_sets.lock().unwrap();
        sets.last()
            .unwrap()
            .0
            .values()
            .map(|dir| dir.host_path.clone())
            .collect()
    };

    let project = project_dir();
    let folder = client
        .call::<method::FolderAdd>(AddFolder {
            path: project.path().to_str().unwrap().into(),
            instances: vec![view.instance.id.to_string()],
            replace: false,
        })
        .await
        .unwrap();
    // Applied before the request answered.
    assert!(shared_paths().contains(&canonical(project.path())));

    client
        .call::<method::FolderRemove>(FolderTarget { id: folder.id })
        .await
        .unwrap();
    assert!(!shared_paths().contains(&canonical(project.path())));
    // The conversations stay shared.
    let keys: Vec<String> = vm
        .share_sets
        .lock()
        .unwrap()
        .last()
        .unwrap()
        .0
        .keys()
        .map(|key| key.as_str().to_owned())
        .collect();
    assert_eq!(keys, ["conversations"]);
    daemon.stop().await;
}

#[tokio::test]
async fn a_crash_fails_the_account_which_can_start_again() {
    let daemon = RealDaemon::start().await;
    let client = daemon.client().await;
    let proxy = daemon.proxy(&client, "local").await;
    let view = create_instance(&client, "Work", Some(proxy)).await;
    let id = view.instance.id;
    client
        .call::<method::InstanceStart>(start(true))
        .await
        .unwrap();
    let mut events = client.subscribe(None).await.unwrap();
    daemon.last_vm().crash("QEMU gave up");
    let event = next_event(&mut events, |event| {
        common::is_state(event, id, |state| {
            matches!(state, InstanceState::Failed { .. })
        })
    })
    .await;
    let Event::InstanceStatus(change) = event else {
        unreachable!()
    };
    let InstanceState::Failed { error } = change.status.state else {
        unreachable!()
    };
    assert_eq!(error.code, ErrorCode::VmCrashed);
    assert_eq!(change.status.last_error.unwrap().code, ErrorCode::VmCrashed);

    let status = client
        .call::<method::InstanceStart>(start(true))
        .await
        .unwrap();
    assert_eq!(status.state, InstanceState::Running);
    // The disk initializer's before the first start, then one for each start.
    assert_eq!(daemon.hypervisor.launches(), 3);
    daemon.stop().await;
}

#[tokio::test]
async fn idle_accounts_stop_through_their_runtime() {
    let daemon = RealDaemon::start().await;
    let client = daemon.client().await;
    let proxy = daemon.proxy(&client, "local").await;
    let view = create_instance(&client, "Work", Some(proxy)).await;
    let id = view.instance.id;
    let mut events = client.subscribe(None).await.unwrap();
    client
        .call::<method::InstanceStart>(start(true))
        .await
        .unwrap();
    // One "minute" lasts 100 ms in these tests; setup has to finish first.
    client
        .call::<method::PrefsUpdate>(PreferencesPatch {
            idle_stop_minutes: Some(1),
            ..PreferencesPatch::default()
        })
        .await
        .unwrap();
    next_event(&mut events, |event| {
        matches!(event, Event::Notice(notice)
            if notice.code == NoticeCode::IdleStopped && notice.instance == Some(id))
    })
    .await;
    let status = client
        .call::<method::InstanceGet>(cm_proto::InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap()
        .status;
    assert_eq!(status.state, InstanceState::Stopped);
    let vm = daemon.last_vm();
    assert_eq!(
        vm.os.lock().unwrap().count("systemctl --no-block poweroff"),
        1
    );
    daemon.stop().await;
}

#[tokio::test]
async fn stopping_and_deleting_remove_the_vm_and_its_files() {
    let daemon = RealDaemon::start().await;
    let client = daemon.client().await;
    let proxy = daemon.proxy(&client, "local").await;
    let view = create_instance(&client, "Work", Some(proxy)).await;
    client
        .call::<method::InstanceStart>(start(true))
        .await
        .unwrap();
    let folder = daemon.daemon.paths.instance_dir(view.instance.id);
    assert!(folder.join("vm/disk.img").exists());
    let stopped = client
        .call::<method::InstanceStop>(StopInstance {
            instance: "Work".into(),
            force: false,
        })
        .await
        .unwrap();
    assert_eq!(stopped.state, InstanceState::Stopped);
    let vm = daemon.last_vm();
    assert!(vm.is_stopped());
    assert!(vm.killed.load(Ordering::SeqCst));

    client
        .call::<method::InstanceStart>(start(true))
        .await
        .unwrap();
    client
        .call::<method::InstanceDelete>(DeleteInstance {
            id: view.instance.id,
            confirm: "claude1".into(),
            delete_proxy: false,
        })
        .await
        .unwrap();
    assert!(daemon.last_vm().is_stopped());
    assert!(!folder.exists());
    daemon.stop().await;
}

#[tokio::test]
async fn shutting_down_stops_running_accounts_gracefully() {
    let daemon = RealDaemon::start().await;
    let client = daemon.client().await;
    let proxy = daemon.proxy(&client, "local").await;
    create_instance(&client, "Work", Some(proxy)).await;
    create_instance(&client, "Home", Some(proxy)).await;
    for name in ["Work", "Home"] {
        client
            .call::<method::InstanceStart>(StartInstance {
                instance: name.into(),
                wait: true,
            })
            .await
            .unwrap();
    }
    let launched = daemon.hypervisor.vms.lock().unwrap().clone();
    // The disk initializers ended before their accounts started.
    let vms: Vec<_> = launched.iter().filter(|vm| !vm.is_stopped()).collect();
    assert_eq!((launched.len(), vms.len()), (4, 2));
    drop(client);
    let RealDaemon {
        daemon, hypervisor, ..
    } = daemon;
    daemon.stop().await;
    for vm in &vms {
        assert!(vm.is_stopped());
    }
    // The fake disk is shared by both VMs: each powered off from inside Linux once.
    assert_eq!(
        hypervisor
            .os
            .lock()
            .unwrap()
            .count("systemctl --no-block poweroff"),
        2
    );
}

#[tokio::test]
async fn a_larger_disk_needs_a_restart_and_then_grows() {
    let daemon = RealDaemon::start().await;
    let client = daemon.client().await;
    let proxy = daemon.proxy(&client, "local").await;
    let view = create_instance(&client, "Work", Some(proxy)).await;
    client
        .call::<method::InstanceStart>(start(true))
        .await
        .unwrap();
    let disk = daemon
        .daemon
        .paths
        .instance_dir(view.instance.id)
        .join("vm/disk.img");
    let before = std::fs::metadata(&disk).unwrap().len();
    client
        .call::<method::InstanceUpdate>(cm_proto::UpdateInstance {
            id: view.instance.id,
            patch: cm_proto::InstancePatch {
                resources: cm_proto::ResourcesPatch {
                    disk_gib: Some(64),
                    ..cm_proto::ResourcesPatch::default()
                },
                ..cm_proto::InstancePatch::default()
            },
        })
        .await
        .unwrap();
    common::eventually(|| async {
        client
            .call::<method::InstanceGet>(cm_proto::InstanceTarget {
                instance: "Work".into(),
            })
            .await
            .unwrap()
            .status
            .pending_restart
    })
    .await;
    client
        .call::<method::InstanceRestart>(start(true))
        .await
        .unwrap();
    until(|| std::fs::metadata(&disk).unwrap().len() > before).await;
    assert_eq!(std::fs::metadata(&disk).unwrap().len(), 64 << 30);
    daemon.stop().await;
}

/// Changes the account's memory once the VM of the start under way was launched with the old.
async fn change_memory_too_late(daemon: &RealDaemon, client: &Client, id: InstanceId) {
    client
        .call::<method::InstanceStart>(start(false))
        .await
        .unwrap();
    until(|| daemon.hypervisor.launches() == 1).await;
    let patch = InstancePatch {
        resources: cm_proto::ResourcesPatch {
            memory_mib: Some(6144),
            ..cm_proto::ResourcesPatch::default()
        },
        ..InstancePatch::default()
    };
    let changed = client
        .call::<method::InstanceUpdate>(UpdateInstance { id, patch })
        .await
        .unwrap();
    assert!(changed.status.pending_restart);
}

#[tokio::test]
async fn memory_changed_too_late_for_a_start_waits_for_the_next() {
    let (daemon, client, id) = RealDaemon::with_ready_fixture_account("Work", None).await;
    let behavior = |delay| daemon.hypervisor.behavior.lock().unwrap().ssh_delay = delay;
    behavior(Duration::from_secs(1));
    change_memory_too_late(&daemon, &client, id).await;
    let status = client
        .call::<method::InstanceStart>(start(true))
        .await
        .unwrap();
    assert_eq!(status.state, InstanceState::Running);
    assert!(status.pending_restart);

    behavior(Duration::ZERO);
    let status = client
        .call::<method::InstanceRestart>(start(true))
        .await
        .unwrap();
    assert!(!status.pending_restart);
    daemon.stop().await;
}

#[tokio::test]
async fn a_start_that_failed_leaves_nothing_to_restart() {
    let (daemon, client, id) = RealDaemon::with_ready_fixture_account("Work", None).await;
    daemon.hypervisor.behavior.lock().unwrap().ssh_never = true;
    change_memory_too_late(&daemon, &client, id).await;
    let mut events = client.subscribe(None).await.unwrap();
    daemon.last_vm().crash("QEMU gave up");
    let failed = next_event(&mut events, |event| {
        common::is_state(event, id, |state| {
            matches!(state, InstanceState::Failed { .. })
        })
    })
    .await;
    assert!(matches!(failed, Event::InstanceStatus(change) if !change.status.pending_restart));
    daemon.stop().await;
}

#[tokio::test]
async fn every_account_gets_a_shared_folder_writable_and_read_only_applies_at_once() {
    let daemon = RealDaemon::start().await;
    let client = daemon.client().await;
    let proxy = daemon.proxy(&client, "local").await;
    let work = create_instance(&client, "Work", Some(proxy)).await;
    let home = create_instance(&client, "Home", Some(proxy)).await;
    client
        .call::<method::InstanceStart>(start(true))
        .await
        .unwrap();
    let vm = daemon.last_vm();
    let project = project_dir();
    let shared = canonical(project.path());
    let is_read_only = || -> Option<bool> {
        let sets = vm.share_sets.lock().unwrap();
        sets.last()
            .unwrap()
            .0
            .values()
            .find(|dir| dir.host_path == shared)
            .map(|dir| dir.read_only)
    };

    // Shared with both: Work (the running account) may change it.
    let folder = client
        .call::<method::FolderAdd>(AddFolder {
            path: project.path().to_str().unwrap().into(),
            instances: vec!["Home".into(), "Work".into()],
            replace: false,
        })
        .await
        .unwrap();
    assert!(folder.read_only.is_empty());
    assert_eq!(is_read_only(), Some(false));

    let folder = client
        .call::<method::FolderSetReadOnly>(cm_proto::SetFolderReadOnly {
            id: folder.id,
            instance: work.instance.id,
            read_only: true,
        })
        .await
        .unwrap();
    assert_eq!(folder.read_only, vec![work.instance.id]);
    assert_eq!(is_read_only(), Some(true), "applied before the answer");

    // Home only reading too changes nothing for Work.
    client
        .call::<method::FolderSetReadOnly>(cm_proto::SetFolderReadOnly {
            id: folder.id,
            instance: home.instance.id,
            read_only: true,
        })
        .await
        .unwrap();
    assert_eq!(is_read_only(), Some(true));
    client
        .call::<method::FolderSetReadOnly>(cm_proto::SetFolderReadOnly {
            id: folder.id,
            instance: work.instance.id,
            read_only: false,
        })
        .await
        .unwrap();
    assert_eq!(is_read_only(), Some(false));
    daemon.stop().await;
}

#[tokio::test]
async fn time_zone_and_locale_reach_running_linux_at_once() {
    let daemon = RealDaemon::start().await;
    let client = daemon.client().await;
    let proxy = daemon.proxy(&client, "local").await;
    let view = create_instance(&client, "Work", Some(proxy)).await;
    client
        .call::<method::InstanceStart>(start(true))
        .await
        .unwrap();
    let vm = daemon.last_vm();
    let update = |timezone: &str, locale: &str| cm_proto::UpdateInstance {
        id: view.instance.id,
        patch: cm_proto::InstancePatch {
            timezone: Some(timezone.into()),
            locale: Some(locale.into()),
            ..cm_proto::InstancePatch::default()
        },
    };
    let updated = client
        .call::<method::InstanceUpdate>(update("Europe/Paris", "fr_FR.UTF-8"))
        .await
        .unwrap();
    assert!(
        !updated.status.pending_restart,
        "nothing waits for a restart"
    );
    assert_eq!(
        vm.os.lock().unwrap().environment,
        Some(("Europe/Paris".to_owned(), "fr_FR.UTF-8".to_owned()))
    );

    // The app's list has some time zones by old names, which only the account keeps.
    let updated = client
        .call::<method::InstanceUpdate>(update("Asia/Calcutta", "fr_FR.UTF-8"))
        .await
        .unwrap();
    assert_eq!(
        updated.instance.environment.timezone.as_str(),
        "Asia/Calcutta"
    );
    assert_eq!(
        vm.os.lock().unwrap().environment,
        Some(("Asia/Kolkata".to_owned(), "fr_FR.UTF-8".to_owned()))
    );

    // Linux doesn't know this locale: the update fails and nothing is saved.
    let scripts = || vm.os.lock().unwrap().count("timedatectl set-timezone");
    let before = scripts();
    vm.os.lock().unwrap().environment_exit = 4;
    let error = client
        .call::<method::InstanceUpdate>(update("Europe/Paris", "tlh_QO.UTF-8"))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidLocale);
    assert_eq!(error.param("locale"), Some("tlh_QO.UTF-8"));
    assert_eq!(
        scripts(),
        before + 2,
        "asked Linux, then put the old one back"
    );
    let stored = client
        .call::<method::InstanceGet>(cm_proto::InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap();
    assert_eq!(stored.instance.environment.locale.as_str(), "fr_FR.UTF-8");
    daemon.stop().await;
}
