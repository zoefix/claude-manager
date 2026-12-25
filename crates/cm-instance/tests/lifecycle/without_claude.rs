//! An account without Claude: its Linux is set up, runs and starts again without a step of
//! Claude's, and gets Claude or loses it while it runs.

use std::time::Duration;

use cm_instance::testing::GuestOs;
use cm_instance::{
    CodexInstall, ConversationMount, DesktopAssets, DesktopButtons, DesktopProgress,
    DesktopSession, EnginePlace, FollowPosition, InstanceError, InstanceEvent, InstanceState,
    ProvisionStep, Provisioning, Pty, SessionCommand, SessionRequest, SessionSharing, StopMode,
};
use cm_model::{ClaudeVersion, DesktopApp, Provider};
use tokio::time::Instant;

use crate::fixture::{Fixture, WAIT, collect};
use crate::is_done;

/// Claude Code's and Claude Desktop's files, and every domain of Anthropic's.
const CLAUDES: [&str; 9] = [
    ".claude",
    "bin/claude",
    "share/claude",
    ".config/Claude",
    "claude-code",
    "claude-desktop",
    "claude.ai",
    "claude.com",
    "anthropic",
];
const SESSION: &str = "11111111-2222-4333-8444-555555555555";

/// With Codex alone, though everything about Claude is set as for an account that has it.
fn codex_alone() -> Fixture {
    Fixture::with(|spec| {
        spec.has_claude = false;
        spec.has_codex = true;
        spec.session_sharing = SessionSharing::Conversations(spec.id);
        spec.claude_version = Some(ClaudeVersion::parse("2.1.325").unwrap());
    })
}

/// With both, and this computer's conversations in Linux.
fn with_both() -> Fixture {
    Fixture::with(|spec| {
        spec.has_codex = true;
        spec.session_sharing = SessionSharing::Conversations(spec.id);
    })
}

fn in_linux<T>(fixture: &Fixture, look: impl FnOnce(&mut GuestOs) -> T) -> T {
    look(&mut fixture.hypervisor.os.lock().unwrap())
}

/// How many scripts and commands Linux was given so far.
fn so_far(fixture: &Fixture) -> (usize, usize) {
    in_linux(fixture, |os| (os.scripts.len(), os.commands.len()))
}

/// Whatever Linux was asked for since `begin`, but for our own helpers being put in place, which
/// every account has.
#[track_caller]
fn has_nothing_of_claudes(fixture: &Fixture, begin: (usize, usize)) {
    const HELPERS: [&str; 2] = ["CM_ASSET_END_OF_FILE", "# cm-builds: install\n"];
    in_linux(fixture, |os| {
        // A script given as an argument is among the commands as well.
        let asked = os.scripts[begin.0..]
            .iter()
            .chain(&os.commands[begin.1..])
            .filter(|asked| !HELPERS.iter().any(|helper| asked.contains(helper)));
        for asked in asked {
            let found = CLAUDES.iter().find(|name| asked.contains(*name));
            assert_eq!(found, None, "{asked}");
        }
        assert_eq!((os.provisioned, os.claude_pin.as_deref()), (false, None));
    });
    assert_eq!(*fixture.runtime.claude_code().borrow(), None);
    assert_eq!(
        fixture.runtime.conversation_mount(),
        Some(ConversationMount::Off)
    );
}

async fn codex_is_ready(fixture: &Fixture) {
    let mut install = fixture.runtime.codex();
    let ready = install.wait_for(|it| matches!(it, CodexInstall::Ready { .. }));
    tokio::time::timeout(WAIT, ready).await.unwrap().unwrap();
}

async fn restart(fixture: &Fixture) {
    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
    fixture.runtime.ensure_ready().await.unwrap();
}

/// Starts `claude`, which waits until it is installed.
async fn claude_runs(fixture: &Fixture) {
    let claude = SessionCommand::Claude(vec!["--version".into()]);
    let (output, ..) = collect(fixture.session(claude, true).await).await;
    assert_eq!(output, b"claude --version\n");
}

fn packages(fixture: &Fixture) -> usize {
    in_linux(fixture, |os| os.count("# cm-packages: network"))
}

fn installs(fixture: &Fixture) -> usize {
    in_linux(fixture, |os| os.installer_runs())
}

fn is_mounted(fixture: &Fixture) -> bool {
    matches!(
        fixture.runtime.conversation_mount(),
        Some(ConversationMount::Mounted(_))
    )
}

fn assets(fixture: &Fixture) -> DesktopAssets {
    let path = fixture.root.join("cm-desktop-display");
    std::fs::write(&path, b"\x7fELF the display program").unwrap();
    DesktopAssets::new(path)
}

#[tokio::test]
async fn codex_alone_is_set_up_and_started_again_without_a_step_of_claudes() {
    let fixture = codex_alone();
    let mut state = fixture.runtime.state();
    let steps = tokio::spawn(async move {
        let mut steps = Vec::new();
        loop {
            match &*state.borrow_and_update() {
                InstanceState::Ready { provisioning } if provisioning.is_settled() => return steps,
                InstanceState::Ready {
                    provisioning: Provisioning::Running(step),
                } => steps.push(*step),
                _ => {}
            }
            state.changed().await.unwrap();
        }
    });
    let fixture = fixture.ready().await;
    fixture.wait_for(is_done).await;
    codex_is_ready(&fixture).await;
    fixture.runtime.codex_ready().await.unwrap();
    assert!(!steps.await.unwrap().contains(&ProvisionStep::ClaudeCode));
    has_nothing_of_claudes(&fixture, (0, 0));
    assert_eq!(packages(&fixture), 1);

    restart(&fixture).await;
    assert!(is_done(&fixture.state()), "{:?}", fixture.state());
    fixture.runtime.codex_ready().await.unwrap();
    has_nothing_of_claudes(&fixture, (0, 0));
    let repairs = in_linux(&fixture, |os| os.count("usermod -aG"));
    assert_eq!((repairs, packages(&fixture)), (1, 1), "recorded as set up");
}

/// Linux is neither asked nor started for it.
#[tokio::test]
async fn what_is_claudes_is_refused() {
    let fixture = codex_alone().created().await;
    let claude = || SessionRequest {
        cwd: "/home/tester/project".into(),
        command: SessionCommand::Claude(Vec::new()),
        pty: None,
        env: Vec::new(),
        is_task: false,
    };
    let refused = fixture.runtime.open_session(claude()).await;
    assert!(matches!(refused, Err(InstanceError::NoClaude)));
    assert_eq!(fixture.hypervisor.launches(), 0);

    let runtime = &fixture.runtime;
    runtime.ensure_ready().await.unwrap();
    let pty = Pty {
        term: "xterm-256color".into(),
        cols: 80,
        rows: 24,
    };
    let (events, _heard) = tokio::sync::mpsc::channel(1);
    let text = "Be brief.".to_owned();
    let refusals = [
        runtime.open_session(claude()).await.err(),
        runtime
            .open_home_session(vec!["mcp".into()], pty, Vec::new())
            .await
            .err(),
        runtime
            .open_desktop_session(DesktopButtons::Hidden)
            .await
            .err(),
        runtime
            .desktop_installed(&assets(&fixture), DesktopApp::Claude)
            .await
            .err(),
        runtime
            .install_desktop(&assets(&fixture), DesktopApp::Claude, &mut |_| {})
            .await
            .err(),
        runtime.signed_in_account().await.err(),
        runtime.sign_ins().await.err(),
        runtime
            .prepare_engine_place(EnginePlace::Own, None, false)
            .await
            .err(),
        runtime.sign_out_engine_place(EnginePlace::Own).await.err(),
        runtime.list_conversations(&[]).await.err(),
        runtime.stop_conversation(SESSION).await.err(),
        runtime.release_conversation(SESSION).await.err(),
        runtime.remove_conversation_files(SESSION).await.err(),
        runtime.instructions(Provider::Claude).await.err(),
        runtime
            .save_instructions(Provider::Claude, text, None)
            .await
            .err(),
        runtime.monitor_hooks_status().await.err(),
        runtime.install_monitor_hooks().await.err(),
        runtime.set_renewal_reminder(None).await.err(),
        runtime
            .follow_monitor_events(FollowPosition::default(), events)
            .await
            .err(),
    ];
    for (index, refusal) in refusals.iter().enumerate() {
        assert!(
            matches!(refusal, Some(InstanceError::NoClaude)),
            "{index}: {refusal:?}"
        );
    }
    // There is nothing, which needs no asking.
    assert!(runtime.open_conversations().await.unwrap().is_empty());
    let sessions = [SESSION.to_owned()];
    let cleared = runtime.clear_scratch(&sessions, Duration::ZERO).await;
    assert_eq!(cleared.unwrap(), Default::default());
    has_nothing_of_claudes(&fixture, (0, 0));
}

#[tokio::test]
async fn claude_comes_at_once_to_a_linux_that_runs() {
    let fixture = codex_alone().ready().await;
    fixture.wait_for(is_done).await;
    assert_eq!(installs(&fixture), 0);
    fixture.runtime.want_claude();
    claude_runs(&fixture).await;
    assert!(is_done(&fixture.state()));
    in_linux(&fixture, |os| {
        assert_eq!(os.claude_version.as_deref(), Some("2.1.325"));
        assert_eq!(os.claude_pin.as_deref(), Some("2.1.325"));
        assert!(os.provisioned);
    });
    assert_eq!((installs(&fixture), packages(&fixture)), (1, 1));
    tokio::time::timeout(WAIT, async {
        while !is_mounted(&fixture) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the conversations come as well");

    // Recorded: the next start finds it.
    restart(&fixture).await;
    assert!(is_done(&fixture.state()), "{:?}", fixture.state());
    assert_eq!((installs(&fixture), packages(&fixture)), (1, 1));
}

/// Nothing else has it tried again while the network stays as it is.
#[tokio::test(start_paused = true)]
async fn asked_for_again_it_is_installed_once_more_after_that_failed() {
    let fixture = codex_alone().ready().await;
    fixture.wait_for(is_done).await;
    in_linux(&fixture, |os| os.install_failures = 6);
    fixture.runtime.want_claude();
    let mut state = fixture.runtime.state();
    let gave_up = state.wait_for(|state| {
        matches!(
            state,
            InstanceState::Ready {
                provisioning: Provisioning::Failed(_)
            }
        )
    });
    let gave_up = tokio::time::timeout(Duration::from_secs(3600), gave_up).await;
    drop(gave_up.unwrap().unwrap());
    tokio::time::sleep(Duration::from_secs(3600)).await;
    assert_eq!(installs(&fixture), 6);
    fixture.runtime.want_claude();
    claude_runs(&fixture).await;
    assert_eq!((installs(&fixture), packages(&fixture)), (7, 1));
}

/// Whether Linux was set up before that or not.
#[tokio::test]
async fn claude_comes_to_a_stopped_linux_when_it_starts() {
    for was_set_up in [false, true] {
        let fixture = codex_alone().created().await;
        if was_set_up {
            fixture.runtime.ensure_ready().await.unwrap();
            fixture.wait_for(is_done).await;
            fixture.runtime.stop(StopMode::Graceful).await.unwrap();
        }
        let launches = fixture.hypervisor.launches();
        fixture.runtime.want_claude();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(fixture.hypervisor.launches(), launches, "nobody starts it");
        fixture.runtime.ensure_ready().await.unwrap();
        claude_runs(&fixture).await;
        assert_eq!((installs(&fixture), packages(&fixture)), (1, 1));
        assert!(is_mounted(&fixture));
    }
}

/// What they have open ends, and what they keep in the home folder stays.
#[tokio::test]
async fn claude_leaves_a_linux_that_runs_and_can_come_back() {
    let fixture = with_both().ready().await;
    fixture.wait_for(is_done).await;
    codex_is_ready(&fixture).await;
    let assets = assets(&fixture);
    let runtime = &fixture.runtime;
    runtime
        .install_desktop(&assets, DesktopApp::Claude, &mut |_| {})
        .await
        .unwrap();
    in_linux(&fixture, |os| {
        os.signed_in_email = Some("a@example.com".into())
    });
    let claude = runtime.open_desktop_session(DesktopButtons::Hidden);
    let claude = tokio::spawn(collect(claude.await.unwrap()));
    let chrome = DesktopSession::new(DesktopApp::Chrome, DesktopButtons::Hidden);
    let chrome = runtime.open_desktop_session(chrome).await.unwrap();
    assert!(is_mounted(&fixture));
    let before = in_linux(&fixture, |os| os.scripts.len());

    runtime.remove_claude(false).await.unwrap();
    claude.await.unwrap();
    assert!(is_done(&fixture.state()), "{:?}", fixture.state());
    assert_eq!(runtime.conversation_mount(), Some(ConversationMount::Off));
    assert_eq!(*runtime.claude_code().borrow(), None);
    in_linux(&fixture, |os| {
        assert_eq!((os.desktops_running, os.chromes_running), (0, 1));
        assert!(!os.is_claude_desktop_installed);
        assert!((os.provisioned, os.provisioned_without_claude) == (false, true));
        assert_eq!(os.signed_in_email.as_deref(), Some("a@example.com"));
        let told: Vec<_> = os
            .claude_removals
            .iter()
            .map(|it| &*it["only_ends"])
            .collect();
        assert_eq!(told, ["yes", ""]);
        assert!(
            os.claude_removals
                .iter()
                .all(|it| it["deletes_records"].is_empty())
        );
        // The conversations leave before anything is deleted, and nothing runs then.
        const REMOVE: &str = "# cm-claude-code: remove\n";
        const MOUNT: &str = "cm_bind() {";
        const UNINSTALL: &str = "# cm-desktop: remove\n";
        let kind = |script: &String| {
            let kinds = [REMOVE, MOUNT, UNINSTALL];
            kinds.into_iter().find(|kind| script.contains(kind))
        };
        let mut order: Vec<_> = os.scripts[before..].iter().filter_map(kind).collect();
        order.dedup();
        assert_eq!(order, [REMOVE, MOUNT, REMOVE, UNINSTALL]);
    });
    let refused = runtime.signed_in_account().await;
    assert!(matches!(refused, Err(InstanceError::NoClaude)));

    drop(chrome);
    let removed = so_far(&fixture);
    restart(&fixture).await;
    assert!(is_done(&fixture.state()), "{:?}", fixture.state());
    fixture.runtime.codex_ready().await.unwrap();
    has_nothing_of_claudes(&fixture, removed);

    fixture.runtime.want_claude();
    claude_runs(&fixture).await;
    let signed_in = fixture.runtime.signed_in_account().await.unwrap().unwrap();
    assert_eq!(signed_in.email, "a@example.com");
}

#[tokio::test]
async fn what_claude_keeps_goes_only_when_that_is_asked_for() {
    let fixture = with_both().ready().await;
    fixture.wait_for(is_done).await;
    in_linux(&fixture, |os| {
        os.signed_in_email = Some("a@example.com".into())
    });
    fixture.runtime.remove_claude(true).await.unwrap();
    in_linux(&fixture, |os| {
        assert!(
            os.claude_removals
                .iter()
                .all(|it| it["deletes_records"] == "yes")
        );
        assert_eq!(os.signed_in_email, None);
    });
}

/// Its download may just stall: nobody waits for that.
#[tokio::test(start_paused = true)]
async fn taking_claude_out_ends_an_install_under_way() {
    let fixture = with_both();
    in_linux(&fixture, |os| os.install_stalls = 1);
    let fixture = fixture.ready().await;
    let is_installing = |state: &InstanceState| {
        *state
            == InstanceState::Ready {
                provisioning: Provisioning::Running(ProvisionStep::ClaudeCode),
            }
    };
    fixture.wait_for(is_installing).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(is_installing(&fixture.state()) && installs(&fixture) == 1);
    let began = Instant::now();
    fixture.runtime.remove_claude(false).await.unwrap();
    assert!(
        began.elapsed() < Duration::from_secs(10),
        "{:?}",
        began.elapsed()
    );
    fixture.wait_for(is_done).await;
    in_linux(&fixture, |os| {
        assert_eq!(os.signals, ["KILL"]);
        assert!((os.provisioned, os.provisioned_without_claude) == (false, true));
    });
    tokio::time::sleep(Duration::from_secs(3600)).await;
    assert_eq!(installs(&fixture), 1);
}

/// Whether first-time setup stopped at the packages, which are still needed, or at a release of
/// Claude Code that does not exist.
#[tokio::test]
async fn a_setup_that_failed_over_claude_code_is_through_without_it() {
    let failing = Fixture::with(|spec| spec.has_codex = true);
    in_linux(&failing, |os| os.package_failures = 1);
    let unreleased = Fixture::with(|spec| {
        spec.has_codex = true;
        spec.claude_version = Some(ClaudeVersion::parse("2.1.998").unwrap());
    });
    in_linux(&unreleased, |os| {
        os.unreleased_claude_versions = vec!["2.1.998".into()];
    });
    for fixture in [failing, unreleased] {
        let fixture = fixture.ready().await;
        let settled = |state: &InstanceState| matches!(state, InstanceState::Ready { provisioning } if provisioning.is_settled());
        let state = fixture.wait_for(settled).await;
        assert!(!is_done(&state), "{state:?}");
        fixture.runtime.remove_claude(false).await.unwrap();
        fixture.wait_for(is_done).await;
        in_linux(&fixture, |os| {
            assert!(os.packages_installed);
            assert!((os.provisioned, os.provisioned_without_claude) == (false, true));
        });
    }
}

#[tokio::test]
async fn after_a_removal_that_failed_claude_can_be_put_back() {
    let fixture = with_both().ready().await;
    fixture.wait_for(is_done).await;
    in_linux(&fixture, |os| os.claude_removal_failures = 1);
    let failed = fixture.runtime.remove_claude(false).await;
    let Err(InstanceError::ClaudeNotRemoved { is_linked, reason }) = failed else {
        panic!("{failed:?}")
    };
    assert!(
        !is_linked && reason.ends_with("Input/output error"),
        "{reason}"
    );
    fixture.runtime.want_claude();
    claude_runs(&fixture).await;
    assert!(in_linux(&fixture, |os| os.provisioned));
    assert_eq!(installs(&fixture), 2);

    // Refused before anything was touched: nothing is installed anew then.
    in_linux(&fixture, |os| os.is_claude_folder_linked = true);
    let failed = fixture.runtime.remove_claude(true).await;
    assert!(
        matches!(
            failed,
            Err(InstanceError::ClaudeNotRemoved {
                is_linked: true,
                ..
            })
        ),
        "{failed:?}"
    );
    assert!(is_mounted(&fixture));
    fixture.runtime.want_claude();
    claude_runs(&fixture).await;
    assert!(in_linux(&fixture, |os| os.provisioned));
    assert_eq!(installs(&fixture), 2);
}

#[tokio::test]
async fn nothing_is_taken_out_of_a_linux_that_does_not_run() {
    let fixture = with_both().created().await;
    let refused = fixture.runtime.remove_claude(true).await;
    assert!(matches!(refused, Err(InstanceError::NotRunning)));
    assert!(fixture.runtime.has_claude());
}

/// Another apt may be busy for long: Claude Desktop cannot be opened any more, which is what
/// counts.
#[tokio::test]
async fn a_claude_desktop_that_cannot_be_uninstalled_is_only_warned_of() {
    let mut fixture = with_both().ready().await;
    fixture.wait_for(is_done).await;
    in_linux(&fixture, |os| {
        os.is_claude_desktop_installed = true;
        os.claude_desktop_removal_failures = 1;
    });
    fixture.runtime.remove_claude(false).await.unwrap();
    let warned = fixture.drain_events().into_iter().any(|event| {
        matches!(event, InstanceEvent::Warning(text) if text.starts_with("cannot remove Claude Desktop"))
    });
    assert!(warned);
}

const LONG: Duration = Duration::from_secs(3600);
const DESKTOP_INSTALL: &str = "# cm-desktop: install\n";

/// Waits until Linux was given `script`.
async fn asked(fixture: &Fixture, script: &str) {
    tokio::time::timeout(WAIT, async {
        while in_linux(fixture, |os| os.count(script)) == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect(script);
}

/// With both, while Google Chrome comes in the background, for which apt is busy that long.
async fn while_chrome_comes(takes: Duration) -> Fixture {
    let fixture = Fixture::with(|spec| {
        spec.has_codex = true;
        spec.guest_browser = true;
    });
    in_linux(&fixture, |os| os.chrome_install_time = takes);
    let fixture = fixture.ready().await;
    fixture.wait_for(is_done).await;
    asked(&fixture, "# cm-browser: install\n").await;
    fixture
}

async fn removal(fixture: &Fixture) -> Duration {
    let began = Instant::now();
    fixture.runtime.remove_claude(false).await.unwrap();
    began.elapsed()
}

#[tokio::test(start_paused = true)]
async fn nobody_waits_for_apt_where_claude_desktop_never_was() {
    let mut fixture = while_chrome_comes(LONG).await;
    let took = removal(&fixture).await;
    assert!(took < Duration::from_secs(10), "{took:?}");
    let warned = fixture.drain_events().into_iter().any(
        |event| matches!(event, InstanceEvent::Warning(text) if text.contains("Claude Desktop")),
    );
    assert!(!warned);
}

/// Neither one that waits for apt behind Google Chrome nor one that is being installed.
#[tokio::test(start_paused = true)]
async fn a_claude_desktop_on_its_way_does_not_turn_up_afterwards() {
    let waiting = while_chrome_comes(LONG).await;
    let under_way = with_both().ready().await;
    under_way.wait_for(is_done).await;
    in_linux(&under_way, |os| os.claude_desktop_install_time = LONG);
    let cases = [
        (waiting, "# cm-desktop: status\n", 0),
        (under_way, DESKTOP_INSTALL, 1),
    ];
    for (fixture, begins_with, installs) in cases {
        let assets = assets(&fixture);
        let mut shown = 0;
        let mut show = |_: DesktopProgress| shown += 1;
        let runtime = &fixture.runtime;
        let installing = runtime.install_desktop(&assets, DesktopApp::Claude, &mut show);
        let removing = async {
            asked(&fixture, begins_with).await;
            tokio::time::sleep(Duration::from_secs(5)).await;
            removal(&fixture).await
        };
        let (installed, took) = tokio::join!(installing, removing);
        assert!(
            matches!(installed, Err(InstanceError::NoClaude)),
            "{installed:?}"
        );
        assert!(shown > 0, "it was on its way");
        assert!(took < Duration::from_secs(10), "{took:?}");
        tokio::time::sleep(LONG * 2).await;
        in_linux(&fixture, |os| {
            assert!(!os.is_claude_desktop_installed);
            assert_eq!(os.count(DESKTOP_INSTALL), installs);
        });
    }
}

#[tokio::test(start_paused = true)]
async fn an_installed_claude_desktop_goes_once_apt_is_free() {
    let fixture = while_chrome_comes(Duration::from_secs(60)).await;
    in_linux(&fixture, |os| os.is_claude_desktop_installed = true);
    let took = removal(&fixture).await;
    assert!(took > Duration::from_secs(30), "{took:?}");
    assert!(took < Duration::from_secs(90), "{took:?}");
    assert!(in_linux(&fixture, |os| !os.is_claude_desktop_installed));
}

/// Its repository went first, and without that no update would ever come.
#[tokio::test]
async fn a_claude_desktop_that_stayed_gets_its_repository_back_with_claude() {
    let fixture = with_both().ready().await;
    fixture.wait_for(is_done).await;
    let assets = assets(&fixture);
    let runtime = &fixture.runtime;
    runtime
        .install_desktop(&assets, DesktopApp::Claude, &mut |_| {})
        .await
        .unwrap();
    in_linux(&fixture, |os| os.claude_desktop_removal_failures = 1);
    runtime.remove_claude(false).await.unwrap();
    in_linux(&fixture, |os| {
        assert!(os.is_claude_desktop_installed && os.is_claude_desktop_unlisted);
    });

    runtime.want_claude();
    claude_runs(&fixture).await;
    let mut shown = 0;
    let mut show = |_: DesktopProgress| shown += 1;
    runtime
        .install_desktop(&assets, DesktopApp::Claude, &mut show)
        .await
        .unwrap();
    assert!(shown > 0, "an installation, which waits its turn for apt");
    assert!(in_linux(&fixture, |os| !os.is_claude_desktop_unlisted));
}
