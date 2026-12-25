//! Whom an account's conversations are with, for its phones (remote.md, Codex). A phone given
//! `codex` hears of every account and says whom a new conversation is with; any other knows
//! accounts by their Claude, as before there was Codex: one with Codex alone is none to it, and of
//! one with both it hears nothing of its Codex.

use std::collections::HashSet;
use std::sync::Arc;

use cm_chat_proto::{ChatListPage, CodexBlock, CodexProblem, InstanceId};
use cm_model::Provider;
use cm_remote::api::{
    Account, AccountDetail, AccountState, AccountStop, AccountSummary, AccountsOverview, ApiError,
    CodexStanding, ComputerEvent, Granted, Missing, PhoneFeature,
};

use super::Machine;
use super::session::{Given, given_now};

pub(crate) fn knows_codex(given: &Granted) -> bool {
    given.has_feature(PhoneFeature::Codex)
}

pub(super) fn no_account() -> ApiError {
    ApiError::NotFound {
        what: Missing::Account,
    }
}

/// Whether every phone hears of `account`, as last read; one that was not read yet is heard of.
pub(crate) fn is_told_to_all(machine: &dyn Machine, account: InstanceId) -> bool {
    machine
        .account(account)
        .is_none_or(|account| account.has_claude)
}

/// What one phone hears of the accounts.
#[derive(Clone)]
pub(super) struct Ears {
    machine: Arc<dyn Machine>,
    given: Given,
}

impl Ears {
    pub(super) fn new(machine: Arc<dyn Machine>, given: Given) -> Self {
        Self { machine, given }
    }

    pub(super) fn knows_codex(&self) -> bool {
        knows_codex(&given_now(&self.given))
    }

    pub(super) fn hears_of(&self, account: InstanceId) -> bool {
        self.knows_codex() || is_told_to_all(self.machine.as_ref(), account)
    }

    /// Refuses an account this phone does not hear of, as one the computer does not have.
    pub(super) fn check(&self, account: InstanceId) -> Result<(), ApiError> {
        if self.hears_of(account) {
            Ok(())
        } else {
            Err(no_account())
        }
    }

    pub(super) fn account(&self, account: Account) -> Option<Account> {
        if self.knows_codex() {
            Some(account)
        } else {
            account.without_codex()
        }
    }

    fn summary(&self, summary: AccountSummary) -> Option<AccountSummary> {
        if self.knows_codex() {
            Some(summary)
        } else {
            summary.without_codex()
        }
    }

    pub(super) fn overview(&self, mut overview: AccountsOverview) -> AccountsOverview {
        let accounts = std::mem::take(&mut overview.accounts).into_iter();
        overview.accounts = accounts
            .filter_map(|account| self.summary(account))
            .collect();
        overview
    }

    pub(super) fn detail(&self, mut detail: AccountDetail) -> Result<AccountDetail, ApiError> {
        let summary = self.summary(*detail.account).ok_or_else(no_account)?;
        detail.account = Box::new(summary);
        Ok(detail)
    }

    pub(super) fn stop(&self, stop: AccountStop) -> Result<AccountStop, ApiError> {
        match stop {
            AccountStop::Stopping { account } => Ok(AccountStop::Stopping {
                account: Box::new(self.summary(*account).ok_or_else(no_account)?),
            }),
            other => Ok(other),
        }
    }

    pub(super) fn chats(&self, page: &mut ChatListPage) {
        if !self.knows_codex() {
            page.live.retain(|chat| self.hears_of(chat.chat.instance));
            page.recent.retain(|chat| self.hears_of(chat.chat.instance));
        }
    }
}

/// The computer's events as one phone hears them.
pub(super) struct Hearing {
    ears: Ears,
    /// The accounts it was told are gone, or never heard of.
    untold: HashSet<InstanceId>,
}

impl Hearing {
    pub(super) fn new(ears: Ears) -> Self {
        let known = ears.machine.known().unwrap_or_default().into_iter();
        let untold = known
            .filter(|account| !account.has_claude)
            .map(|account| account.id)
            .collect();
        Self { ears, untold }
    }

    /// An account that has no Claude any more is gone, once, for a phone that knows accounts by
    /// it; one that got it is new.
    pub(super) fn hears(&mut self, event: ComputerEvent) -> Option<ComputerEvent> {
        match event {
            ComputerEvent::AccountChanged { account } => {
                let id = account.id;
                if let Some(account) = self.ears.account(account) {
                    self.untold.remove(&id);
                    return Some(ComputerEvent::AccountChanged { account });
                }
                self.untold
                    .insert(id)
                    .then_some(ComputerEvent::AccountRemoved { account: id })
            }
            ComputerEvent::AccountRemoved { account } => {
                let was_untold = self.untold.remove(&account) && !self.ears.knows_codex();
                (!was_untold).then_some(ComputerEvent::AccountRemoved { account })
            }
            ComputerEvent::ChatListChanged(changed) => self
                .ears
                .hears_of(changed.entry.chat.instance)
                .then_some(ComputerEvent::ChatListChanged(changed)),
            other => Some(other),
        }
    }
}

/// Whom a new conversation of `account` is with: whom the phone names, else Claude where the
/// account has it. The computer settles it by the same rule as it starts.
pub(super) fn settle(
    account: Option<&Account>,
    asked: Option<cm_chat_proto::Provider>,
) -> Provider {
    match asked.and_then(cm_proto::provider::known) {
        Some(provider) => provider,
        None if account.is_some_and(|account| !account.has_claude) => Provider::Codex,
        None => Provider::Claude,
    }
}

/// Refuses what is asked of `provider` in an account that does not have it.
pub(super) fn check_has(account: Option<&Account>, provider: Provider) -> Result<(), ApiError> {
    let Some(account) = account else {
        return Ok(());
    };
    match provider {
        Provider::Claude if !account.has_claude => Err(ApiError::Invalid {
            field: "provider".to_owned(),
        }),
        Provider::Codex if account.codex.is_none() => {
            Err(blocked(account.id, CodexProblem::NotInstalled))
        }
        Provider::Claude | Provider::Codex => Ok(()),
    }
}

/// Refuses a new conversation that would only begin to end with why: with a provider the account
/// does not have, or with a Codex that somebody has to see to first. One that is still being
/// installed is waited for, and how it stands in an account that does not run was seen long ago.
pub(super) fn check_can_begin(
    account: Option<&Account>,
    provider: Provider,
) -> Result<(), ApiError> {
    check_has(account, provider)?;
    let Some(account) = account else {
        return Ok(());
    };
    if provider.is_claude() || account.state != AccountState::Running {
        return Ok(());
    }
    let problem = match account.codex {
        Some(CodexStanding::Failed) => CodexProblem::NotInstalled,
        Some(CodexStanding::SignedOut) => CodexProblem::SignedOut,
        Some(CodexStanding::SignInEnded) => CodexProblem::SignInEnded,
        Some(
            CodexStanding::SettingUp
            | CodexStanding::Ready
            | CodexStanding::Unread
            | CodexStanding::Unknown,
        )
        | None => return Ok(()),
    };
    Err(blocked(account.id, problem))
}

fn blocked(account: InstanceId, problem: CodexProblem) -> ApiError {
    ApiError::CodexBlocked {
        block: CodexBlock {
            account,
            problem,
            server: None,
        },
    }
}

#[cfg(test)]
#[path = "whose_tests.rs"]
mod tests;
