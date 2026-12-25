//! How long a change of an account's settings waits for the account, what clients hear last, and
//! whether a change during a start waits for the next one.

use std::time::Duration;

use cm_model::Instance;
use cm_proto::{BootPhase, Event, InstanceState, InstanceView, SetupState};
use tokio::time::Instant;

use super::stop_tests::{STOP_TIMEOUT, registry, running};
use super::tests::instance;
use super::{CATCH_UP, InstanceHandle};
use crate::runtime::Account;

/// Gives the account more memory, which only a start takes; it takes `takes` over the change.
fn change(handle: &InstanceHandle, takes: Duration) {
    match handle.account() {
        Some(Account::Fake(account)) => account.slow_changes(takes),
        _ => panic!("a simulated account"),
    }
    let mut changed = instance();
    changed.resources.memory_mib *= 2;
    handle.config_changed(changed, true);
}

#[tokio::test(start_paused = true)]
async fn an_account_that_does_not_answer_holds_a_change_up_for_a_moment_only() {
    let dir = tempfile::TempDir::new().unwrap();
    let registry = registry(dir.path());
    let handle = running(&registry, Duration::ZERO).await;
    // Once it is set up, only the change makes the account tell its status.
    let mut status = handle.watch_status();
    status
        .wait_for(|status| status.setup == Some(SetupState::Done))
        .await
        .unwrap();
    let mut events = registry.context.events.subscribe();

    let started = Instant::now();
    change(&handle, Duration::from_secs(60));
    handle.caught_up().await;
    let took = started.elapsed();
    assert!((CATCH_UP..CATCH_UP * 2).contains(&took), "{took:?}");
    assert!(!handle.status().pending_restart);

    // Clients hear of it once the account did.
    let is_told = async {
        while !matches!(
            events.recv().await.unwrap(),
            Event::InstanceStatus(changed) if changed.status.pending_restart
        ) {}
    };
    let told = tokio::time::timeout(Duration::from_secs(120), is_told).await;
    assert!(told.is_ok());
    registry.shutdown_all(STOP_TIMEOUT).await;
}

#[tokio::test(start_paused = true)]
async fn a_change_does_not_wait_for_an_account_that_is_stopping() {
    let dir = tempfile::TempDir::new().unwrap();
    let registry = registry(dir.path());
    let handle = running(&registry, Duration::from_secs(10)).await;
    let mut status = handle.watch_status();
    let stop = tokio::spawn(async move { handle.stop(false).await });
    status
        .wait_for(|status| status.state == InstanceState::Stopping)
        .await
        .unwrap();

    let handle = registry.all().remove(0);
    let started = Instant::now();
    change(&handle, Duration::ZERO);
    handle.caught_up().await;
    assert_eq!(started.elapsed(), Duration::ZERO);
    assert_eq!(handle.status().state, InstanceState::Stopping);
    stop.await.unwrap().unwrap();
}

#[tokio::test(start_paused = true)]
async fn the_last_word_on_a_changed_account_is_its_newest_status() {
    let dir = tempfile::TempDir::new().unwrap();
    let registry = registry(dir.path());
    let handle = running(&registry, Duration::ZERO).await;
    let (id, _) = registry.all_with_ids().remove(0);

    // Read before the account took the change in, and told after.
    let before = handle.status();
    change(&handle, Duration::ZERO);
    handle.caught_up().await;
    let mut events = registry.context.events.subscribe();
    registry.tell_changed(&InstanceView {
        instance: Instance { id, ..instance() },
        status: before,
        proxy_hidden: false,
        managed: false,
    });
    let mut last = None;
    while let Ok(event) = events.try_recv() {
        match event {
            Event::InstanceChanged(view) => last = Some(view.status),
            Event::InstanceStatus(changed) => last = Some(changed.status),
            _ => {}
        }
    }
    let last = last.unwrap();
    assert!(last.pending_restart);
    assert_eq!(last, handle.status());
    registry.shutdown_all(STOP_TIMEOUT).await;
}

/// Whether a change made while the account's start is at `phase` waits for a restart: as soon as
/// the account took it in, and once it runs.
async fn waits_when_made_at(phase: BootPhase) -> (bool, bool) {
    let dir = tempfile::TempDir::new().unwrap();
    let registry = registry(dir.path());
    let handle = registry.spawn(instance());
    let mut status = handle.watch_status();
    handle.start(false).await.unwrap();
    status
        .wait_for(|status| status.state == InstanceState::Starting { phase })
        .await
        .unwrap();
    change(&handle, Duration::ZERO);
    handle.caught_up().await;
    let at_once = handle.status().pending_restart;
    let running = handle.start(true).await.unwrap();
    assert_eq!(running.state, InstanceState::Running);
    registry.shutdown_all(STOP_TIMEOUT).await;
    (at_once, running.pending_restart)
}

#[tokio::test(start_paused = true)]
async fn a_start_that_has_yet_to_take_the_settings_takes_a_change() {
    let waits = waits_when_made_at(BootPhase::CheckingProxy).await;
    assert_eq!(waits, (false, false));
}

#[tokio::test(start_paused = true)]
async fn a_change_after_a_start_took_the_settings_waits_for_the_next() {
    let waits = waits_when_made_at(BootPhase::WaitingForLinux).await;
    assert_eq!(waits, (true, true));
}
