//! An account's Codex as its clients see it, against an in-process daemon with the simulated
//! runtime: installed as Linux comes up, there while Linux is off and after the daemon started
//! again, what a conversation with it and its own program in a terminal wait for, and how long its
//! service runs.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use cm_client::{SessionEvent, attach};
use cm_daemon::{Timing, testing};
use cm_instance::CodexError;
use cm_model::{InstanceId, Provider};
use cm_proto::{
    ApiError, AttachParams, BootPhase, ChatHostTarget, CodexSetup, CodexSignIn, CodexStatus,
    DeleteInstance, ErrorCode, Event, ExitStatus, InstanceState, Program, SessionKind, TerminalEnv,
    method,
};
use common::codex::{
    VERSION, Work, codex, create, minutes_until, pass, signed_in, start, status, stop, times_asked,
    until, until_installed,
};
use common::{TestDaemon, eventually, fast_timing, project_dir, share};
use serde_json::json;
use tempfile::TempDir;

const ZOE: &str = "zoe@example.com";

/// What a conversation with the account's Codex hears that waits for it.
async fn ready(daemon: &TestDaemon, id: InstanceId) -> Result<(), ApiError> {
    let data = daemon.paths.data_dir();
    testing::codex_ready(data, id).await.unwrap()
}

/// An installed one that nobody is signed in to.
fn installed() -> CodexStatus {
    CodexStatus {
        setup: CodexSetup::Ready,
        version: Some(VERSION.into()),
        sign_in: CodexSignIn::SignedOut,
        signing_in: None,
    }
}

#[tokio::test]
async fn it_is_installed_as_linux_comes_up_and_there_from_then_on() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = create(&client, "Work", true).await;
    let new = codex(&client, id).await;
    assert_eq!((new.setup, new.version), (CodexSetup::Waiting, None));

    let mut events = client.subscribe(None).await.unwrap();
    start(&client, id).await;
    let mut steps: Vec<CodexSetup> = Vec::new();
    while steps.last() != Some(&CodexSetup::Ready) {
        let event = common::next_event(
            &mut events,
            |event| matches!(event, Event::InstanceStatus(changed) if changed.instance == id),
        );
        let Event::InstanceStatus(changed) = event.await else {
            unreachable!();
        };
        let setup = changed.status.codex.unwrap().setup;
        if steps.last() != Some(&setup) {
            steps.push(setup);
        }
    }
    let half_way = CodexSetup::Installing { percent: Some(50) };
    assert!(steps.contains(&half_way), "{steps:?}");
    // Who is signed in is read by itself, once.
    until(&client, id, |codex| *codex == installed()).await;

    stop(&client, id).await;
    assert_eq!(codex(&client, id).await, installed());
    let daemon = TestDaemon::start_in(daemon.stop().await, fast_timing()).await;
    let client = daemon.client().await;
    assert_eq!(codex(&client, id).await, installed());
    assert_eq!(status(&client, id).await.state, InstanceState::Stopped);
    daemon.stop().await;
}

#[tokio::test]
async fn a_conversation_with_it_starts_linux_and_waits() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = create(&client, "Work", true).await;
    ready(&daemon, id).await.unwrap();
    assert_eq!(status(&client, id).await.state, InstanceState::Running);
    until_installed(&client, id).await;
    daemon.stop().await;
}

#[tokio::test]
async fn an_account_without_it_shows_none_and_does_not_start_for_it() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = create(&client, "Work", false).await;
    let refused = ready(&daemon, id).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ProviderMissing);
    let now = status(&client, id).await;
    assert_eq!((now.state, now.codex), (InstanceState::Stopped, None));
    start(&client, id).await;
    assert_eq!(status(&client, id).await.codex, None);
    daemon.stop().await;
}

#[tokio::test]
async fn what_keeps_it_from_being_used_shows_until_it_is_mended() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = create(&client, "Work", true).await;
    let breaks = |trouble| testing::break_codex(daemon.paths.data_dir(), id, trouble).unwrap();
    let words = || "config.toml:3:9: invalid value".to_owned();
    for (trouble, code, name) in [
        (
            CodexError::NotInstalled(words()),
            ErrorCode::CodexNotInstalled,
            "detail",
        ),
        (
            CodexError::Settings(words()),
            ErrorCode::CodexSettingsBroken,
            "reason",
        ),
        (
            CodexError::Service(words()),
            ErrorCode::CodexServerFailed,
            "detail",
        ),
    ] {
        breaks(Some(trouble));
        let told = ready(&daemon, id).await.unwrap_err();
        assert_eq!(told.code, code);
        assert_eq!(told.param(name), Some(words().as_str()));
        eventually(|| async {
            let error = told.clone();
            codex(&client, id).await.setup == CodexSetup::Failed { error }
        })
        .await;
        breaks(None);
        ready(&daemon, id).await.unwrap();
        until_installed(&client, id).await;
    }
    // Its settings are still broken after a start; nobody has asked yet.
    breaks(Some(CodexError::Settings(words())));
    ready(&daemon, id).await.unwrap_err();
    stop(&client, id).await;
    until_installed(&client, id).await;
    daemon.stop().await;
}

/// What the client of a terminal hears in which Codex's own program runs.
struct Terminal {
    phases: Vec<BootPhase>,
    said: String,
    end: Result<ExitStatus, ApiError>,
}

async fn terminal(work: &Work, folder: &TempDir, args: &[&str]) -> Terminal {
    let params = AttachParams {
        instance: work.id.to_string(),
        program: Program::codex(args.iter().map(|arg| (*arg).to_owned()).collect()),
        cwd: folder.path().to_str().unwrap().into(),
        tty: None,
        env: TerminalEnv::default(),
        origin: "ttys003".into(),
        clipboard: false,
        sub_session: false,
    };
    let mut session = attach(&work.daemon.options(), params).await.unwrap();
    let (mut phases, mut said) = (Vec::new(), Vec::new());
    let end = loop {
        let event = tokio::time::timeout(common::WAIT, session.next_event()).await;
        match event.unwrap().unwrap() {
            SessionEvent::Progress(phase) => phases.push(phase),
            SessionEvent::Stdout(bytes) | SessionEvent::Stderr(bytes) => said.extend(bytes),
            SessionEvent::Exit(status) => break Ok(status),
            SessionEvent::Failed(error) => break Err(error),
            _ => {}
        }
    };
    Terminal {
        phases,
        said: String::from_utf8(said).unwrap(),
        end,
    }
}

#[tokio::test]
async fn its_own_program_waits_for_it_in_a_terminal_and_is_no_session_of_claudes() {
    // Slow enough for the installation to be seen.
    let timing = Timing {
        fake_step: Duration::from_millis(100),
        ..fast_timing()
    };
    let work = Work::with_timing(timing).await;
    let folder = project_dir();
    share(&work.window, folder.path(), work.id).await;
    let mut events = work.window.subscribe(None).await.unwrap();

    let first = terminal(&work, &folder, &["resume", "01a2"]).await;
    assert_eq!(
        first.phases[first.phases.len() - 2..],
        [BootPhase::ConnectingFolders, BootPhase::FirstTimeSetup]
    );
    assert_eq!(first.said, "fake codex resume 01a2\n");
    assert_eq!(first.end, Ok(ExitStatus::Code(0)));
    assert!(
        work.guest().is_up(),
        "or it would start a service of its own"
    );
    let opened = common::next_event(&mut events, |event| {
        matches!(event, Event::SessionOpened(_))
    });
    let Event::SessionOpened(session) = opened.await else {
        unreachable!();
    };
    // A managed account's reports wait for word from every session of the kind `claude`.
    assert_eq!(session.kind, SessionKind::Shell);
    assert_eq!(session.provider, Some(Provider::Codex));

    let again = terminal(&work, &folder, &[]).await;
    assert_eq!((again.phases, again.said), (vec![], "fake codex\n".into()));
    work.daemon.stop().await;
}

#[tokio::test]
async fn a_terminal_says_why_codex_is_not_there_and_leaves_the_rest_to_its_program() {
    let work = Work::new().await;
    let folder = project_dir();
    share(&work.window, folder.path(), work.id).await;
    let data = work.daemon.paths.data_dir();
    let breaks = |trouble| testing::break_codex(data, work.id, Some(trouble)).unwrap();

    breaks(CodexError::NotInstalled("no space left".into()));
    let refused = terminal(&work, &folder, &[]).await.end.unwrap_err();
    assert_eq!(refused.code, ErrorCode::CodexNotInstalled);
    assert_eq!(refused.param("detail"), Some("no space left"));

    for trouble in [
        CodexError::Settings("config.toml:3:9: invalid value".into()),
        CodexError::Service("it ended at once".into()),
    ] {
        breaks(trouble);
        let opened = terminal(&work, &folder, &["login"]).await;
        assert_eq!(opened.end, Ok(ExitStatus::Code(0)));
        assert_eq!(opened.said, "fake codex login\n");
    }
    work.daemon.stop().await;
}

#[tokio::test]
async fn where_an_account_has_none_codex_is_a_command_like_any_other() {
    let work = Work::without_codex().await;
    let folder = project_dir();
    share(&work.window, folder.path(), work.id).await;
    let opened = terminal(&work, &folder, &["--version"]).await;
    assert_eq!(opened.end, Ok(ExitStatus::Code(127)));
    assert!(opened.said.contains("command not found"), "{}", opened.said);
    assert_eq!(opened.phases.last(), Some(&BootPhase::ConnectingFolders));
    work.daemon.stop().await;
}

#[tokio::test]
async fn an_account_that_is_deleted_takes_what_was_seen_with_it() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = create(&client, "Work", true).await;
    ready(&daemon, id).await.unwrap();
    let delete = DeleteInstance {
        id,
        confirm: "claude1".into(),
        delete_proxy: false,
    };
    client.call::<method::InstanceDelete>(delete).await.unwrap();
    let gone = ready(&daemon, id).await.unwrap_err();
    assert_eq!(gone.code, ErrorCode::NotFound);
    let again = create(&client, "Again", true).await;
    assert_eq!(codex(&client, again).await.version, None);
    daemon.stop().await;
}

#[tokio::test]
async fn its_service_rests_once_nobody_needs_it_and_is_back_for_whoever_does() {
    let work = Work::signed_in(ZOE).await;
    let guest = work.guest();
    let is_resting = || !guest.is_up();
    assert!(!is_resting(), "somebody may come back soon");
    let minutes = minutes_until(is_resting).await;
    assert!((3..=5).contains(&minutes), "{minutes}");
    let now = work.codex().await;
    assert_eq!(
        (now.setup, now.sign_in),
        (CodexSetup::Ready, signed_in(ZOE))
    );
    pass(10).await;
    assert!(is_resting(), "nothing brings it back by itself");

    work.ask::<method::CodexRefresh>().await.unwrap();
    assert!(!is_resting());
    // Whoever asked has two more minutes for the next question.
    let minutes = minutes_until(is_resting).await;
    assert!((5..=7).contains(&minutes), "{minutes}");
    work.daemon.stop().await;
}

#[tokio::test]
async fn a_conversation_keeps_its_service_up_and_its_turns_have_the_quota_read() {
    const QUOTA: &str = "account/rateLimits/read";
    let work = Work::signed_in(ZOE).await;
    let folder = project_dir();
    share(&work.window, folder.path(), work.id).await;
    let (host, _relay) = work.talk(&folder).await;
    let guest = work.guest();
    times_asked(&guest, QUOTA);
    pass(15).await;
    assert!(guest.is_up());
    let times = times_asked(&guest, QUOTA);
    assert!((1..=2).contains(&times), "{times}");
    // More than a minute later, a turn is reason enough.
    let turned = json!({ "threadId": "t1", "status": { "type": "idle" } });
    guest.tell("thread/status/changed", turned);
    eventually(|| async { times_asked(&guest, QUOTA) > 0 }).await;

    // Codex starts again for a conversation that goes on.
    guest.crash();
    assert!(!guest.is_up());
    assert!(minutes_until(|| guest.is_up()).await <= 2);

    let ended = ChatHostTarget { host };
    work.window
        .call::<method::ChatHostEnd>(ended)
        .await
        .unwrap();
    // Its program may take a moment to end first.
    let minutes = minutes_until(|| !guest.is_up()).await;
    assert!((3..=6).contains(&minutes), "{minutes}");
    work.daemon.stop().await;
}
