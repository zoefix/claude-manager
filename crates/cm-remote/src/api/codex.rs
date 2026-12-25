//! An account's Codex as a phone sees it (`remote.md`, Codex): how it stands, who is signed in and
//! its usage, all beside Claude's and never added to it. It is added, signed in and removed at the
//! computer alone. Only a phone given [`PhoneFeature::Codex`] is sent any of this; every other
//! sees the accounts as before Codex, without those that have nothing else.

use cm_chat_proto::Provider;
use serde::{Deserialize, Serialize};

use super::accounts::{AccountIdentity, AccountSummary};
use super::chat::PanelModes;
use super::computer::{Account, PhoneFeature};
use super::error::ApiError;
use super::granted::Granted;
use super::quota::AccountQuota;

/// What `unsupported` names for a session not given [`PhoneFeature::Codex`].
const CODEX: &str = "codex";

/// Whether the account's Codex can be talked to, as last seen: said while its Linux is stopped too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CodexStanding {
    /// It waits to be installed, is being installed, or is being removed.
    SettingUp,
    /// Somebody is signed in.
    Ready,
    /// It is there, and who is signed in was not read yet.
    Unread,
    SignedOut,
    /// OpenAI would not renew the sign-in: it needs a new one.
    SignInEnded,
    /// It could not be installed, or it does not start.
    Failed,
    #[default]
    #[serde(other)]
    Unknown,
}

/// The Codex of an account that has it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountCodex {
    #[serde(default, deserialize_with = "super::lenient::or_unknown")]
    pub standing: CodexStanding,
    /// Whose sign-in it is, masked as [`AccountSummary::identity`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<AccountIdentity>,
    /// The plan in OpenAI's own word, such as `plus`. None with `isKey`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    /// It works with an API key, which has no address, plan or usage to show.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_key: bool,
    /// Codex's own windows, by the names [`CODEX_FIVE_HOUR`](super::CODEX_FIVE_HOUR),
    /// [`CODEX_WEEKLY`](super::CODEX_WEEKLY), [`CODEX_OTHER`](super::CODEX_OTHER) and
    /// [`CODEX_WORKSPACE`](super::CODEX_WORKSPACE).
    #[serde(default)]
    pub quota: AccountQuota,
}

/// For what an account has unless it says otherwise.
pub(super) fn has_it() -> bool {
    true
}

pub(super) fn is_had(has: &bool) -> bool {
    *has
}

impl Account {
    /// As a phone not given `codex` is told of it; `None` for one it is not told of at all.
    pub fn without_codex(self) -> Option<Self> {
        self.has_claude.then_some(Self {
            codex: None,
            ..self
        })
    }
}

impl AccountSummary {
    /// As a phone not given `codex` is told of it; `None` for one it is not told of at all.
    pub fn without_codex(self) -> Option<Self> {
        self.has_claude.then_some(Self {
            codex: None,
            ..self
        })
    }
}

impl PanelModes {
    /// As a phone not given `codex` is told of them.
    pub fn without_codex(self) -> Self {
        Self {
            tiers: Vec::new(),
            tier: None,
            is_switching_tier: false,
            ..self
        }
    }
}

/// What asks for Codex by name, only from a session given it.
pub(super) fn require_codex(granted: &Granted) -> Result<(), ApiError> {
    if granted.has_feature(PhoneFeature::Codex) {
        Ok(())
    } else {
        Err(ApiError::unsupported(CODEX))
    }
}

/// Whom a new conversation is with. A session not given `codex` names nobody, not even Claude.
pub(super) fn check_provider(
    provider: Option<Provider>,
    granted: &Granted,
) -> Result<(), ApiError> {
    match provider {
        None => Ok(()),
        Some(Provider::Unknown) => Err(ApiError::unsupported("provider")),
        Some(Provider::Claude | Provider::Codex) => require_codex(granted),
    }
}
