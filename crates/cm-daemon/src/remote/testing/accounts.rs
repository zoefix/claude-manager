//! An accounts overview a test sets by hand: one account, its summary changed at will, a stop
//! that holds or finds other numbers, and usage limits told when the test says so.

use std::sync::{Mutex, PoisonError};

use async_trait::async_trait;
use cm_chat_proto::InstanceId;
use cm_proto::ApiError;
use cm_remote::api::{
    AccountDetail, AccountQuota, AccountRun, AccountState, AccountStop, AccountSummary,
    AccountWork, AccountsOverview, ComputerPlatform, ComputerSummary, StopSeen,
};
use tokio::sync::broadcast;

use super::chats::account;
use crate::remote::accounts::{Accounts, QuotaAlert};

pub(crate) struct FakeAccounts {
    state: Mutex<State>,
    changes: broadcast::Sender<()>,
    alerts: broadcast::Sender<QuotaAlert>,
}

struct State {
    summary: AccountSummary,
    overviews: usize,
    details: usize,
    /// The stops asked for, with what the phone saw.
    stops: Vec<StopSeen>,
    languages: Vec<String>,
}

pub(crate) fn summary() -> AccountSummary {
    AccountSummary {
        id: account(),
        name: "Work".to_owned(),
        color_index: 3,
        run: AccountRun {
            state: AccountState::Running,
            since: "2026-11-21T08:00:00Z".parse().expect("a time"),
            step: None,
            error: None,
            needs_computer: None,
        },
        quota: AccountQuota::default(),
        work: Some(AccountWork {
            conversations: 2,
            working: 1,
            waiting: 0,
            sessions: 5,
        }),
        identity: None,
        seat: None,
        proxy: None,
        start_blocked: None,
        avatar: None,
        chat_start_blocked: None,
        has_claude: true,
        codex: None,
    }
}

impl Default for FakeAccounts {
    fn default() -> Self {
        Self {
            state: Mutex::new(State {
                summary: summary(),
                overviews: 0,
                details: 0,
                stops: Vec::new(),
                languages: Vec::new(),
            }),
            changes: broadcast::channel(16).0,
            alerts: broadcast::channel(16).0,
        }
    }
}

impl FakeAccounts {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes the account and tells the sessions that watch.
    pub(crate) fn change(&self, change: impl FnOnce(&mut AccountSummary)) {
        change(&mut self.state().summary);
        let _ = self.changes.send(());
    }

    /// Tells the sessions something changed when nothing did.
    pub(crate) fn stir(&self) {
        let _ = self.changes.send(());
    }

    pub(crate) fn alert(&self, alert: QuotaAlert) {
        let _ = self.alerts.send(alert);
    }

    pub(crate) fn overviews(&self) -> usize {
        self.state().overviews
    }

    pub(crate) fn details(&self) -> usize {
        self.state().details
    }

    pub(crate) fn stops(&self) -> Vec<StopSeen> {
        self.state().stops.clone()
    }

    pub(crate) fn languages(&self) -> Vec<String> {
        self.state().languages.clone()
    }

    fn overview_now(&self) -> AccountsOverview {
        AccountsOverview {
            computer: ComputerSummary {
                name: "Studio".to_owned(),
                platform: ComputerPlatform::Mac,
                app_version: "0.1.42".to_owned(),
                is_keeping_awake: false,
            },
            accounts: vec![self.state().summary.clone()],
        }
    }
}

#[async_trait]
impl Accounts for FakeAccounts {
    async fn overview(&self, language: &str) -> Result<AccountsOverview, ApiError> {
        {
            let mut state = self.state();
            state.overviews += 1;
            state.languages.push(language.to_owned());
        }
        Ok(self.overview_now())
    }

    async fn detail(
        &self,
        account: InstanceId,
        _language: &str,
    ) -> Result<AccountDetail, ApiError> {
        let mut state = self.state();
        state.details += 1;
        if account != state.summary.id {
            return Err(ApiError::not_found("account", account.to_string()));
        }
        Ok(AccountDetail {
            account: Box::new(state.summary.clone()),
            resources: None,
            sign_ins: Vec::new(),
        })
    }

    async fn stop(
        &self,
        account: InstanceId,
        seen: StopSeen,
        _language: &str,
    ) -> Result<AccountStop, ApiError> {
        let mut state = self.state();
        if account != state.summary.id {
            return Err(ApiError::not_found("account", account.to_string()));
        }
        state.stops.push(seen);
        let work = state.summary.work.unwrap_or_default();
        if (work.conversations, work.sessions) != (seen.conversations, seen.sessions) {
            return Ok(AccountStop::Changed { work });
        }
        state.summary.run.state = AccountState::Stopping;
        Ok(AccountStop::Stopping {
            account: Box::new(state.summary.clone()),
        })
    }

    fn changes(&self) -> broadcast::Receiver<()> {
        self.changes.subscribe()
    }

    fn alerts(&self) -> broadcast::Receiver<QuotaAlert> {
        self.alerts.subscribe()
    }
}
