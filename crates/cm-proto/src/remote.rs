//! Phone remote control as the app's settings and menu bar see it (`docs/daemon-chat/remote.md`):
//! turning it on and off, the relay connection, pairing a phone, and the paired phones with their
//! switches. Phones never reach these methods; they talk to the daemon through the encrypted
//! channel instead.

use std::fmt;
use std::time::Duration;

use cm_model::InstanceId;
use jiff::Timestamp;
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Most phones one computer pairs with: the server's limit per member.
pub const MAX_PAIRED_PHONES: usize = 5;
/// Longest phone name in bytes of UTF-8, as a pairing request carries it and a rename sets it.
pub const MAX_PHONE_NAME_BYTES: usize = 64;
/// Longest app version a phone reports, in bytes.
pub const MAX_PHONE_APP_VERSION_BYTES: usize = 32;
/// Longest a QR code stays valid; it ends sooner when the server's sign-in code does.
pub const PAIRING_OFFER_LIFETIME: Duration = Duration::from_secs(120);
/// How long a phone's pairing request waits for the person to allow or refuse it.
pub const PAIRING_REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
/// Most entries one `remote.activity` returns, and how many it returns unless asked for fewer.
pub const MAX_REMOTE_ACTIVITY: u32 = 50;
/// Most notices `RemoteStatus` keeps; older ones go.
pub const MAX_PHONE_NOTICES: usize = 8;
/// How long the system's verification dialog waits before `presence_timed_out`.
pub const PRESENCE_TIMEOUT: Duration = Duration::from_secs(60);

/// Everything 「設定 › 手機」 and the menu bar show; `remote.changed` carries it whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RemoteStatus {
    /// The `phoneRemote` preference.
    pub is_enabled: bool,
    pub link: RemoteLink,
    /// In the order they were paired.
    pub phones: Vec<PairedPhone>,
    /// From `remote.pairBegin` until `remote.pairCancel` or the next `remote.pairBegin`; an
    /// ended pairing stays here until then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub pairing: Option<PairingView>,
    /// The computer is kept from idle sleep while Claude works for a phone.
    pub is_keeping_awake: bool,
    /// [`MAX_PAIRED_PHONES`].
    pub phone_limit: u32,
    /// What the person should look at, newest first; absent when there is nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(as = "Option<Vec<PhoneNotice>>", optional))]
    pub notices: Vec<PhoneNotice>,
}

/// The daemon's one connection to the relay server, which every phone shares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RemoteLink {
    pub state: RemoteLinkState,
    /// When the next attempt is, while `retrying`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub retry_at: Option<Timestamp>,
    /// When it entered `state`.
    pub since: Timestamp,
    /// Why it is `idle` or `retrying`; absent in the other states.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub reason: Option<RemoteLinkReason>,
}

/// Why the link is not connected while phone remote control is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum RemoteLinkReason {
    /// `idle`: nobody is signed in to Claude Manager.
    SignedOut,
    /// `idle`: no paired phone and no pairing under way, so nothing to connect for.
    NoPhones,
    /// `retrying`: the server could not be reached, or the connection dropped.
    Unreachable,
    /// `retrying`: the server is restarting, full, or asked to wait.
    ServerBusy,
    /// `retrying`: the member has as many devices connected as the server allows.
    DeviceLimit,
    /// `retrying`: the server would not take this version's connection; it waits longer.
    Rejected,
    /// `retrying`: the server has phone remote control switched off for everyone
    /// (`phone_remote_off`); it tries again when the server said to, or on `remote.reconnect`.
    PhoneRemoteOff,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum RemoteLinkState {
    /// Phone remote control is off.
    Off,
    /// On, with nothing to connect for: no paired phone and no pairing under way, or nobody
    /// signed in.
    Idle,
    Connecting,
    Connected,
    /// The server could not be reached or turned it away for now; `retryAt` says when the next
    /// try is.
    Retrying,
    /// This computer connected from somewhere else; paused until `remote.reconnect`.
    Replaced,
    /// The keychain (Windows: Credential Manager) could not be read; `remote.reconnect` tries
    /// again.
    KeychainFailed,
}

/// One phone paired with this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PairedPhone {
    /// Made by the daemon when the phone was paired; `phone` in the requests below.
    pub id: String,
    /// What the phone called itself, or what the person renamed it to here.
    pub name: PhoneName,
    pub platform: PhonePlatform,
    /// The phone app's version, as it last reported it.
    pub app_version: String,
    pub paired_at: Timestamp,
    /// The last time the relay server reported it online; `pairedAt` until it is next seen.
    pub last_seen_at: Timestamp,
    /// The relay server reports it online.
    pub is_online: bool,
    /// It has an encrypted session with this computer open now (「使用中」).
    pub is_connected: bool,
    /// The server says it is no longer signed in to the member's account.
    pub is_signed_out: bool,
    /// 「可以送訊息」: send messages, stop a turn, switch a mode or a model, start conversations
    /// (a stopped account starts with them). Without it the phone can only look.
    pub can_send: bool,
    /// 「可以回答權限詢問」: answer permission requests, questions and plans.
    pub can_answer: bool,
    /// 「可以使用完整訪問權限」: switch a conversation to full access, or start one in it.
    pub can_use_full_access: bool,
    /// 「啟動與停止帳號」: start and stop accounts from the phone. Off until turned on; it builds on
    /// sending. A daemon from before it never sends it.
    #[serde(default)]
    pub can_start_stop: bool,
    /// 「終端機」: see and work a conversation's terminal from the phone, keys and whole texts
    /// included. Off until turned on; it builds on full access, since the terminal does all
    /// that does and more. A daemon from before it never sends it.
    #[serde(default)]
    pub can_use_terminal: bool,
    /// The phone's app asked for the terminal (`chatTerminal`) when it last connected; without
    /// it the switch can't go on. A daemon from before it never sends it.
    #[serde(default)]
    pub has_terminal_app: bool,
    /// Only in the answer to the `remote.phoneSet` that turned a switch on: this computer had no
    /// system verification (Touch ID or the login password, Windows Hello), so the app's own
    /// confirmation alone allowed it.
    #[serde(default, skip_serializing_if = "is_false")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_unverified: bool,
}

/// A phone's name as people read it, such as 「Zoe 的 iPhone」. It often names a person, so
/// `Debug` leaves it out of logs.
#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(type = "string"))]
#[serde(transparent)]
pub struct PhoneName(String);

impl PhoneName {
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for PhoneName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("PhoneName(..)")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PhonePlatform {
    Ios,
    Android,
    /// A platform a newer phone app reports.
    Other,
}

/// Where adding a phone stands; `remote.pairing` carries it on every change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum PairingView {
    /// The QR code is showing and no phone has asked yet.
    Waiting {
        #[serde(rename = "expiresAt")]
        expires_at: Timestamp,
    },
    /// A phone asked to pair; the person compares `check` with the phone's screen before
    /// `remote.pairAnswer`.
    Requested {
        name: PhoneName,
        platform: PhonePlatform,
        #[serde(rename = "appVersion")]
        app_version: String,
        /// The six-digit confirmation code both screens show, without a space: `482913`.
        check: String,
        /// When the request is refused unless answered.
        #[serde(rename = "expiresAt")]
        expires_at: Timestamp,
    },
    /// The phone was added.
    Paired {
        phone: String,
        name: PhoneName,
        /// This computer had no system verification, so the app's own confirmation alone allowed
        /// it; absent when the system verified the person.
        #[serde(rename = "isUnverified", default, skip_serializing_if = "is_false")]
        #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
        is_unverified: bool,
    },
    /// The person refused, or allowing failed (`remote.pairAnswer` says why).
    Refused,
    /// The QR code or the request ran out of time.
    Expired,
    /// Two phones used the same QR code; both were refused and the code no longer works.
    Conflict,
    /// The phone that asked gave its request up before it was answered; the code no longer
    /// works.
    Withdrawn,
}

/// Result of `remote.pairBegin`.
#[derive(Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PairingQr {
    pub qr: PairingQrText,
    /// The earlier of the server's sign-in code expiry and [`PAIRING_OFFER_LIFETIME`].
    pub expires_at: Timestamp,
}

impl fmt::Debug for PairingQr {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PairingQr")
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

/// The text a QR code shows to pair a phone. Whoever reads it before it expires can ask to
/// pair, so it is a secret: only the sheet showing it keeps it, and never in a log.
#[derive(Clone)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(type = "string"))]
pub struct PairingQrText(SecretString);

impl PairingQrText {
    pub fn new(text: impl Into<String>) -> Self {
        Self(SecretString::from(text.into()))
    }

    pub fn expose(&self) -> &str {
        self.0.expose_secret()
    }
}

impl fmt::Debug for PairingQrText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("PairingQrText(..)")
    }
}

impl Serialize for PairingQrText {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0.expose_secret())
    }
}

impl<'de> Deserialize<'de> for PairingQrText {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::new)
    }
}

/// Parameters of `remote.setEnabled`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetRemoteEnabled {
    pub enabled: bool,
}

/// Parameters of `remote.pairAnswer`, for the phone in [`PairingView::Requested`]. Allowing takes
/// the system's verification of the person at `remote.pairBegin`, from the same connection
/// (`docs/protocol.md`, 「手機遙控」).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnswerPairing {
    pub allow: bool,
    /// Turn the phone's full access on as it is added, which asks the system to verify the
    /// person once more.
    #[serde(default, skip_serializing_if = "is_false")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub can_use_full_access: bool,
}

/// Parameters of `remote.phoneSet`: absent fields stay as they are. Turning any switch on asks the
/// system to verify the person first; turning one off does not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdatePairedPhone {
    pub phone: String,
    /// The name this computer shows for it; the phone is not told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub name: Option<PhoneName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub can_send: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub can_answer: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub can_use_full_access: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub can_start_stop: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub can_use_terminal: Option<bool>,
}

/// Parameters of `remote.phoneTerminalEnd`: one phone's look at one chat host's terminal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PhoneTerminalTarget {
    pub phone: String,
    /// The chat host whose terminal it has open.
    pub host: String,
}

/// Parameters of `remote.phoneRemove`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemovePairedPhone {
    pub phone: String,
    /// 「手機遺失」: also have the server sign the phone out of the member's account
    /// everywhere. On unless asked otherwise: a phone removed here should not stay signed in.
    #[serde(default = "signs_out")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub sign_out: bool,
}

fn signs_out() -> bool {
    true
}

fn is_false(value: &bool) -> bool {
    !value
}

/// Result of `remote.phoneRemove`. The phone is removed here either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PairedPhoneRemoved {
    /// The server signed the phone out; `false` when that was not asked for or it failed.
    pub is_signed_out: bool,
}

/// Parameters of `remote.activity`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemoteActivityQuery {
    pub phone: String,
    /// 1 to [`MAX_REMOTE_ACTIVITY`], which it is when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub limit: Option<u32>,
}

/// One thing a phone did here, from the audit log: what and on which conversation, never what
/// it said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RemoteActivity {
    pub at: Timestamp,
    pub action: RemoteAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub instance: Option<InstanceId>,
    /// The Claude Code session id; of an action in 協作, the id of what it was about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub conversation: Option<String>,
    pub outcome: RemoteOutcome,
    /// How many, for an action that counts: the keys of [`RemoteAction::TerminalKeys`], the size
    /// class of [`RemoteAction::TerminalSend`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub amount: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum RemoteAction {
    Paired,
    SessionStarted,
    SessionEnded,
    /// Sent a message.
    Send,
    /// Stopped a turn.
    Stop,
    /// Answered a permission request, a question or a plan.
    Answer,
    SetMode,
    /// Switched a conversation to full access, or started one in it.
    FullAccess,
    SetModel,
    StartChat,
    /// Took up again a conversation that ran nowhere.
    ResumeChat,
    StartAccount,
    /// Stopped an account, after it showed what the stop ends.
    StopAccount,
    /// Spoke to 駕駛員 or to a member of 協作.
    CrewSend,
    /// Started a goal.
    CrewStartGoal,
    /// Answered a member's question.
    CrewAnswer,
    /// Stopped a task, or a goal with its tasks.
    CrewStop,
    /// Paused all of 協作.
    CrewPause,
    CrewResume,
    /// Held a member, or let it go on.
    CrewHold,
    /// Opened, renamed or archived a goal.
    CrewGoal,
    /// Landed a goal on the work branch.
    CrewLand,
    /// Gave a task to another member.
    CrewMove,
    /// Merged tasks into their goal.
    CrewMerge,
    CrewClose,
    /// Made, changed or deleted a project, or wrote its handbook.
    CrewProject,
    /// Let an account use a folder.
    CrewFolder,
    /// Added, changed, moved or removed a member card.
    CrewMember,
    /// Had a resting worker tried again.
    CrewRest,
    /// Applied or dismissed a lineup.
    CrewLineup,
    /// Gave a conversation a title of the person's own, or took it away.
    RenameChat,
    /// Pinned a conversation to the top of an account's list, or unpinned it.
    PinChat,
    /// Moved a project up or down an account's list, or put them back in order of activity.
    ArrangeProjects,
    /// Deleted a conversation for good.
    DeleteChat,
    /// Sent a slash command.
    SlashCommand,
    /// Changed a conversation's effort.
    SetEffort,
    /// Changed fast mode, the output style, Ultracode, the sign-in, or reconnected an MCP server.
    Setting,
    /// Stopped a conversation's background task.
    StopTask,
    /// Went back in a conversation, or went on from a copy of it.
    Branch,
    /// Ended a conversation the computer ran for phones.
    EndChat,
    /// Removed a worktree.
    Worktree,
    /// Started or skipped a sub-session Claude asked for.
    SubSession,
    /// Answered or dismissed a question of 駕駛員's.
    CrewAsk,
    /// Sent a task back after its review.
    CrewReview,
    /// Had a task tried another way.
    CrewFork,
    /// Acted on several tasks at once.
    CrewBatch,
    /// Withdrew, let go of or marked a hand-in.
    CrewHandIn,
    /// Cancelled what a task waited on.
    CrewWatch,
    /// Stopped a background job of 協作.
    CrewJob,
    /// Decided on a command a member asked to run.
    CrewApprove,
    /// Removed a worktree of 協作, or cleaned up old ones.
    CrewWorktree,
    /// Changed a local agent's model or effort.
    CrewAgent,
    /// Approved a command a member asked to run, and the same one for the rest of its task.
    CrewApproveAlways,
    /// Had a project's dashboard command run sooner.
    CrewDashboard,
    /// Opened a conversation's terminal, after the phone's own check of its owner.
    TerminalOpen,
    /// Closed a conversation's terminal, or the computer ended it.
    TerminalClose,
    /// Pressed keys in a conversation's terminal: one entry a minute at most, `amount` the keys
    /// pressed since the entry before.
    TerminalKeys,
    /// Pasted a text into a conversation's terminal, and pressed Return unless asked not to:
    /// `amount` is its size class (1 up to 100 characters, 2 up to 1,000, 3 up to 10,000, 4
    /// more), never the text.
    TerminalSend,
    /// Pressed Control-C in a conversation's terminal.
    TerminalInterrupt,
    /// Posted on a goal's board.
    CrewBoardPost,
    /// Decided, closed, reopened or passed up a thread of a goal's board.
    CrewBoardSettle,
    /// Woke a task to answer a thread of a goal's board.
    CrewBoardWake,
}

/// Something about a phone and the member's account the person should know: a phone signed in
/// with a code from one of the member's computers, or one removed here that the server did not
/// sign out. Kept in memory until dismissed, signed out, or every pairing ends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PhoneNotice {
    /// The phone's device id at the server; `device` in the requests below.
    pub device: String,
    pub kind: PhoneNoticeKind,
    /// What the phone called itself; absent when it gave nothing that can be shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub name: Option<PhoneName>,
    /// Its id here while it is paired with this computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub phone: Option<String>,
    pub at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PhoneNoticeKind {
    /// 「有新的手機登入了你的會員帳戶」: one this computer did not just pair.
    NewPhone,
    /// Removed here with 「手機遺失」, but the server did not sign it out.
    SignOutFailed,
}

/// Parameters of `remote.noticeDismiss` and `remote.phoneSignOut`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PhoneNoticeTarget {
    pub device: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum RemoteOutcome {
    Succeeded,
    /// The computer would not do it: a switch was off, too many requests, or a bad request.
    Refused,
    /// It was tried and failed.
    Failed,
}

#[cfg(test)]
#[path = "remote_tests.rs"]
mod tests;
