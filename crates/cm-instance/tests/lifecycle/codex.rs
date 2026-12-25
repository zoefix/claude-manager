//! The account's Codex, installed in the background and tried again after a failure. How that
//! goes along with Claude Code's setup is in `setup`, what a conversation finds in `service`, and
//! how a new release takes the place of an earlier one in `update`.

mod removal;
mod service;
mod setup;
mod update;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use cm_instance::testing::{FakeCodex, GuestOs};
use cm_instance::{
    CodexError, CodexInstall, InstanceError, InstanceEvent, InstanceState, StopCause, StopMode,
};
use tokio::time::Instant;

use crate::fixture::{Fixture, WAIT, accepting_socks, proxy_at};
use crate::is_done;

/// More than anything here takes. All tests but one run on a paused clock, which jumps over it.
const LONG: Duration = Duration::from_secs(60 * 60);
/// More than what waits for nothing takes.
const SOON: Duration = Duration::from_secs(1);

/// An account with a Codex, in a Linux that is as `prepare` leaves it.
fn with_codex(prepare: impl FnOnce(&mut GuestOs)) -> Fixture {
    let fixture = Fixture::new();
    prepare(&mut fixture.hypervisor.os.lock().unwrap());
    fixture.runtime.want_codex();
    fixture
}

fn in_linux<T>(fixture: &Fixture, look: impl FnOnce(&mut FakeCodex) -> T) -> T {
    look(&mut fixture.hypervisor.os.lock().unwrap().codex)
}

/// Codex's scripts so far, by name.
fn scripts(fixture: &Fixture) -> String {
    let os = fixture.hypervisor.os.lock().unwrap();
    os.codex_scripts().join(" ")
}

fn installs(fixture: &Fixture) -> usize {
    fixture.hypervisor.os.lock().unwrap().codex_runs("install")
}

fn holds(fixture: &Fixture) -> usize {
    fixture.runtime.activity().borrow().holds
}

fn install_state(fixture: &Fixture) -> CodexInstall {
    fixture.runtime.codex().borrow().clone()
}

fn is_downloading(install: &CodexInstall) -> bool {
    matches!(install, CodexInstall::Installing { percent: Some(_) })
}

fn is_ready(install: &CodexInstall) -> bool {
    matches!(install, CodexInstall::Ready { .. })
}

fn is_failed(install: &CodexInstall) -> bool {
    matches!(install, CodexInstall::Failed { .. })
}

async fn reaches(fixture: &Fixture, wanted: impl Fn(&CodexInstall) -> bool) -> CodexInstall {
    let mut install = fixture.runtime.codex();
    let reached = tokio::time::timeout(LONG, install.wait_for(wanted))
        .await
        .map(|reached| reached.unwrap().clone());
    reached.unwrap_or_else(|_| panic!("stuck at {:?}", *install.borrow()))
}

/// Waits until installing it failed for a reason with `words` in it, and answers that reason.
async fn failure(fixture: &Fixture, words: &str) -> String {
    let has_failed = |install: &CodexInstall| match install {
        CodexInstall::Failed { detail } => detail.contains(words),
        _ => false,
    };
    match reaches(fixture, has_failed).await {
        CodexInstall::Failed { detail } => detail,
        other => unreachable!("{other:?}"),
    }
}

/// What a conversation hears that cannot have Codex.
async fn refusal(fixture: &Fixture) -> CodexError {
    match fixture.runtime.codex_ready().await {
        Err(InstanceError::Codex(why)) => why,
        other => panic!("{other:?}"),
    }
}

async fn restart(fixture: &Fixture) {
    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
    fixture.runtime.ensure_ready().await.unwrap();
}

type History = Arc<Mutex<Vec<(Instant, CodexInstall)>>>;

/// Follows the installation in a task of its own: a test does not get its turn between two
/// states that follow each other at once.
fn history(fixture: &Fixture) -> History {
    let history = History::default();
    let mut install = fixture.runtime.codex();
    let seen = Arc::clone(&history);
    tokio::spawn(async move {
        loop {
            let now = install.borrow_and_update().clone();
            seen.lock().unwrap().push((Instant::now(), now));
            if install.changed().await.is_err() {
                return;
            }
        }
    });
    history
}

/// All of it so far, once that task has caught up.
async fn seen(history: &History) -> Vec<(Instant, CodexInstall)> {
    tokio::time::sleep(Duration::from_millis(10)).await;
    history.lock().unwrap().clone()
}

#[tokio::test(start_paused = true)]
async fn linux_does_not_stop_for_being_idle_while_codex_is_installed() {
    let fixture = with_codex(|os| {
        os.codex.install_failures = 4;
        os.codex.install_time = Duration::from_secs(600);
    });
    let limit = Duration::from_secs(60);
    fixture.runtime.set_idle_limit(Some(limit));
    let fixture = fixture.ready().await;
    // In the fourth pause, which alone is longer than that.
    tokio::time::sleep(Duration::from_secs(140)).await;
    assert_eq!((installs(&fixture), holds(&fixture)), (4, 1));
    reaches(&fixture, is_ready).await;
    assert_eq!(holds(&fixture), 0);
    let stopped = InstanceState::Stopped(StopCause::Idle);
    fixture
        .wait_for_within(LONG, |state| *state == stopped)
        .await;
    assert_eq!(fixture.hypervisor.launches(), 1);
}

#[tokio::test(start_paused = true)]
async fn six_failures_in_a_row_end_the_tries() {
    let fixture = with_codex(|os| os.codex.install_failures = u32::MAX);
    let history = history(&fixture);
    let mut fixture = fixture.ready().await;
    let why = failure(&fixture, "attempt 6 of 6").await;
    assert!(why.contains("resolve host"), "{why}");
    assert_eq!(holds(&fixture), 0);
    let failures: Vec<Instant> = seen(&history)
        .await
        .into_iter()
        .filter(|(_, install)| is_failed(install))
        .map(|(at, _)| at)
        .collect();
    let pauses: Vec<u64> = failures
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).as_secs())
        .collect();
    assert_eq!(pauses, [10, 20, 40, 80, 160]);
    let is_told = |event: &InstanceEvent| match event {
        InstanceEvent::Warning(said) => said.starts_with("cannot install Codex: "),
        _ => false,
    };
    let warnings = fixture.drain_events().into_iter().filter(is_told).count();
    assert_eq!(warnings, 6);

    tokio::time::sleep(LONG).await;
    assert_eq!(installs(&fixture), 6);
}

#[tokio::test(start_paused = true)]
async fn a_download_that_is_cut_off_goes_on_where_it_was() {
    let fixture = with_codex(|os| os.codex.cut_downloads = 2);
    let history = history(&fixture);
    let fixture = fixture.ready().await;
    reaches(&fixture, is_ready).await;
    assert_eq!(installs(&fixture), 3);
    let seen = seen(&history).await;
    let has_failed = seen.iter().any(|(_, install)| is_failed(install));
    assert!(!has_failed, "{seen:?}");
    let percents: Vec<u8> = seen
        .iter()
        .filter_map(|(_, install)| match install {
            CodexInstall::Installing { percent } => *percent,
            _ => None,
        })
        .collect();
    assert!(percents.len() > 2 && percents.is_sorted(), "{percents:?}");
}

/// In Linux it goes on: two at a time would write to the same files.
#[tokio::test(start_paused = true)]
async fn an_install_that_lost_its_connection_is_ended_before_the_next() {
    let fixture = with_codex(|os| {
        os.codex.install_time = Duration::from_secs(60);
        os.codex.lost_connections = 1;
    });
    let fixture = fixture.ready().await;
    reaches(&fixture, is_ready).await;
    let expected = "files stop install stop install files renew";
    assert_eq!(scripts(&fixture), expected);
}

/// In the pause before the next try, and after the last one.
#[tokio::test(start_paused = true)]
async fn after_a_failure_whoever_asks_gets_another_try_at_once() {
    for (failures, words) in [(1, "resolve host"), (6, "attempt 6 of 6")] {
        for is_conversation in [true, false] {
            let fixture = with_codex(|os| os.codex.install_failures = failures);
            let fixture = fixture.ready().await;
            failure(&fixture, words).await;
            let asked = Instant::now();
            if is_conversation {
                fixture.runtime.codex_ready().await.unwrap();
            } else {
                fixture.runtime.want_codex();
                reaches(&fixture, is_ready).await;
            }
            assert!(asked.elapsed() < SOON, "{:?}", asked.elapsed());
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_full_disk_is_told_and_not_tried_again_by_itself() {
    let fixture = with_codex(|os| os.codex.is_disk_full = true).ready().await;
    let why = failure(&fixture, "not enough disk space").await;
    assert_eq!(holds(&fixture), 0);
    tokio::time::sleep(LONG).await;
    assert_eq!(installs(&fixture), 1);

    assert_eq!(refusal(&fixture).await, CodexError::NotInstalled(why));
    assert_eq!(installs(&fixture), 2);
    in_linux(&fixture, |codex| codex.is_disk_full = false);
    fixture.runtime.codex_ready().await.unwrap();
}

/// On the real clock, as the proxy is a real socket.
#[tokio::test]
async fn a_proxy_that_works_again_brings_another_try() {
    let proxy = accepting_socks().await;
    let fixture = Fixture::with(|spec| spec.proxy = Some(proxy_at(proxy)));
    in_linux(&fixture, |codex| codex.is_disk_full = true);
    fixture.runtime.want_codex();
    let fixture = fixture.ready().await;
    let recovery = async {
        failure(&fixture, "not enough disk space").await;
        in_linux(&fixture, |codex| codex.is_disk_full = false);
        fixture.runtime.net().probe().await.unwrap();
        reaches(&fixture, is_ready).await;
    };
    tokio::time::timeout(WAIT, recovery).await.unwrap();
    assert_eq!(installs(&fixture), 2);
}

/// Only the second time counts: they are written once more after the install anyway.
#[tokio::test(start_paused = true)]
async fn files_that_cannot_be_written_are_a_failure_too() {
    let fixture = with_codex(|os| os.codex.file_failures = 2).ready().await;
    failure(&fixture, "cannot write /etc/codex/config.toml").await;
    assert!(is_done(&fixture.state()), "{:?}", fixture.state());
    fixture.runtime.codex_ready().await.unwrap();
    let expected = "files stop install files files start";
    assert_eq!(scripts(&fixture), expected);
}

#[tokio::test(start_paused = true)]
async fn an_install_that_linux_stops_under_comes_again_at_the_next_boot() {
    let fixture = with_codex(|os| os.codex.install_time = LONG).ready().await;
    reaches(&fixture, is_downloading).await;
    let runtime = &fixture.runtime;
    let (waited, stopped) = tokio::join!(runtime.codex_ready(), runtime.stop(StopMode::Graceful));
    stopped.unwrap();
    assert!(
        matches!(waited, Err(InstanceError::NotRunning)),
        "{waited:?}"
    );
    assert_eq!(install_state(&fixture), CodexInstall::Waiting);
    assert_eq!(holds(&fixture), 0);

    in_linux(&fixture, |codex| codex.install_time = Duration::ZERO);
    fixture.runtime.ensure_ready().await.unwrap();
    reaches(&fixture, is_ready).await;
    assert_eq!(installs(&fixture), 2);
}
