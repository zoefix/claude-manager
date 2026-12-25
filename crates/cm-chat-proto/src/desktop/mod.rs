//! The desktop's extension of the contract: what only the desktop shows of a conversation
//! beside its events (organization state, usage, context, MCP servers, the plan, slash
//! commands, the suggested next prompt, fast mode and output styles, Ultracode, the task
//! panel), the controls that change it, and the requests Claude makes of the app itself.
//!
//! None of it is conversation data. The daemon sends it on the desktop's own stream only, and a
//! phone never receives or sends these types. Since the phone's second contract version the
//! remote API gives a phone what of them it may in a panel of its own (`chat.panel`), made field
//! by field: never the session's folder, the CLI's version or the plugin's folders
//! (`docs/daemon-chat/remote.md`, 第二期契約). Data from the daemon reads leniently, as everywhere
//! in the contract; commands are strict.

mod account_dialog;
mod action;
mod card;
mod outcome;
mod tasks;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::engine::ClaudeEngine;
use crate::id::ChatRef;
use crate::status::{AttentionReason, ModelTier};

pub use account_dialog::{AccountDialogReason, DesktopAccountDialog};
pub use action::{
    AppRequestDecision, AppRequestKind, ChatAppRequest, ChatDesktopCommand, DesktopAction,
    DesktopRefresh,
};
pub use card::DesktopCardInput;
pub use outcome::{DesktopOutcome, DesktopOutcomeAction, DesktopOutcomeResult};
pub use tasks::{
    DesktopRunningTask, DesktopTask, DesktopTaskKind, DesktopTaskState, DesktopTaskStep,
};

/// `chat.desktop`, and the desktop stream's `desktop` frame whenever any of it changed (at most
/// [`crate::limits::DESKTOP_PUSHES_PER_SECOND`] a second): all of it, each time, within
/// [`crate::limits::MAX_DESKTOP_BYTES`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatDesktop {
    pub chat: ChatRef,
    pub org: DesktopOrg,
    /// Where the session's settings start a new worktree from, when they say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub base_ref: Option<DesktopWorktreeBase>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub usage: Option<DesktopUsage>,
    /// Good until the next turn changes what the context holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub context: Option<DesktopContext>,
    /// How the session's MCP servers last stood; absent until the plugin has said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub mcp_servers: Option<Vec<DesktopMcpServer>>,
    #[serde(default)]
    pub plan: Vec<DesktopPlanItem>,
    #[serde(default)]
    pub commands: Vec<DesktopSlashCommand>,
    /// Claude Code's guess at the next prompt, on one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub suggestion: Option<String>,
    /// The session's directory in Linux as the plugin last reported it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub session_cwd: Option<String>,
    pub modes: DesktopModes,
    pub ultracode: DesktopUltracode,
    /// What the terminal shows under its logo from the settings' `companyAnnouncements`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub announcements: Option<DesktopAnnouncements>,
    /// What the CLI waits for in its terminal, in its own words; the status's `need` says so
    /// to every viewer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub attention: Option<DesktopAttention>,
    /// Characters streamed in the running request, for an estimate of its tokens.
    #[serde(default)]
    pub stream_chars: u32,
    /// Subagents, background commands and the CLI's other tasks, oldest first.
    #[serde(default)]
    pub tasks: Vec<DesktopTask>,
    /// The CLI's version as its plugin said it (`hello`), else as the bridge found it
    /// (`ready`): what rewinding and branching need.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cli: Option<String>,
    /// What became of the newest `chat.desktopCommand`s the CLI had to answer, oldest first, at
    /// most [`crate::limits::DESKTOP_OUTCOMES`], by their keys.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(as = "Option<Vec<DesktopOutcome>>", optional))]
    pub outcomes: Vec<DesktopOutcome>,
    /// What the permission cards still waiting were given, for the desktop's own drawing of
    /// them, oldest first: the card items carry what every viewer shows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(as = "Option<Vec<DesktopCardInput>>", optional))]
    pub cards: Vec<DesktopCardInput>,
    /// `/clear` ran and the conversation that goes on has no session id yet: this log ends with
    /// `cleared` once the CLI names it, with its next turn. Until then what is here is already
    /// that conversation's: the plan and context are gone, running tasks stay.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_clearing: bool,
    /// Since when the CLI compacts the conversation, by itself during a turn or for a `/compact`,
    /// which is no turn: `replying` with no `turnStartedAt`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub compacting_since: Option<Timestamp>,
    /// The used-up limit messages wait for; absent while none do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub usage_limit: Option<DesktopUsageLimit>,
    /// Whose sign-in it works with; absent until its `claude` starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub engine: Option<DesktopEngine>,
    /// Claude Code asks in the terminal whether to go on with a conversation another account
    /// started, and the app left it to the person (`docs/cross-account.md`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub account_dialog: Option<DesktopAccountDialog>,
    /// It goes on without this computer's MCP servers, which did not get ready in time: it has
    /// them once the conversation is closed and opened again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub lacks_tools: bool,
}

/// A used-up limit that ended a turn. The messages behind that turn are kept until the person
/// sends them (`retry`) or takes them back: the queue's first is `isFailed`, though nobody tried it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DesktopUsageLimit {
    /// Claude Code's name for its window, such as `five_hour`, where it told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub window: Option<String>,
    /// When it is over, where Claude Code told, or when a turn went through since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub resets_at: Option<Timestamp>,
}

/// Whose sign-in a conversation works with (`docs/engines.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DesktopEngine {
    /// What the conversation chose; absent: the account's setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub choice: Option<ClaudeEngine>,
    /// What its `claude` was started with.
    pub engine: ClaudeEngine,
    /// `setEngine` was asked: its `claude` starts again once the turn is over.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_switching: bool,
}

/// Where the plugin sits in this session, and whether an organization's hooks pass it by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DesktopOrg {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub marketplace: Option<DesktopMarketplace>,
    /// False when the organization seats the plugin, so `--plugin-dir` was not passed.
    pub uses_plugin_dir: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub plugin_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub tier: Option<DesktopPluginTier>,
    /// Whether an organization's managed settings govern the session, when it can tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub is_managed: Option<bool>,
    /// Another plugin sent a prompt past this one's hook, once in this session.
    #[serde(default)]
    pub has_skipped_prompt: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DesktopMarketplace {
    Installed,
    Current,
    Repaired,
    Unavailable,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DesktopPluginTier {
    Prepend,
    User,
    Append,
    Builtin,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DesktopWorktreeBase {
    Fresh,
    Head,
    #[serde(other)]
    Unknown,
}

/// What the session has used, as the CLI's status line knows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DesktopUsage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub context_tokens: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub context_window: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub context_percent: Option<f64>,
    #[serde(default)]
    pub rate_limits: Vec<DesktopRateLimit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cost_usd: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DesktopRateLimit {
    /// The CLI's word for the window, such as `five_hour`.
    pub kind: String,
    pub percent_used: f64,
    /// When the window starts over, as the CLI wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub resets_at: Option<String>,
}

/// What the context holds, by kind, as `/context` counts it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DesktopContext {
    pub total: f64,
    pub max: f64,
    pub percent: f64,
    #[serde(default)]
    pub categories: Vec<DesktopContextCategory>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DesktopContextCategory {
    pub name: String,
    pub tokens: f64,
    /// The CLI's word for what it is.
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DesktopMcpServer {
    pub name: String,
    pub status: DesktopMcpStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub source: Option<DesktopMcpSource>,
    /// How many tools a connected server gives the session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub tools: Option<u32>,
    /// The CLI's own sentence for a server that is not connected.
    #[serde(default)]
    pub error: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DesktopMcpStatus {
    Failed,
    NeedsAuth,
    Blocked,
    Unapproved,
    Pending,
    Connected,
    Disabled,
    #[serde(other)]
    Unknown,
}

/// Where a server is set: Claude Manager's own, one this computer shares, Claude Code's
/// scopes, `--mcp-config`, a plugin, or a claude.ai connector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DesktopMcpSource {
    Cm,
    Host,
    User,
    Local,
    Project,
    Session,
    Plugin,
    Claudeai,
    #[serde(other)]
    Unknown,
}

/// One step of the plan the session keeps (its to-do list).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DesktopPlanItem {
    pub content: String,
    pub status: DesktopPlanStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DesktopPlanStatus {
    Pending,
    InProgress,
    Completed,
    #[serde(other)]
    Unknown,
}

/// A slash command the session offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DesktopSlashCommand {
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// A skill of the person's or the project's, where the CLI tells those from its commands.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_skill: bool,
}

/// Fast mode and the output style, as the CLI last said, and the switches on their way.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DesktopModes {
    /// Absent until the CLI has said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub is_fast: Option<bool>,
    #[serde(default)]
    pub is_switching_fast: bool,
    /// The speeds the model of the next message may run at beside its standard one; empty where
    /// speed is not chosen so.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(as = "Option<Vec<ModelTier>>", optional))]
    pub tiers: Vec<ModelTier>,
    /// The one of them the next message goes at; absent for the standard speed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub tier: Option<String>,
    /// The turn that runs goes at another speed than the next message will.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_switching_tier: bool,
    /// The style in force; absent for the CLI's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub output_style: Option<String>,
    #[serde(default)]
    pub output_styles: Vec<String>,
    /// The CLI listed its styles; otherwise these are the documented ones.
    #[serde(default)]
    pub is_style_list_complete: bool,
    #[serde(default)]
    pub is_style_locked: bool,
    #[serde(default)]
    pub is_switching_style: bool,
}

/// `/effort ultracode` for this session.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DesktopUltracode {
    /// Set only once the CLI's own words confirmed it.
    #[serde(default)]
    pub is_on: bool,
    #[serde(default)]
    pub is_switching: bool,
    /// Switches the CLI has yet to answer: it runs them once idle.
    #[serde(default)]
    pub unanswered: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub reply: Option<DesktopUltracodeReply>,
}

/// The latest word of `/effort ultracode`: that a command finished, not what became of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DesktopUltracodeReply {
    /// Counts up with each reply, so that the same words twice still read as two.
    pub serial: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub is_on: Option<bool>,
    pub text: String,
    /// A switch was waiting for it.
    #[serde(default)]
    pub is_awaited: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DesktopAnnouncements {
    /// Each as written, its line breaks kept; never empty.
    pub texts: Vec<String>,
    /// The organization's managed settings hold every one of them.
    #[serde(default)]
    pub is_from_organization: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DesktopAttention {
    pub reason: AttentionReason,
    #[serde(default)]
    pub message: String,
    /// A card that waited too long moved to the terminal (`ChatNeed::Terminal`'s `isExpired`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_expired: bool,
}
