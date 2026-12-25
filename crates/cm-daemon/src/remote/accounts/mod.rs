//! The computer's accounts as the phones' overview shows them (remote.md, 帳號總覽): each
//! account's usage, how it runs, what runs in it, its seat and its proxy; one account with what
//! its Linux uses now; stopping one once the phone showed what that ends; and the notifications
//! of a usage limit reached and back. [`Accounts`] is what the remote methods read and
//! [`DaemonAccounts`] the daemon's; a session follows the overview with its own feed
//! (`remote/api/accounts.rs`).

mod alerts;
mod codex;
mod daemon;
#[cfg(all(feature = "fake", unix))]
pub(crate) mod fake;
mod quota;
mod resources;
mod stop;
mod summary;

use async_trait::async_trait;
use cm_chat_proto::InstanceId;
use cm_proto::ApiError;
use cm_remote::api::{AccountDetail, AccountStop, AccountsOverview, StopSeen};
use tokio::sync::broadcast;

pub(crate) use alerts::{AlertEvent, QuotaAlert, WORKSPACE, whose};
pub(crate) use codex::standing_of as codex_standing;
pub(crate) use daemon::{DaemonAccounts, follow};

#[async_trait]
pub(crate) trait Accounts: Send + Sync {
    /// Every account and the computer; sentences in the phone's `language` (a BCP 47 tag).
    async fn overview(&self, language: &str) -> Result<AccountsOverview, ApiError>;
    /// One account, with what its Linux uses measured now.
    async fn detail(&self, account: InstanceId, language: &str) -> Result<AccountDetail, ApiError>;
    /// Stops the account while what it ends is still `seen`.
    async fn stop(
        &self,
        account: InstanceId,
        seen: StopSeen,
        language: &str,
    ) -> Result<AccountStop, ApiError>;
    /// Something the overview shows may have changed.
    fn changes(&self) -> broadcast::Receiver<()>;
    /// A usage limit reached or back, once each.
    fn alerts(&self) -> broadcast::Receiver<QuotaAlert>;
}

/// No accounts to show: for tests of what does not read them.
#[cfg(test)]
pub(crate) struct NoAccounts {
    changes: broadcast::Sender<()>,
    alerts: broadcast::Sender<QuotaAlert>,
}

#[cfg(test)]
impl Default for NoAccounts {
    fn default() -> Self {
        Self {
            changes: broadcast::channel(1).0,
            alerts: broadcast::channel(1).0,
        }
    }
}

#[cfg(test)]
#[async_trait]
impl Accounts for NoAccounts {
    async fn overview(&self, _language: &str) -> Result<AccountsOverview, ApiError> {
        Err(ApiError::invalid_request("no accounts").with_param("reason", "unsupported"))
    }

    async fn detail(
        &self,
        _account: InstanceId,
        _language: &str,
    ) -> Result<AccountDetail, ApiError> {
        Err(ApiError::not_found("account", "?"))
    }

    async fn stop(
        &self,
        _account: InstanceId,
        _seen: StopSeen,
        _language: &str,
    ) -> Result<AccountStop, ApiError> {
        Err(ApiError::not_found("account", "?"))
    }

    fn changes(&self) -> broadcast::Receiver<()> {
        self.changes.subscribe()
    }

    fn alerts(&self) -> broadcast::Receiver<QuotaAlert> {
        self.alerts.subscribe()
    }
}
