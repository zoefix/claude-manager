//! Stop deadlines with simulated accounts: each account is forced on its own budget, with
//! the time Claude Desktop gets to end added to it, and a forced stop cuts a running graceful
//! one short.

use std::sync::Arc;
use std::time::Duration;

use cm_instance::DesktopButtons;
use cm_model::Preferences;
use cm_proto::InstanceState;
use tokio::sync::{RwLock, watch};
use tokio::time::Instant;

use super::tests::instance;
use super::{ActorContext, InstanceHandle, InstanceRegistry};
use crate::children::ChildRegistry;
use crate::events::EventBus;
use crate::options::Timing;
use crate::runtime::{Account, Runtime, SessionIo};

pub(super) const STOP_TIMEOUT: Duration = Duration::from_secs(15);
/// What a simulated account with Claude Desktop open adds, as a real one does.
const DESKTOP_END_TIME: Duration = Duration::from_secs(15);

pub(super) fn registry(dir: &std::path::Path) -> InstanceRegistry {
    let timing = Timing::default();
    InstanceRegistry::new(ActorContext {
        events: EventBus::new(),
        auth: crate::auth::Auth::unchecked(),
        runtime: Ok(Arc::new(Runtime::simulated(
            timing.fake_step,
            ChildRegistry::new(dir.to_owned()),
        ))),
        preferences: watch::channel(Preferences::default()).1,
        idle_unit: timing.idle_unit,
        stop_timeout: STOP_TIMEOUT,
        lifecycle: RwLock::default(),
        desktop: Default::default(),
        regions: crate::region::Regions::new(timing.region),
    })
}

/// A running simulated account whose graceful stop takes `takes`.
pub(super) async fn running(registry: &InstanceRegistry, takes: Duration) -> InstanceHandle {
    let handle = registry.spawn(instance());
    handle.start(true).await.unwrap();
    match handle.account() {
        Some(Account::Fake(account)) => account.set_stop_time(takes),
        _ => panic!("a simulated account"),
    }
    handle
}

/// Whether the account's last stop was forced before it finished.
fn was_forced(handle: &InstanceHandle) -> bool {
    match handle.account() {
        Some(Account::Fake(account)) => account.was_forced(),
        _ => panic!("a simulated account"),
    }
}

async fn open_desktop(handle: &InstanceHandle) -> SessionIo {
    let io = handle
        .account()
        .unwrap()
        .open_desktop(cm_proto::DesktopApp::Claude, DesktopButtons::Hidden)
        .await
        .unwrap();
    assert_eq!(
        handle.account().unwrap().extra_stop_time(),
        DESKTOP_END_TIME
    );
    io
}

#[tokio::test(start_paused = true)]
async fn a_slow_account_does_not_force_one_whose_claude_desktop_is_ending() {
    let dir = tempfile::TempDir::new().unwrap();
    let registry = registry(dir.path());
    let takes = STOP_TIMEOUT + Duration::from_secs(5);
    let slow = running(&registry, takes).await;
    let desktop = running(&registry, takes).await;
    let _desktop = open_desktop(&desktop).await;

    let started = Instant::now();
    registry.shutdown_all(STOP_TIMEOUT).await;
    assert!(was_forced(&slow), "the slow one ran out of its own time");
    assert!(
        !was_forced(&desktop),
        "the one with Claude Desktop had {DESKTOP_END_TIME:?} more"
    );
    let took = started.elapsed();
    assert!(
        (takes..takes + Duration::from_secs(1)).contains(&took),
        "{took:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn an_account_with_claude_desktop_is_forced_once_its_longer_budget_runs_out() {
    let dir = tempfile::TempDir::new().unwrap();
    let registry = registry(dir.path());
    let handle = running(&registry, Duration::from_secs(3600)).await;
    let _desktop = open_desktop(&handle).await;

    let started = Instant::now();
    let status = handle.stop(false).await.unwrap();
    assert_eq!(status.state, InstanceState::Stopped);
    assert!(was_forced(&handle));
    let took = started.elapsed();
    let budget = STOP_TIMEOUT + DESKTOP_END_TIME;
    assert!(
        (budget..budget + Duration::from_secs(1)).contains(&took),
        "{took:?}"
    );
    registry.shutdown_all(STOP_TIMEOUT).await;
}

#[tokio::test(start_paused = true)]
async fn a_forced_stop_cuts_a_running_graceful_one_short() {
    let dir = tempfile::TempDir::new().unwrap();
    let registry = registry(dir.path());
    let handle = running(&registry, Duration::from_secs(3600)).await;

    let started = Instant::now();
    let graceful = handle.stop(false);
    let forced = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        handle.stop(true).await
    };
    let (graceful, forced) = tokio::join!(graceful, forced);
    assert_eq!(graceful.unwrap().state, InstanceState::Stopped);
    assert_eq!(forced.unwrap().state, InstanceState::Stopped);
    assert!(was_forced(&handle));
    let took = started.elapsed();
    assert!(
        took < Duration::from_secs(2),
        "not after the {STOP_TIMEOUT:?} budget: {took:?}"
    );
    registry.shutdown_all(STOP_TIMEOUT).await;
}
