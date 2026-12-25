//! Codex and first-time setup: neither notices the other, and an account without a Codex has
//! nothing of it.

use std::time::Duration;

use cm_instance::testing::{CODEX_VERSION, GuestOs};
use cm_instance::{
    CodexError, CodexInstall, InstanceState, ProvisionStep, Provisioning, SessionCommand,
};
use cm_model::ClaudeVersion;
use tokio::time::Instant;

use super::{
    LONG, SOON, history, holds, install_state, is_downloading, is_ready, reaches, refusal, restart,
    scripts, seen, with_codex,
};
use crate::fixture::{Fixture, collect};
use crate::is_done;

/// A script by its first line, without what differs between accounts, and its number of lines.
type Kind = (String, usize);

fn kind(script: &str) -> Kind {
    let first = script.lines().next().unwrap_or_default();
    // What is quoted there is the name of the Linux user.
    let fixed: String = first.split('\'').step_by(2).collect();
    let fixed = fixed.replace(|it: char| it.is_ascii_digit(), "");
    (fixed, script.lines().count())
}

/// What a first boot and the setup after it go through.
#[derive(Debug, PartialEq)]
struct Setup {
    steps: Vec<ProvisionStep>,
    in_order: Vec<Kind>,
    /// Those that come beside the others, at any moment.
    beside: Vec<Kind>,
}

/// Sets Linux up and starts Claude Code there; tells what that took but for Codex's scripts.
async fn set_up(fixture: &Fixture) -> Setup {
    const BESIDE: [&str; 3] = ["# cm-upkeep", "# cm-memory: ", "# cm-desktop: "];
    let mut state = fixture.runtime.state();
    let steps = tokio::spawn(async move {
        let mut steps = Vec::new();
        loop {
            match &*state.borrow_and_update() {
                InstanceState::Ready {
                    provisioning: Provisioning::Running(step),
                } => steps.push(*step),
                InstanceState::Ready {
                    provisioning: Provisioning::Done,
                } => return steps,
                _ => {}
            }
            state.changed().await.unwrap();
        }
    });
    fixture.runtime.create().await.unwrap();
    fixture.runtime.ensure_ready().await.unwrap();
    let claude = SessionCommand::Claude(vec!["--version".into()]);
    let (output, ..) = collect(fixture.session(claude, true).await).await;
    assert_eq!(output, b"claude --version\n");
    let steps = steps.await.unwrap();
    tokio::time::sleep(SOON).await;

    let os = fixture.hypervisor.os.lock().unwrap();
    let (mut beside, in_order): (Vec<Kind>, Vec<Kind>) = os
        .scripts
        .iter()
        .filter(|script| !script.contains("# cm-codex: "))
        .map(|script| kind(script))
        .partition(|(first, _)| BESIDE.iter().any(|it| first.starts_with(it)));
    beside.sort();
    Setup {
        steps,
        in_order,
        beside,
    }
}

#[tokio::test(start_paused = true)]
async fn codex_comes_after_claude_code_and_tells_how_far_it_is() {
    let fixture = with_codex(|_| {});
    let history = history(&fixture);
    let fixture = fixture.ready().await;
    reaches(&fixture, is_ready).await;
    assert!(is_done(&fixture.state()), "{:?}", fixture.state());
    assert_eq!(scripts(&fixture), "files stop install files renew");
    {
        let os = fixture.hypervisor.os.lock().unwrap();
        let position = |needle: &str| os.scripts.iter().position(|it| it.contains(needle));
        let set_up = position("> /var/lib/cm/provisioned").unwrap();
        assert!(set_up < position("# cm-codex: install\n").unwrap());
        assert!(os.codex.has_launcher);
        assert_eq!(os.codex.service, None, "nobody needs it yet");
    }

    let states: Vec<CodexInstall> = seen(&history).await.into_iter().map(|it| it.1).collect();
    let [
        CodexInstall::Waiting,
        meanwhile @ ..,
        CodexInstall::Ready { version },
    ] = states.as_slice()
    else {
        panic!("{states:?}")
    };
    assert_eq!(version, CODEX_VERSION);
    assert!(meanwhile.iter().any(is_downloading), "{states:?}");
    let is_installing = |it: &CodexInstall| matches!(it, CodexInstall::Installing { .. });
    assert!(meanwhile.iter().all(is_installing), "{states:?}");
}

#[tokio::test(start_paused = true)]
async fn without_a_network_claude_code_is_set_up_as_if_there_were_no_codex() {
    let fixture = with_codex(|os| os.codex.install_failures = u32::MAX);
    let offline = set_up(&fixture).await;
    assert_eq!(offline, set_up(&Fixture::new()).await);
    assert_eq!(
        offline.steps,
        [
            ProvisionStep::System,
            ProvisionStep::Packages,
            ProvisionStep::ClaudeCode
        ]
    );

    // Nor does a Codex conversation wait for the tries to come.
    let asked = Instant::now();
    let refusal = refusal(&fixture).await;
    assert!(
        matches!(&refusal, CodexError::NotInstalled(why) if why.contains("resolve host")),
        "{refusal:?}"
    );
    assert!(asked.elapsed() < SOON, "{:?}", asked.elapsed());
}

#[tokio::test(start_paused = true)]
async fn an_account_without_codex_runs_nothing_of_it() {
    let fixture = Fixture::new().ready().await;
    fixture.wait_for(is_done).await;
    let asked = Instant::now();
    let refusal = refusal(&fixture).await;
    assert!(
        matches!(refusal, CodexError::NotInstalled(_)),
        "{refusal:?}"
    );
    assert!(asked.elapsed() < SOON, "{:?}", asked.elapsed());
    fixture
        .runtime
        .set_environment("Asia/Tokyo", "ja_JP.UTF-8")
        .await
        .unwrap();
    restart(&fixture).await;
    tokio::time::sleep(LONG).await;
    assert_eq!(scripts(&fixture), "");
    assert_eq!(install_state(&fixture), CodexInstall::Waiting);
    assert_eq!(holds(&fixture), 0);
}

/// Its download may stall, or fail time after time.
#[tokio::test(start_paused = true)]
async fn claude_code_has_the_connection_to_itself_for_three_minutes_at_most() {
    let troubles: [fn(&mut GuestOs); 2] =
        [|os| os.install_stalls = 2, |os| os.install_failures = 6];
    for trouble in troubles {
        let fixture = with_codex(trouble).ready().await;
        let began = Instant::now();
        tokio::time::sleep(Duration::from_secs(175)).await;
        assert_eq!(scripts(&fixture), "files");
        reaches(&fixture, is_ready).await;
        let waited = began.elapsed();
        assert!((180..185).contains(&waited.as_secs()), "{waited:?}");
        assert!(!is_done(&fixture.state()));
    }
}

/// Whether over its packages or over the release Claude Code is held to.
#[tokio::test(start_paused = true)]
async fn codex_does_not_wait_for_a_setup_that_failed() {
    let without_packages = with_codex(|os| os.package_failures = 1);
    let held_to = ClaudeVersion::parse("2.1.998").unwrap();
    let without_release = Fixture::with(|spec| spec.claude_version = Some(held_to));
    without_release
        .hypervisor
        .os
        .lock()
        .unwrap()
        .unreleased_claude_versions = vec!["2.1.998".into()];
    without_release.runtime.want_codex();
    for fixture in [without_packages, without_release] {
        let fixture = fixture.ready().await;
        let began = Instant::now();
        fixture.runtime.codex_ready().await.unwrap();
        assert!(began.elapsed() < SOON, "{:?}", began.elapsed());
        let InstanceState::Ready { provisioning } = fixture.state() else {
            panic!("{:?}", fixture.state())
        };
        assert!(
            provisioning.is_settled() && provisioning != Provisioning::Done,
            "{provisioning:?}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn an_account_that_has_a_codex_gets_it_without_being_asked_for_it() {
    let fixture = Fixture::with(|spec| spec.has_codex = true).ready().await;
    reaches(&fixture, is_ready).await;
    assert_eq!(scripts(&fixture), "files stop install files renew");
}
