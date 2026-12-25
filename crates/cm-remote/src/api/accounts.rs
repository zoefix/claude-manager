//! The computer's accounts at a glance (`accounts.overview`, followed with `accounts.watch`),
//! one account in full with what its Linux uses now (`account.detail`), and stopping one
//! (`account.stop`). What the computer cannot say is left out rather than guessed; the
//! account's sign-in is masked on the computer, and no proxy address, exit IP, path or error
//! detail ever comes this way.

use std::fmt;

use cm_chat_proto::{EngineId, EngineStanding, InstanceId, Timestamp};
use serde::{Deserialize, Serialize};

use super::codec::{DecodeError, PhoneRequest, parse};
use super::codex::AccountCodex;
use super::computer::{AccountState, ChatStartBlock, ComputerPlatform};
use super::quota::AccountQuota;

/// `accounts.overview`: every account with how it stands, and the computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GetOverview {}

/// `accounts.watch`: follow the overview. Each event holds an account whole; the computer sends
/// at most one an account a second, and nothing once `accounts.unwatch` is asked or the session
/// ends. Asking again, as after a gap, keeps the subscription: then read the overview again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WatchAccounts {}

/// `accounts.unwatch`: the phone no longer shows the overview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnwatchAccounts {}

/// `account.detail`: one account, with what its Linux uses, measured for this request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetAccountDetail {
    pub account: InstanceId,
}

/// `account.stop`: stop the account's Linux, ending its conversations and sessions. `seen` is
/// what the phone showed the person before they confirmed; the computer stops only while it
/// still holds, and otherwise answers [`AccountStop::Changed`] without doing anything.
///
/// `key` (1–64 of `[A-Za-z0-9_-]`, new for one tap) makes it safe to send again: within the
/// hour the same key gets the first answer back and stops nothing twice. A computer older than
/// the key reads a body with it as `invalid{field: body}`, having done nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StopAccount {
    pub account: InstanceId,
    pub seen: StopSeen,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// What a stop interrupts, as the phone showed it: [`AccountWork::conversations`] and
/// [`AccountWork::sessions`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StopSeen {
    pub conversations: u32,
    pub sessions: u32,
}

/// The answer to `account.stop`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AccountStop {
    /// The account is stopping, or was stopped already; the rest follows on the overview's
    /// stream.
    Stopping { account: Box<AccountSummary> },
    /// What a stop would interrupt is no longer what the phone showed: nothing was stopped. Show
    /// these and ask again.
    Changed { work: AccountWork },
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountsOverview {
    pub computer: ComputerSummary,
    /// In the computer's own order.
    #[serde(default)]
    pub accounts: Vec<AccountSummary>,
}

/// The computer itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComputerSummary {
    pub name: String,
    #[serde(default = "unknown_platform")]
    pub platform: ComputerPlatform,
    /// Claude Manager's version.
    #[serde(default)]
    pub app_version: String,
    /// Phone remote control keeps the computer from sleeping now.
    #[serde(default)]
    pub is_keeping_awake: bool,
}

fn unknown_platform() -> ComputerPlatform {
    ComputerPlatform::Unknown
}

/// One account as the overview shows it. Every part the computer does not know is absent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountSummary {
    pub id: InstanceId,
    pub name: String,
    /// The account's colour, 0–7.
    #[serde(default)]
    pub color_index: u8,
    pub run: AccountRun,
    #[serde(default)]
    pub quota: AccountQuota,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<AccountWork>,
    /// Who its Linux is signed in to Claude as; absent until the computer has read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<AccountIdentity>,
    /// A seat a company or team manages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seat: Option<AccountSeat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<AccountProxy>,
    /// Why it cannot be started, such as the plan's seats; absent while it can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_blocked: Option<AccountFault>,
    /// The version of the account's picture: the same as [`Account::avatar`](super::Account),
    /// fetched with `account.avatar` when it is not the one the phone keeps. Absent when the
    /// account has none, and from an older computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    /// Why the computer cannot start a conversation of this account for a phone now: the same
    /// as [`Account::chat_start_blocked`](super::Account), and changed on the overview's stream
    /// when it changes. Absent when nothing stands in the way, and from an older computer; a
    /// computer of 0.1.56 or later always leaves it out.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::lenient::or_unknown"
    )]
    pub chat_start_blocked: Option<ChatStartBlock>,
    /// The same as [`Account::has_claude`](super::Account::has_claude). Without Claude, `quota`
    /// and `identity` have nothing to say.
    #[serde(
        default = "super::codex::has_it",
        skip_serializing_if = "super::codex::is_had"
    )]
    pub has_claude: bool,
    /// Its Codex, apart from everything above, which is Linux's and Claude's. None when it has
    /// none, and from an older computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex: Option<AccountCodex>,
}

/// Where the account's Linux stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountRun {
    #[serde(default, deserialize_with = "super::lenient::or_unknown")]
    pub state: AccountState,
    /// When it entered `state`.
    pub since: Timestamp,
    /// While it starts: the step it is at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<StartStep>,
    /// The last thing that went wrong: why the last start failed, or since it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<AccountFault>,
    /// It waits for the person to do something at the computer first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs_computer: Option<ComputerTask>,
}

/// The steps of bringing an account up, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StartStep {
    WaitingForDownload,
    CheckingProxy,
    PreparingDisk,
    FirstTimeSetup,
    StartingLinux,
    /// Instead of `waitingForLinux` when the firmware tidies its settings first: minutes longer.
    TidyingFirmware,
    WaitingForLinux,
    ConnectingFolders,
    /// Linux runs; Claude Code is being set up inside it for the first time.
    SettingUpClaude,
    #[serde(other)]
    Unknown,
}

/// What only the person at the computer can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ComputerTask {
    /// Sign its Linux in to Claude.
    SignIn,
    /// Claude Code's first-time setup inside Linux failed; it tries again by itself later.
    Setup,
    #[serde(other)]
    Unknown,
}

/// Something that went wrong, for the phone to word: the computer's code, and when it has one,
/// a short sentence of its own in the phone's language. Never a path or an internal detail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountFault {
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// What runs in the account now. `conversations` and `sessions` are what a stop ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountWork {
    /// Conversations whose Claude runs.
    #[serde(default)]
    pub conversations: u32,
    /// Of those, the ones in a turn: replying or waiting on the person.
    #[serde(default)]
    pub working: u32,
    /// Of those, the ones waiting on the person (「等你處理」).
    #[serde(default)]
    pub waiting: u32,
    /// Terminal sessions open in the account, the conversations' own included.
    #[serde(default)]
    pub sessions: u32,
}

/// The Claude sign-in, masked on the computer: the first character and the domain,
/// `w•••@example.com`. The whole address never leaves the computer.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountIdentity {
    pub masked: String,
}

impl fmt::Debug for AccountIdentity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("AccountIdentity(..)")
    }
}

/// A seat its company or team manages, and the reminder that comes with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountSeat {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renewal: Option<SeatRenewal>,
}

/// The seat expires soon, or did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeatRenewal {
    pub expires_at: Timestamp,
    #[serde(default)]
    pub is_expired: bool,
    /// Whole days left, as the server counts them.
    #[serde(default)]
    pub days_left: i32,
}

/// The account's proxy, by name only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountProxy {
    /// The name the person gave it; absent when its company manages it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default)]
    pub is_managed: bool,
    /// How connections through it go; known only while Linux runs.
    #[serde(default, deserialize_with = "super::lenient::or_unknown")]
    pub health: ProxyState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProxyState {
    Healthy,
    /// Recent failures; new connections are still tried.
    Degraded,
    Down,
    /// The proxy refused its user name or password.
    AuthFailed,
    /// Nothing tried yet, Linux is not running, or a state this version cannot name.
    #[default]
    #[serde(other)]
    Unknown,
}

/// The answer to `account.detail`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountDetail {
    pub account: Box<AccountSummary>,
    /// What its Linux uses now; absent while it does not run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<AccountResources>,
    /// An account with two sign-ins: each, Claude Code's own first. Empty for one with a single
    /// sign-in, and from an older computer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sign_ins: Vec<AccountSignIn>,
}

/// One of an account's two sign-ins (`docs/engines.md`). A phone can neither sign in nor
/// authorize: that is done at the computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountSignIn {
    #[serde(default, deserialize_with = "super::lenient::or_unknown")]
    pub engine: EngineId,
    #[serde(default, deserialize_with = "super::lenient::or_unknown")]
    pub state: EngineStanding,
    /// Whose it is, masked as [`AccountSummary::identity`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<AccountIdentity>,
    /// A new conversation that chooses none works with it.
    #[serde(default)]
    pub is_in_use: bool,
}

/// What the account's Linux costs this computer, measured for the request. A figure the
/// computer could not read is absent (a computer before 2026-11-22 wrote 0 for the three
/// sizes it did not know).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountResources {
    /// Processor time in thousandths of a core: 1000 is one core kept busy. Over `cpus` × 1000
    /// it is the share busy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_millicores: Option<u32>,
    /// Processors Linux was given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpus: Option<u32>,
    /// Bytes of memory Linux's processes hold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<u64>,
    /// Bytes of memory Linux was given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_limit: Option<u64>,
    /// Bytes its disk takes on this computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk_used: Option<u64>,
    /// The size of its disk, in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk_size: Option<u64>,
    pub measured_at: Timestamp,
}

/// Events of the stream `accounts.watch` opens. Each holds the whole of what changed.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AccountsEvent {
    /// An account was added or changed.
    Changed {
        account: Box<AccountSummary>,
    },
    Removed {
        account: InstanceId,
    },
    /// The computer's name, or whether it keeps awake, changed.
    Computer {
        computer: ComputerSummary,
    },
    #[default]
    #[serde(other)]
    Unknown,
}

/// The first character of `email` and its domain, `w•••@example.com`; `•••` alone for what is
/// not an address.
pub fn mask_email(email: &str) -> String {
    const HIDDEN: &str = "•••";
    let email = email.trim();
    let Some((local, domain)) = email.rsplit_once('@') else {
        return HIDDEN.to_owned();
    };
    let first = local.chars().find(|character| !character.is_control());
    let domain: String = domain
        .chars()
        .filter(|character| !character.is_control() && !character.is_whitespace())
        .take(super::limits::MAX_MASKED_DOMAIN_CHARS)
        .collect();
    match (first, domain.is_empty()) {
        (Some(first), false) => format!("{first}{HIDDEN}@{domain}"),
        _ => HIDDEN.to_owned(),
    }
}

impl PhoneRequest for GetOverview {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        parse(body)
    }
}

impl PhoneRequest for WatchAccounts {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        parse(body)
    }
}

impl PhoneRequest for UnwatchAccounts {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        parse(body)
    }
}

impl PhoneRequest for GetAccountDetail {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        parse(body)
    }
}

impl PhoneRequest for StopAccount {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let stop: Self = parse(body)?;
        if let Some(key) = &stop.key
            && !cm_chat_proto::limits::is_valid_key(key)
        {
            return Err(super::error::ApiError::invalid("key").into());
        }
        Ok(stop)
    }
}

#[cfg(test)]
#[path = "accounts_tests.rs"]
mod tests;
