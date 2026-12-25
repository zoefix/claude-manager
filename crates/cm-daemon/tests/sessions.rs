//! Shared folders and terminal sessions with the simulated runtime, whose sessions run as
//! processes on this Mac.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::Path;
use std::time::Duration;

use bytes::Bytes;
use cm_client::{Session, SessionEvent, attach};
use cm_daemon::Timing;
use cm_proto::method;
use cm_proto::{
    AttachParams, CheckFolder, ErrorCode, Event, ExitStatus, FolderState, FolderTarget,
    InstanceState, InstanceTarget, NoticeCode, PreferencesPatch, Program, Signal, StartInstance,
    TerminalEnv, TtyRequest,
};
use common::{
    TestDaemon, canonical, eventually, fast_timing, next_event, project_dir, ready_instance, share,
};

fn shell(path: &Path, argv: &[&str]) -> AttachParams {
    AttachParams {
        instance: "claude1".into(),
        program: Program::Shell {
            argv: Some(argv.iter().map(|arg| (*arg).to_owned()).collect()),
        },
        cwd: path.to_str().unwrap().into(),
        tty: None,
        env: TerminalEnv::default(),
        origin: "test".into(),
        clipboard: false,
        sub_session: false,
    }
}

/// Collected output and exit status of a session.
#[derive(Default)]
struct Outcome {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    phases: usize,
    exit: Option<ExitStatus>,
}

async fn finish(mut session: Session) -> Outcome {
    let mut outcome = Outcome::default();
    tokio::time::timeout(common::WAIT, async {
        while let Some(event) = session.next_event().await {
            match event {
                SessionEvent::Progress(_) => outcome.phases += 1,
                SessionEvent::Stdout(bytes) => outcome.stdout.extend_from_slice(&bytes),
                SessionEvent::Stderr(bytes) => outcome.stderr.extend_from_slice(&bytes),
                SessionEvent::Exit(status) => outcome.exit = Some(status),
                SessionEvent::Failed(error) => panic!("session failed: {error:?}"),
                SessionEvent::Clipboard(_) => panic!("this client takes no copies"),
                SessionEvent::ImagePasted { .. } => panic!("this client sent no image"),
                SessionEvent::Ready | SessionEvent::Notice(_) => {}
            }
        }
    })
    .await
    .expect("the session ends in time");
    outcome
}

#[tokio::test]
async fn sessions_start_the_account_and_pass_exit_codes_through() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = ready_instance(&client, "Work").await.instance.id;
    let project = project_dir();
    share(&client, project.path(), id).await;

    let outcome = finish(
        attach(
            &daemon.options(),
            shell(project.path(), &["sh", "-c", "exit 7"]),
        )
        .await
        .unwrap(),
    )
    .await;
    assert!(outcome.phases > 0, "boot progress is reported");
    assert_eq!(outcome.exit, Some(ExitStatus::Code(7)));

    let outcome = finish(
        attach(
            &daemon.options(),
            shell(project.path(), &["sh", "-c", "exit 0"]),
        )
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(outcome.phases, 0, "the account is already running");
    assert_eq!(outcome.exit, Some(ExitStatus::Code(0)));

    let outcome = finish(
        attach(
            &daemon.options(),
            shell(project.path(), &["no-such-command-cm"]),
        )
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(outcome.exit, Some(ExitStatus::Code(127)));
    assert!(String::from_utf8_lossy(&outcome.stderr).contains("command not found"));

    let outcome = finish(
        attach(
            &daemon.options(),
            shell(project.path(), &["sh", "-c", "kill -INT $$"]),
        )
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(outcome.exit, Some(ExitStatus::Signal(Signal::Int)));
    assert_eq!(outcome.exit.unwrap().shell_code(), 130);
    daemon.stop().await;
}

#[tokio::test]
async fn sessions_run_in_the_folder_and_keep_output_streams_apart() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = ready_instance(&client, "Work").await.instance.id;
    let project = project_dir();
    share(&client, project.path(), id).await;
    let nested = project.path().join("src");
    std::fs::create_dir(&nested).unwrap();

    let outcome = finish(
        attach(
            &daemon.options(),
            shell(&nested, &["sh", "-c", "pwd; echo err >&2; echo $LANG $TZ"]),
        )
        .await
        .unwrap(),
    )
    .await;
    let stdout = String::from_utf8(outcome.stdout).unwrap();
    let mut lines = stdout.lines();
    assert_eq!(Path::new(lines.next().unwrap()), canonical(&nested));
    assert_eq!(lines.next(), Some("en_US.UTF-8 Asia/Taipei"));
    assert_eq!(outcome.stderr, b"err\n");
    daemon.stop().await;
}

#[tokio::test]
async fn input_and_end_of_input_reach_the_program() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = ready_instance(&client, "Work").await.instance.id;
    let project = project_dir();
    share(&client, project.path(), id).await;

    let session = attach(&daemon.options(), shell(project.path(), &["cat"]))
        .await
        .unwrap();
    let control = session.control();
    control.send_input(Bytes::from_static(b"hi")).await.unwrap();
    control.eof().await.unwrap();
    let outcome = finish(session).await;
    assert_eq!(outcome.stdout, b"hi");
    assert_eq!(outcome.exit, Some(ExitStatus::Code(0)));
    daemon.stop().await;
}

#[tokio::test]
async fn signals_are_forwarded_without_a_terminal() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = ready_instance(&client, "Work").await.instance.id;
    let project = project_dir();
    share(&client, project.path(), id).await;

    let mut session = attach(
        &daemon.options(),
        shell(project.path(), &["sh", "-c", "echo ready; exec sleep 30"]),
    )
    .await
    .unwrap();
    loop {
        if let Some(SessionEvent::Stdout(_)) = session.next_event().await {
            break;
        }
    }
    session.control().signal(Signal::Term).await.unwrap();
    let outcome = finish(session).await;
    assert_eq!(outcome.exit, Some(ExitStatus::Signal(Signal::Term)));
    daemon.stop().await;
}

#[tokio::test]
async fn terminal_sessions_follow_resizes() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = ready_instance(&client, "Work").await.instance.id;
    let project = project_dir();
    share(&client, project.path(), id).await;

    let mut params = shell(
        project.path(),
        &["sh", "-c", "stty size; read line; stty size"],
    );
    params.tty = Some(TtyRequest {
        cols: 80,
        rows: 24,
        term: String::new(),
    });
    let mut session = attach(&daemon.options(), params).await.unwrap();
    let mut output = String::new();
    while !output.contains("24 80") {
        match session.next_event().await.unwrap() {
            SessionEvent::Stdout(bytes) => output.push_str(&String::from_utf8_lossy(&bytes)),
            SessionEvent::Failed(error) => panic!("{error:?}"),
            _ => {}
        }
    }
    let control = session.control();
    control.resize(100, 30).await.unwrap();
    control.send_input(Bytes::from_static(b"\n")).await.unwrap();
    let outcome = finish(session).await;
    assert!(String::from_utf8_lossy(&outcome.stdout).contains("30 100"));
    assert_eq!(outcome.exit, Some(ExitStatus::Code(0)));
    daemon.stop().await;
}

#[tokio::test]
async fn unshared_folders_are_refused_with_a_suggestion() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    ready_instance(&client, "Work").await;
    let project = project_dir();
    std::fs::create_dir(project.path().join(".git")).unwrap();
    let nested = project.path().join("deep");
    std::fs::create_dir(&nested).unwrap();

    let error = match attach(&daemon.options(), shell(&nested, &["true"])).await {
        Ok(_) => panic!("the folder is not shared"),
        Err(error) => error,
    };
    assert_eq!(error.code, ErrorCode::FolderNotShared);
    assert_eq!(error.param("account"), Some("claude1"));
    assert_eq!(Path::new(error.param("path").unwrap()), canonical(&nested));
    assert_eq!(
        Path::new(error.param("suggestion").unwrap()),
        canonical(project.path())
    );

    let check = client
        .call::<method::FolderCheck>(CheckFolder {
            path: nested.to_str().unwrap().into(),
            instance: "Work".into(),
        })
        .await
        .unwrap();
    assert!(!check.is_shared);
    assert_eq!(
        Path::new(check.suggestion.as_deref().unwrap()),
        canonical(project.path())
    );
    daemon.stop().await;
}

#[tokio::test]
async fn only_claude_managers_own_folders_and_linuxs_cannot_be_shared() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = ready_instance(&client, "Work").await.instance.id;
    let data = canonical(daemon.paths.data_dir());
    for (path, code) in [
        (data.clone(), ErrorCode::FolderForbidden),
        (data.join("instances"), ErrorCode::FolderForbidden),
        ("/".into(), ErrorCode::FolderReplacesLinux),
        ("/usr".into(), ErrorCode::FolderReplacesLinux),
        #[cfg(not(target_os = "linux"))] // A link to /usr/bin there.
        ("/bin".into(), ErrorCode::FolderReplacesLinux),
    ] {
        let error = client
            .call::<method::FolderAdd>(cm_proto::AddFolder {
                path: path.to_str().unwrap().into(),
                instances: vec![id.to_string()],
                replace: false,
            })
            .await
            .unwrap_err();
        assert_eq!(error.code, code, "{}", path.display());
        if code == ErrorCode::FolderReplacesLinux {
            assert_eq!(error.param("linux_path"), path.to_str());
        }
    }
    // The folder around the data, here in the system's temporary folder, is fine.
    let around = canonical(daemon.dir.path());
    let shared = client
        .call::<method::FolderAdd>(cm_proto::AddFolder {
            path: around.to_str().unwrap().into(),
            instances: vec![id.to_string()],
            replace: false,
        })
        .await
        .unwrap();
    assert_eq!(Path::new(&shared.path), around);
    let error = client
        .call::<method::FolderAdd>(cm_proto::AddFolder {
            path: "/definitely/not/here".into(),
            instances: vec![id.to_string()],
            replace: false,
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::FolderMissing);
    daemon.stop().await;
}

#[tokio::test]
async fn replaced_folders_must_be_shared_again() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = ready_instance(&client, "Work").await.instance.id;
    let project = project_dir();
    let folder = project.path().join("app");
    std::fs::create_dir(&folder).unwrap();
    share(&client, &folder, id).await;

    std::fs::rename(&folder, project.path().join("old-app")).unwrap();
    std::fs::create_dir(&folder).unwrap();
    let folders = client.call::<method::FolderList>(()).await.unwrap();
    assert_eq!(folders[0].state, FolderState::Changed);
    let error = match attach(&daemon.options(), shell(&folder, &["true"])).await {
        Ok(_) => panic!("a replaced folder is not usable"),
        Err(error) => error,
    };
    assert_eq!(error.code, ErrorCode::FolderChanged);

    let refreshed = client
        .call::<method::FolderRefresh>(FolderTarget { id: folders[0].id })
        .await
        .unwrap();
    assert_eq!(refreshed.state, FolderState::Ok);
    let outcome = finish(
        attach(&daemon.options(), shell(&folder, &["true"]))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(outcome.exit, Some(ExitStatus::Code(0)));
    daemon.stop().await;
}

#[tokio::test]
async fn deleting_an_account_drops_its_folder_access_and_files() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let view = ready_instance(&client, "Work").await;
    let id = view.instance.id;
    let project = project_dir();
    share(&client, project.path(), id).await;
    let files = daemon.paths.instance_dir(id);
    std::fs::write(files.join("disk.img"), b"data").unwrap();

    let mut events = client.subscribe(None).await.unwrap();
    client
        .call::<method::InstanceDelete>(cm_proto::DeleteInstance {
            id,
            confirm: "claude1".into(),
            delete_proxy: false,
        })
        .await
        .unwrap();
    let Event::FolderChanged(folder) = next_event(&mut events, |event| {
        matches!(event, Event::FolderChanged(_))
    })
    .await
    else {
        unreachable!();
    };
    assert!(folder.instances.is_empty(), "access went with the account");
    assert!(!files.exists());
    let trash = daemon.paths.trash_dir();
    eventually(|| {
        let trash = trash.clone();
        async move { std::fs::read_dir(&trash).unwrap().next().is_none() }
    })
    .await;
    daemon.stop().await;
}

#[tokio::test]
async fn sessions_keep_an_account_awake_and_end_when_it_stops() {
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
    let project = project_dir();
    share(&client, project.path(), id).await;

    let mut session = attach(
        &daemon.options(),
        shell(project.path(), &["sh", "-c", "echo up; exec sleep 30"]),
    )
    .await
    .unwrap();
    loop {
        if let Some(SessionEvent::Stdout(_)) = session.next_event().await {
            break;
        }
    }
    tokio::time::sleep(Duration::from_millis(400)).await;
    let view = client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap();
    assert_eq!(
        view.status.state,
        InstanceState::Running,
        "a session keeps it running"
    );
    assert_eq!(view.status.sessions, 1);
    let sessions = client
        .call::<method::InstanceSessions>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap();
    assert_eq!(sessions.len(), 1);

    client
        .call::<method::InstanceStop>(cm_proto::StopInstance {
            instance: "Work".into(),
            force: false,
        })
        .await
        .unwrap();
    let mut notice = None;
    let mut exit = None;
    while let Some(event) = session.next_event().await {
        match event {
            SessionEvent::Notice(received) => notice = Some(received.code),
            SessionEvent::Exit(status) => exit = Some(status),
            _ => {}
        }
    }
    assert_eq!(notice, Some(NoticeCode::InstanceStopping));
    assert!(exit.is_some());

    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    eventually(|| async {
        let view = client
            .call::<method::InstanceGet>(InstanceTarget {
                instance: "Work".into(),
            })
            .await
            .unwrap();
        view.status.state == InstanceState::Stopped
    })
    .await;
    daemon.stop().await;
}
