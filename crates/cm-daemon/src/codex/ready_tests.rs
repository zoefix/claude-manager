//! Bringing an account to its Codex, with simulated accounts.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use cm_instance::{CodexError, CodexInstall};
use cm_proto::{ErrorCode, InstanceState};
use tempfile::TempDir;

use super::*;
use crate::instance::{InstanceRegistry, fixtures};
use crate::monitoring::seat_hash;
use crate::runtime::{Account, FakeAccount};
use crate::seat_copies::Restricted;

const STOP_TIMEOUT: Duration = Duration::from_secs(5);

struct Setup {
    registry: InstanceRegistry,
    instance: Instance,
    handle: InstanceHandle,
    _dir: TempDir,
}

impl Setup {
    fn new(change: impl FnOnce(&mut Instance)) -> Self {
        let dir = TempDir::new().unwrap();
        let registry = fixtures::registry(dir.path());
        let mut instance = fixtures::instance();
        instance.has_codex = true;
        change(&mut instance);
        Self {
            handle: registry.spawn(instance.clone()),
            registry,
            instance,
            _dir: dir,
        }
    }

    async fn reach(&self) -> Result<(), ApiError> {
        self.reach_in(None).await
    }

    async fn reach_in(&self, folder: Option<&str>) -> Result<(), ApiError> {
        reach(&self.instance, &self.handle, &Auth::unchecked(), folder).await
    }

    fn state(&self) -> InstanceState {
        self.handle.status().state
    }

    fn account(&self) -> &Arc<FakeAccount> {
        match self.handle.account() {
            Some(Account::Fake(account)) => account,
            _ => panic!("a simulated account"),
        }
    }

    /// Codex cannot be used in it for `trouble` from now on.
    fn break_codex(&self, trouble: Option<CodexError>) {
        self.account().break_codex(trouble);
    }

    async fn end(self) {
        self.registry.shutdown_all(STOP_TIMEOUT).await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_stopped_account_starts_and_waits_for_its_codex() {
    let setup = Setup::new(|_| {});
    setup.reach().await.unwrap();
    assert_eq!(setup.state(), InstanceState::Running);
    let install = setup.handle.account().unwrap().codex_install();
    assert!(matches!(*install.borrow(), CodexInstall::Ready { .. }));
    setup.reach().await.unwrap();
    setup.end().await;
}

#[tokio::test(start_paused = true)]
async fn linux_hears_where_a_conversation_is_about_to_open() {
    let setup = Setup::new(|_| {});
    setup.reach().await.unwrap();
    setup.reach_in(Some("/work/app")).await.unwrap();
    assert_eq!(setup.account().codex_opens_in(), ["/work/app"]);
    setup.end().await;
}

#[tokio::test(start_paused = true)]
async fn an_account_without_codex_is_refused_at_once_and_stays_as_it_is() {
    let setup = Setup::new(|instance| instance.has_codex = false);
    let status = setup.handle.watch_status();
    let refused = setup.reach().await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ProviderMissing);
    assert_eq!(refused.param("provider"), Some("Codex"));
    assert!(!status.has_changed().unwrap(), "nothing began to start");
    setup.end().await;
}

#[tokio::test(start_paused = true)]
async fn one_that_may_not_start_is_refused_before_it_does() {
    let setup = Setup::new(|_| {});
    let status = setup.handle.watch_status();
    let auth = Auth::unchecked();
    let (id, seat, salt) = (setup.instance.id, "seat@example.com", "00ff");
    let restricted = Restricted::new(salt.into(), [seat_hash(salt, seat)].into());
    auth.copies().set_restricted(restricted);
    auth.copies().watch(id, Some(seat.into()));
    let reached = reach(&setup.instance, &setup.handle, &auth, None).await;
    assert_eq!(reached.unwrap_err().code, ErrorCode::AccountCopyRestricted);
    assert!(!status.has_changed().unwrap(), "nothing began to start");
    setup.end().await;
}

#[tokio::test(start_paused = true)]
async fn an_account_that_does_not_start_says_why() {
    let setup = Setup::new(|instance| instance.proxy_id = None);
    let refused = setup.reach().await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ProxyNotSet);
    setup.end().await;
}

#[tokio::test(start_paused = true)]
async fn one_that_is_stopped_meanwhile_stays_stopped() {
    // While Linux comes up, and while Codex is installed in it.
    for is_up in [false, true] {
        let setup = Setup::new(|_| {});
        let mut status = setup.handle.watch_status();
        let stops = async {
            let under_way = status.wait_for(|status| match status.state {
                InstanceState::Starting { .. } => !is_up,
                InstanceState::Running => is_up,
                _ => false,
            });
            under_way.await.unwrap();
            setup.handle.stop(false).await.unwrap();
        };
        let (reached, ()) = tokio::join!(setup.reach(), stops);
        let refused = reached.unwrap_err();
        assert_eq!(refused.code, ErrorCode::InstanceNotRunning, "{is_up}");
        assert_eq!(refused.param("account"), Some("claude1"));
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_eq!(setup.state(), InstanceState::Stopped);
        setup.end().await;
    }
}

#[tokio::test(start_paused = true)]
async fn what_keeps_codex_from_being_used_is_told_and_linux_stays_up() {
    let words = || "line 3".to_owned();
    for (trouble, code) in [
        (
            CodexError::NotInstalled(words()),
            ErrorCode::CodexNotInstalled,
        ),
        (
            CodexError::Settings(words()),
            ErrorCode::CodexSettingsBroken,
        ),
        (CodexError::Service(words()), ErrorCode::CodexServerFailed),
    ] {
        let setup = Setup::new(|_| {});
        setup.break_codex(Some(trouble));
        assert_eq!(setup.reach().await.unwrap_err().code, code);
        assert_eq!(setup.state(), InstanceState::Running);
        setup.break_codex(None);
        setup.reach().await.unwrap();
        setup.end().await;
    }
}

#[tokio::test(start_paused = true)]
async fn an_account_that_is_gone_is_not_waited_for() {
    let setup = Setup::new(|_| {});
    setup.handle.begin_delete().await.unwrap();
    setup.handle.finish_delete(true);
    let reached = tokio::time::timeout(STOP_TIMEOUT, setup.reach()).await;
    assert!(reached.expect("an answer").is_err());
    setup.end().await;
}
