//! A conversation that the daemon takes up again by itself, in an account that stops meanwhile,
//! and one that the account does not let begin.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use cm_proto::chat::ChatEndReason;
use cm_proto::{ApiError, ChatHostEndedBy, ChatHostRole, ChatHostState, ErrorCode, NoticeCode};
use tokio::time::{sleep, timeout};

use super::super::config::{LaunchChoice, LaunchStart, Rebuild, RunnerConfig};
use super::super::{Generation, RoleOpener, RoleSpec, spawn};
use super::RunnerExit;
use crate::chat::handle::RunnerStart;
use crate::chat::recovery::{self, Breakage, Recovery, RecoveryPolicy};
use crate::chat_host::fixture::{self, HostFixture};
use crate::chat_host::{Host, HostHold, Owned};

const SESSION: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
/// How long it waits to be taken up again.
const DELAY: Duration = Duration::from_secs(5);
const SECOND: Duration = Duration::from_secs(1);
/// Longer than anything a test waits for.
const PATIENCE: Duration = Duration::from_secs(120);

/// What becomes of a bridge opened in an account.
type Open = fn(&Account, &Host) -> Result<Owned, ApiError>;

fn runs(_: &Account, host: &Host) -> Result<Owned, ApiError> {
    Ok(fixture::owned_bridge(host).0)
}

fn is_refused(_: &Account, host: &Host) -> Result<Owned, ApiError> {
    let refused = ApiError::internal("the account has no more room");
    Ok(fixture::refused_bridge(host, refused))
}

/// The account stopped after it was asked whether it is up.
fn comes_too_late(account: &Account, host: &Host) -> Result<Owned, ApiError> {
    account.stop(NoticeCode::InstanceStopping);
    let refused = ApiError::new(ErrorCode::InstanceNotRunning, "the account is not running");
    Ok(fixture::refused_bridge(host, refused))
}

/// Refused before anything is opened for it, as while nobody is signed in or its folder is gone.
fn is_turned_away(_: &Account, _: &Host) -> Result<Owned, ApiError> {
    Err(ApiError::new(ErrorCode::AuthRequired, "sign in first"))
}

struct Account {
    open: Open,
    down: Mutex<Option<NoticeCode>>,
    bridges: AtomicUsize,
}

impl Account {
    fn new(open: Open) -> Arc<Self> {
        Arc::new(Self {
            open,
            down: Mutex::default(),
            bridges: AtomicUsize::new(0),
        })
    }

    fn stop(&self, why: NoticeCode) {
        *self.down.lock().unwrap() = Some(why);
    }

    /// How many bridges were opened in it.
    fn bridges(&self) -> usize {
        self.bridges.load(Ordering::Relaxed)
    }
}

#[async_trait]
impl RoleOpener for Account {
    async fn open(
        &self,
        host: &Arc<Host>,
        role: ChatHostRole,
        _: RoleSpec,
    ) -> Result<Owned, ApiError> {
        assert_eq!(
            role,
            ChatHostRole::Bridge,
            "no bridge said that it is ready"
        );
        self.bridges.fetch_add(1, Ordering::Relaxed);
        (self.open)(self, host)
    }

    fn account_down(&self, _: &Host) -> Option<NoticeCode> {
        *self.down.lock().unwrap()
    }
}

fn start(
    host: &Arc<Host>,
    account: &Arc<Account>,
    rebuild: Option<Rebuild>,
    hold: Option<HostHold>,
) -> Generation {
    start_within(RecoveryPolicy::default(), host, account, rebuild, hold)
}

fn start_within(
    policy: RecoveryPolicy,
    host: &Arc<Host>,
    account: &Arc<Account>,
    rebuild: Option<Rebuild>,
    hold: Option<HostHold>,
) -> Generation {
    let resumed = LaunchStart::Resume {
        session: SESSION.to_owned(),
    };
    let mut config = RunnerConfig::new(resumed, LaunchChoice::default());
    config.rebuild = rebuild;
    let start = RunnerStart {
        host: Arc::clone(host),
        opener: Arc::clone(account) as Arc<dyn RoleOpener>,
        config,
    };
    spawn(start, Arc::new(Recovery::new(policy)), hold, None).unwrap()
}

/// A conversation whose bridge ended, which waits to be taken up again.
struct Waiting {
    fixture: HostFixture,
    account: Arc<Account>,
    runner: Generation,
}

impl Waiting {
    fn new(open: Open) -> Self {
        Self::within(RecoveryPolicy::default(), open)
    }

    fn within(policy: RecoveryPolicy, open: Open) -> Self {
        let fixture = fixture::host();
        let host = &fixture.host;
        let account = Account::new(open);
        let hold = host.hold();
        fixture::end_bridge(host, fixture::bridge(host), None);
        host.set_recovery(Some(recovery::rebuilding(Breakage::BridgeEnded, 1)));
        let rebuild = Rebuild {
            cause: Breakage::BridgeEnded,
            delay: DELAY,
            stand_in: None,
            was_answering: false,
            is_given_up: false,
        };
        let runner = start_within(policy, host, &account, Some(rebuild), hold);
        Self {
            fixture,
            account,
            runner,
        }
    }

    fn host(&self) -> &Arc<Host> {
        &self.fixture.host
    }

    /// The conversation ends, and its host with it, for `ended_by`.
    async fn ends(&self, ended_by: ChatHostEndedBy) -> Option<ChatEndReason> {
        let host = self.host();
        let ended = timeout(PATIENCE, host.until_ended()).await;
        ended.expect("its host ends");
        let view = host.view();
        assert_eq!(view.state, ChatHostState::Ended { ended_by });
        assert_eq!(view.recovery, None, "it does not come back any more");
        let mut status = self.runner.status.subscribe();
        let over = timeout(PATIENCE, status.wait_for(|status| status.ended.is_some()));
        over.await.expect("it is told").unwrap().ended
    }
}

#[tokio::test(start_paused = true)]
async fn it_ends_with_an_account_that_stopped_while_it_waited() {
    for (why, ended_by) in [
        (
            NoticeCode::InstanceStopping,
            ChatHostEndedBy::InstanceStopping,
        ),
        // After the restart the app goes on with it by itself.
        (NoticeCode::DaemonStopping, ChatHostEndedBy::DaemonRestarted),
    ] {
        let waiting = Waiting::new(runs);
        waiting.account.stop(why);
        sleep(DELAY - SECOND).await;
        assert!(
            waiting.host().is_steady(),
            "the account may be back by then"
        );
        let ended = waiting.ends(ended_by).await;
        assert_eq!(ended, Some(ChatEndReason::Exited), "as with any stop");
        assert_eq!(waiting.account.bridges(), 0, "opening one starts it");
    }
}

#[tokio::test(start_paused = true)]
async fn it_ends_with_an_account_that_stops_before_its_bridge_runs() {
    let waiting = Waiting::new(comes_too_late);
    let ended = waiting.ends(ChatHostEndedBy::InstanceStopping).await;
    assert_eq!(ended, Some(ChatEndReason::Exited));
    assert_eq!(waiting.account.bridges(), 1);
}

#[tokio::test(start_paused = true)]
async fn it_comes_back_in_an_account_that_is_up() {
    let waiting = Waiting::new(runs);
    sleep(DELAY + SECOND).await;
    assert_eq!(waiting.account.bridges(), 1);
    assert!(waiting.host().is_steady());
    assert_eq!(waiting.host().lock().holds, 0, "its bridge keeps the host");
}

#[tokio::test(start_paused = true)]
async fn one_whose_bridge_is_refused_in_an_account_that_is_up_ends_by_itself() {
    let waiting = Waiting::new(is_refused);
    let ended = waiting.ends(ChatHostEndedBy::Exited).await;
    assert_eq!(ended, Some(ChatEndReason::Failed));
}

#[tokio::test(start_paused = true)]
async fn one_that_a_person_opens_starts_whatever_its_account_is_at() {
    let fixture = fixture::empty();
    let account = Account::new(runs);
    account.stop(NoticeCode::InstanceStopping);
    let _runner = start(&fixture.host, &account, None, None);
    sleep(SECOND).await;
    assert_eq!(account.bridges(), 1);
    assert!(fixture.host.is_steady());
}

#[tokio::test(start_paused = true)]
async fn the_host_of_one_that_was_turned_away_ends_and_says_why() {
    let fixture = fixture::empty();
    let host = &fixture.host;
    let runner = start(host, &Account::new(is_turned_away), None, None);
    let ended = timeout(PATIENCE, host.until_ended()).await;
    ended.expect("its host ends");
    let ended_by = ChatHostEndedBy::Exited;
    assert_eq!(host.view().state, ChatHostState::Ended { ended_by });
    let why = host.bridge_failure().map(|error| error.code);
    assert_eq!(why, Some(ErrorCode::AuthRequired));
    // All that who started it without a tab hears: a crew, a plugin, a phone.
    let status = runner.status.borrow().clone();
    assert_eq!(status.ended, Some(ChatEndReason::Failed));
    assert_eq!(status.refused, None);
}

#[tokio::test(start_paused = true)]
async fn one_on_its_way_back_that_was_turned_away_is_tried_again() {
    let mut waiting = Waiting::new(is_turned_away);
    let stopped = timeout(PATIENCE, &mut waiting.runner.task).await;
    let exit = stopped.expect("it stops").unwrap();
    assert!(matches!(
        exit,
        RunnerExit::Broken {
            cause: Breakage::StartFailed,
            ..
        }
    ));
    assert!(waiting.host().is_steady(), "kept for the next runner");
    assert_eq!(waiting.host().bridge_failure(), None);
    assert_eq!(waiting.runner.status.borrow().ended, None);
}

#[tokio::test(start_paused = true)]
async fn one_turned_away_for_good_leaves_what_ran_in_its_host_as_it_is() {
    let no_more = RecoveryPolicy {
        max_rebuilds: 0,
        ..RecoveryPolicy::default()
    };
    let waiting = Waiting::within(no_more, is_turned_away);
    let host = waiting.host();
    fixture::terminal(host, 80, 24);
    let mut status = waiting.runner.status.subscribe();
    let over = timeout(PATIENCE, status.wait_for(|status| status.ended.is_some()));
    over.await.expect("it ends").unwrap();
    sleep(SECOND).await;
    assert_eq!(host.bridge_failure(), None, "its bridge did run");
    assert!(host.lock().is_live(), "and its terminal still does");
}
