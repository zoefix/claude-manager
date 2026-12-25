//! An account that has Codex alone, against an in-process daemon with the simulated runtime: what
//! it goes by, and what is about Claude, which is refused before its Linux starts for it. That
//! its Linux is set up without a step of Claude's is tested in cm-instance
//! (`lifecycle/without_claude`).
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_client::{Client, SessionEvent, attach, open_desktop_app};
use cm_model::{ClaudeEngineSetting, InstanceId, Provider};
use cm_proto::method::{self, Unary};
use cm_proto::{
    ApiError, AttachParams, AuthorizeEngine, ChatHostQuery, ClaudeEngine, ClaudeModelsQuery,
    ClaudeVersionChange, CodexSignInWay, ContinueInDesktop, DeleteInstance, DesktopApp, ErrorCode,
    ExitStatus, InstallShortcuts, InstancePatch, InstanceState, InstanceTarget, Program,
    ProxyTarget, SetClaudeInstructions, SignOutEngine, TerminalEnv, UpdateInstance,
};
use common::codex::{
    Create, Work, create_with, hear, signed_in, start, status, stop, target, view, window,
};
use common::{TestDaemon, backup, project_dir, share};
use serde_json::json;

const SESSION: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";

async fn refused<M: Unary>(client: &Client, params: M::Params) -> ApiError {
    match client.call::<M>(params).await {
        Ok(_) => panic!("{} was carried out", M::NAME),
        Err(error) => error,
    }
}

#[tokio::test]
async fn it_is_codex_n_and_either_command_means_it() {
    let daemon = TestDaemon::start().await;
    let window = window(&daemon).await;
    let both = create_with(&window, "Both", &Provider::ALL).await;
    let alone = create_with(&window, "Alone", &[Provider::Codex]).await;
    let last = create_with(&window, "Last", &[Provider::Claude]).await;
    for (said, meant) in [
        ("claude1", both),
        ("codex1", both),
        ("claude2", alone),
        ("codex2", alone),
        ("2", alone),
        ("Alone", alone),
        ("claude3", last),
    ] {
        let asked = InstanceTarget {
            instance: said.into(),
        };
        let found = window.call::<method::InstanceGet>(asked).await.unwrap();
        assert_eq!(found.instance.id, meant, "{said}");
    }

    let stopped = refused::<method::CodexRefresh>(&window, target(alone)).await;
    assert_eq!(stopped.code, ErrorCode::InstanceNotRunning);
    assert_eq!(stopped.param("account"), Some("codex2"));
    let proxy = view(&window, alone).await.instance.proxy_id.unwrap();
    let in_use = refused::<method::ProxyDelete>(&window, ProxyTarget { id: proxy }).await;
    assert_eq!(in_use.code, ErrorCode::ProxyInUse);
    assert_eq!(in_use.param("accounts"), Some("codex2"));

    let delete = |confirm: &str| DeleteInstance {
        id: alone,
        confirm: confirm.into(),
        delete_proxy: false,
    };
    let mistyped = refused::<method::InstanceDelete>(&window, delete("claude2")).await;
    assert_eq!(mistyped.code, ErrorCode::ConfirmationMismatch);
    assert_eq!(mistyped.param("expected"), Some("codex2"));
    let deleted = window.call::<method::InstanceDelete>(delete("codex2"));
    deleted.await.unwrap();
    daemon.stop().await;
}

/// Whatever an account has, it goes all the way by the name it shows: made, started, opened in a
/// terminal and over SSH, renamed, backed up, stopped and deleted.
#[tokio::test]
async fn every_kind_of_account_goes_all_the_way_by_its_own_name() {
    let daemon = TestDaemon::start().await;
    std::fs::write(daemon.home().join(".zshrc"), "").unwrap();
    let window = window(&daemon).await;
    let install = InstallShortcuts {
        dir: None,
        add_to_path: false,
    };
    let installed = window.call::<method::ShortcutsInstall>(install).await;
    installed.unwrap();
    let kinds: [(&[Provider], &[&str]); 3] = [
        (&[Provider::Claude], &["claude1"]),
        (&[Provider::Codex], &["codex2"]),
        (&Provider::ALL, &["claude3", "codex3"]),
    ];
    let mut accounts = Vec::new();
    for (has, commands) in kinds {
        let id = create_with(&window, &format!("New {}", commands[0]), has).await;
        accounts.push((id, has, commands));
    }
    let files = tempfile::tempdir().unwrap();
    for (id, has, commands) in accounts {
        let shown = commands[0];
        start(&window, id).await;
        assert_eq!(status(&window, id).await.state, InstanceState::Running);
        let installed = window.call::<method::ShortcutsStatus>(()).await.unwrap();
        let own = installed
            .commands
            .iter()
            .filter(|it| it.instance == Some(id));
        let names: Vec<_> = own.map(|it| it.name.as_str()).collect();
        assert_eq!(names, commands);
        let hosts = window.call::<method::SshList>(()).await.unwrap();
        let host = hosts.iter().find(|it| it.instance_id == id).unwrap();
        assert_eq!(host.command, format!("ssh {shown}-dev"));

        let name = format!("Old {shown}");
        let rename = UpdateInstance {
            id,
            patch: InstancePatch {
                name: Some(name.clone()),
                ..InstancePatch::default()
            },
        };
        let renamed = window.call::<method::InstanceUpdate>(rename).await;
        assert_eq!(renamed.unwrap().instance.command(), shown);
        let file = files.path().join(format!("{shown}.cmbackup"));
        backup::create(&window, &file).await.unwrap();
        let preview = backup::inspect(&window, &file, backup::PASSWORD).await;
        let preview = preview.unwrap().accounts;
        let kept = preview.iter().find(|it| it.name.as_str() == name).unwrap();
        let has = Provider::ALL.map(|provider| has.contains(&provider));
        assert_eq!([kept.has_claude, kept.has_codex], has);

        stop(&window, id).await;
        assert_eq!(status(&window, id).await.state, InstanceState::Stopped);
        let delete = |confirm: &str| DeleteInstance {
            id,
            confirm: confirm.into(),
            delete_proxy: false,
        };
        let mistyped = refused::<method::InstanceDelete>(&window, delete("claude9")).await;
        assert_eq!(mistyped.param("expected"), Some(shown));
        let deleted = window.call::<method::InstanceDelete>(delete(shown)).await;
        deleted.unwrap();
    }
    let left = window.call::<method::InstanceList>(()).await.unwrap();
    assert!(left.is_empty());
    daemon.stop().await;
}

/// Names may not look like a command, but one from before `codexN` was a command stays, and is
/// meant before the number.
#[tokio::test]
async fn an_account_somebody_called_codex_n_long_ago_is_still_found() {
    let daemon = TestDaemon::start().await;
    let window = window(&daemon).await;
    let named = create_with(&window, "Named", &[Provider::Claude]).await;
    let second = create_with(&window, "Second", &Provider::ALL).await;
    let rename = |name: &str| UpdateInstance {
        id: named,
        patch: InstancePatch {
            name: Some(name.into()),
            ..InstancePatch::default()
        },
    };
    let new = refused::<method::InstanceUpdate>(&window, rename("codex2")).await;
    assert_eq!(new.code, ErrorCode::InvalidName);
    rusqlite::Connection::open(daemon.paths.state_db())
        .unwrap()
        .execute("UPDATE instances SET name = 'codex2' WHERE slot = 1", [])
        .unwrap();
    for (said, meant) in [("codex2", named), ("claude2", second), ("codex1", named)] {
        let asked = InstanceTarget {
            instance: said.into(),
        };
        let found = window.call::<method::InstanceGet>(asked).await.unwrap();
        assert_eq!(found.instance.id, meant, "{said}");
    }
    // Its settings are saved with the name they show.
    let saved = window.call::<method::InstanceUpdate>(rename("codex2"));
    assert_eq!(saved.await.unwrap().instance.name.as_str(), "codex2");
    daemon.stop().await;
}

/// Whatever asks for `id`'s Claude, but for its terminal and Claude Desktop.
async fn requests(window: &Client, id: InstanceId) -> Vec<(&'static str, ApiError)> {
    let instance = || id.to_string();
    let authorize = AuthorizeEngine {
        instance: instance(),
        engine: ClaudeEngine::Cli,
        is_sso: false,
    };
    let sign_out = SignOutEngine {
        instance: instance(),
        engine: ClaudeEngine::Cli,
    };
    let rules = SetClaudeInstructions {
        instance: instance(),
        content: "# Rules\n".into(),
        revision: None,
    };
    let models = ClaudeModelsQuery {
        instance: instance(),
        engine: None,
    };
    let go_on = ContinueInDesktop {
        instance: instance(),
        session: SESSION.into(),
        stop: false,
    };
    let mut refusals = vec![
        (
            "engine.authorize",
            refused::<method::EngineAuthorize>(window, authorize).await,
        ),
        (
            "engine.refresh",
            refused::<method::EngineRefresh>(window, target(id)).await,
        ),
        (
            "engine.signOut",
            refused::<method::EngineSignOut>(window, sign_out).await,
        ),
        (
            "instructions.get",
            refused::<method::InstructionsGet>(window, target(id)).await,
        ),
        (
            "instructions.set",
            refused::<method::InstructionsSet>(window, rules).await,
        ),
        (
            "claude.models",
            refused::<method::ClaudeModelsGet>(window, models).await,
        ),
        (
            "conversations.continueInDesktop",
            refused::<method::ConversationsContinueInDesktop>(window, go_on).await,
        ),
    ];
    let settings = [
        InstancePatch {
            engine: Some(ClaudeEngineSetting::Desktop),
            ..InstancePatch::default()
        },
        InstancePatch {
            claude_version: Some(ClaudeVersionChange::Latest),
            ..InstancePatch::default()
        },
        InstancePatch {
            claude_options: Some(Vec::new()),
            ..InstancePatch::default()
        },
        InstancePatch {
            sync_host_sessions: Some(true),
            ..InstancePatch::default()
        },
        InstancePatch {
            share_sessions: Some(true),
            ..InstancePatch::default()
        },
    ];
    for patch in settings {
        let update = UpdateInstance { id, patch };
        let refusal = refused::<method::InstanceUpdate>(window, update).await;
        refusals.push(("instance.update", refusal));
    }
    refusals
}

#[tokio::test]
async fn what_is_about_claude_is_refused_and_starts_nothing() {
    let work = Work::with_only(Provider::Codex).await;
    let folder = project_dir();
    share(&work.window, folder.path(), work.id).await;
    for is_running in [false, true] {
        if is_running {
            start(&work.window, work.id).await;
        }
        let mut refusals = requests(&work.window, work.id).await;
        let claude = AttachParams {
            instance: work.id.to_string(),
            program: Program::Claude { args: Vec::new() },
            cwd: folder.path().to_str().unwrap().into(),
            tty: None,
            env: TerminalEnv::default(),
            origin: "test".into(),
            clipboard: false,
            sub_session: false,
        };
        let terminal = attach(&work.daemon.options(), claude).await;
        refusals.push(("terminal.attach", terminal.err().unwrap()));
        let options = work.daemon.options();
        let id = work.id.to_string();
        let desktop = open_desktop_app(&options, &id, DesktopApp::Claude).await;
        refusals.push(("desktop.open", desktop.err().unwrap()));
        for (method, error) in refusals {
            assert_eq!(error.code, ErrorCode::ProviderMissing, "{method}: {error}");
            assert_eq!(error.param("provider"), Some("Claude"), "{method}");
        }
        let expected = if is_running {
            InstanceState::Running
        } else {
            InstanceState::Stopped
        };
        assert_eq!(status(&work.window, work.id).await.state, expected);
    }
    work.daemon.stop().await;
}

#[tokio::test]
async fn its_own_program_opens_in_a_terminal() {
    let work = Work::with_only(Provider::Codex).await;
    let folder = project_dir();
    share(&work.window, folder.path(), work.id).await;
    let codex = AttachParams {
        instance: "codex1".into(),
        program: Program::codex(vec!["--version".into()]),
        cwd: folder.path().to_str().unwrap().into(),
        tty: None,
        env: TerminalEnv::default(),
        origin: "ttys003".into(),
        clipboard: false,
        sub_session: false,
    };
    let mut terminal = attach(&work.daemon.options(), codex).await.unwrap();
    let mut said = Vec::new();
    let end = loop {
        let event = tokio::time::timeout(common::WAIT, terminal.next_event()).await;
        match event.unwrap().unwrap() {
            SessionEvent::Stdout(bytes) => said.extend(bytes),
            SessionEvent::Exit(status) => break status,
            SessionEvent::Failed(error) => panic!("{error}"),
            _ => {}
        }
    };
    assert_eq!(end, ExitStatus::Code(0));
    assert_eq!(String::from_utf8(said).unwrap(), "fake codex --version\n");
    work.daemon.stop().await;
}

/// No release of Claude Code is asked about for it either.
#[tokio::test]
async fn it_is_not_made_with_a_release_of_claude_code() {
    let daemon = TestDaemon::start().await;
    let window = window(&daemon).await;
    let new = |version: &str| {
        json!({
            "name": "Alone", "timezone": "UTC", "claudeVersion": version,
            "hasClaude": false, "hasCodex": true,
        })
    };
    let refused = refused::<Create>(&window, new("2.1.325")).await;
    assert_eq!(refused.code, ErrorCode::ProviderMissing);
    // What forms send that leave it to the latest.
    let made = window.call::<Create>(new("latest")).await.unwrap();
    assert_eq!(made.instance.claude_version, None);
    daemon.stop().await;
}

#[tokio::test]
async fn somebody_signs_in_and_talks_with_it() {
    let work = Work::with_only(Provider::Codex).await;
    start(&work.window, work.id).await;
    work.await_person(CodexSignInWay::Browser).await;
    assert!(work.guest().sign_in("zoe@example.com"));
    let zoe = signed_in("zoe@example.com");
    work.until(|codex| codex.sign_in == zoe).await;

    let folder = project_dir();
    share(&work.window, folder.path(), work.id).await;
    let (host, mut relay) = work.talk(&folder).await;
    hear(&mut relay, "turn/started").await;
    relay.control().send_input("\n".into()).await.unwrap();
    hear(&mut relay, "turn/completed").await;
    let hosts = work
        .window
        .call::<method::ChatHostList>(ChatHostQuery::default())
        .await
        .unwrap();
    assert_eq!(hosts.len(), 1);
    assert_eq!((&hosts[0].id, hosts[0].provider), (&host, Provider::Codex));
    work.daemon.stop().await;
}

/// Neither conversations with Claude, nor how much of a plan is used, nor who is signed in.
#[tokio::test]
async fn nothing_of_claudes_is_shown_for_it() {
    let work = Work::with_only(Provider::Codex).await;
    start(&work.window, work.id).await;
    let index = work.ask::<method::ConversationsIndex>().await.unwrap();
    assert!(index.conversations.is_empty() && !index.is_partial);
    let quota = work.ask::<method::InstanceQuotaGet>().await.unwrap();
    assert_eq!((quota.five_hour, quota.weekly), (None, None));
    let shown = status(&work.window, work.id).await;
    assert_eq!((shown.engines, shown.signed_in_as), (None, None));
    assert!(shown.codex.is_some());
    work.daemon.stop().await;
}
