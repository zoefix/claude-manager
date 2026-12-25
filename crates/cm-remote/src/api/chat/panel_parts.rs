//! The parts of a [`ChatPanel`](super::ChatPanel), each made by the computer field by field from
//! what its own app shows beside a conversation. None names a place of the computer: not the
//! session's folder, not the CLI, not the plugin's folders. Numbers a person reads as a share are
//! whole percents.

use std::fmt;

use cm_chat_proto::{ClaudeEngine, Timestamp, Usd};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::api::lenient::or_unknown;
use crate::redact::Length;

/// One step of the plan the conversation keeps: its to-do list.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelPlanItem {
    #[serde(default)]
    pub content: String,
    #[serde(default, deserialize_with = "or_unknown")]
    pub status: PanelPlanStatus,
}

impl fmt::Debug for PanelPlanItem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PanelPlanItem")
            .field("content", &Length(self.content.len()))
            .field("status", &self.status)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PanelPlanStatus {
    Pending,
    InProgress,
    Completed,
    #[default]
    #[serde(other)]
    Unknown,
}

/// What the conversation has used, as Claude Code's status line knows it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelUsage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    /// 0–100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_percent: Option<u8>,
    #[serde(default)]
    pub rate_limits: Vec<PanelRateLimit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<Usd>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelRateLimit {
    /// The window, named as [`QuotaWindow::kind`](crate::api::QuotaWindow::kind) names one.
    #[serde(default)]
    pub kind: String,
    /// 0–100.
    #[serde(default)]
    pub percent_used: u8,
    /// When the window starts over, as Claude Code wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<String>,
}

/// What the context holds, by kind, as `/context` counts it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelContext {
    #[serde(default)]
    pub total: u64,
    #[serde(default)]
    pub max: u64,
    /// 0–100.
    #[serde(default)]
    pub percent: u8,
    #[serde(default)]
    pub categories: Vec<PanelContextCategory>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelContextCategory {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub tokens: u64,
    /// Claude Code's word for what it is.
    #[serde(default)]
    pub kind: String,
}

/// An MCP server of the conversation; `chat.setting` with `reconnectMcp` names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelMcpServer {
    pub name: String,
    #[serde(default, deserialize_with = "or_unknown")]
    pub status: PanelMcpStatus,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "or_unknown"
    )]
    pub source: Option<PanelMcpSource>,
    /// How many tools a connected server gives the conversation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<u32>,
    /// Claude Code's own sentence for a server that is not connected.
    #[serde(default)]
    pub error: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PanelMcpStatus {
    Failed,
    NeedsAuth,
    Blocked,
    Unapproved,
    Pending,
    Connected,
    Disabled,
    #[default]
    #[serde(other)]
    Unknown,
}

/// Where a server is set: Claude Manager's own, one this computer shares, Claude Code's scopes,
/// the session's flags, a plugin, or a claude.ai connector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PanelMcpSource {
    Cm,
    Host,
    User,
    Local,
    Project,
    Session,
    Plugin,
    Claudeai,
    #[default]
    #[serde(other)]
    Unknown,
}

/// A slash command the conversation offers, and where it lands when sent from a phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelCommand {
    /// Without the `/`.
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, deserialize_with = "or_unknown")]
    pub route: SlashRoute,
}

/// What a slash command does when a phone sends it, as the computer's own app sorts them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SlashRoute {
    /// It goes to the conversation, and what it says comes back as a `command` item.
    Conversation,
    /// The phone opens its own view of it rather than sending it.
    Context,
    Model,
    Effort,
    Cost,
    Usage,
    /// It opens a screen of Claude Code's own in the computer's terminal: the computer refuses
    /// it from a phone with `unsupported{terminalMenu}`.
    Terminal,
    #[default]
    #[serde(other)]
    Unknown,
}

/// What the terminal shows under its logo from the settings' `companyAnnouncements`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelAnnouncements {
    /// Each as written, its line breaks kept; never empty.
    #[serde(default)]
    pub texts: Vec<String>,
    /// The organization's managed settings hold every one of them.
    #[serde(default)]
    pub is_from_organization: bool,
}

impl fmt::Debug for PanelAnnouncements {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PanelAnnouncements")
            .field("texts", &self.texts.len())
            .field("is_from_organization", &self.is_from_organization)
            .finish()
    }
}

/// A subagent, a background command or another task the conversation runs on the side.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelTask {
    /// What `chat.stopTask` and `chat.taskOutput` name it by.
    pub id: String,
    #[serde(default, deserialize_with = "or_unknown")]
    pub kind: PanelTaskKind,
    #[serde(default)]
    pub title: String,
    /// Which agent it runs, or Claude Code's word for a kind of task without a name here.
    #[serde(default)]
    pub detail: String,
    /// A background command's command line, to show.
    #[serde(default)]
    pub command: String,
    #[serde(default, deserialize_with = "or_unknown")]
    pub state: PanelTaskState,
    /// It outlives the call that started it: the turn may end while it runs.
    #[serde(default)]
    pub is_background: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<Timestamp>,
    /// Claude Code's own id of it, and of the subagent that started it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cli_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// How many calls it made in all, and the tool of the latest.
    #[serde(default)]
    pub step_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_tool: Option<String>,
    /// Claude Code's own line on how it ended.
    #[serde(default)]
    pub summary: String,
    /// The start of a subagent's answer or of what a command wrote, at most
    /// [`PANEL_TASK_RESULT_BYTES`](crate::api::limits::PANEL_TASK_RESULT_BYTES); `chat.taskOutput`
    /// has all of it.
    #[serde(default)]
    pub result: String,
    /// The whole result's length in bytes when `result` holds only its start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_total: Option<u32>,
    /// The subagent handed its report back: what else comes as its result only points to it.
    #[serde(default)]
    pub is_handed_back: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The branch of the worktree a subagent works in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// A stop for it waits on Claude Code's answer.
    #[serde(default)]
    pub is_stopping: bool,
}

impl fmt::Debug for PanelTask {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PanelTask")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("state", &self.state)
            .field("result", &Length(self.result.len()))
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PanelTaskKind {
    Agent,
    Shell,
    Monitor,
    Workflow,
    Other,
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PanelTaskState {
    Running,
    Done,
    Failed,
    Stopped,
    #[default]
    #[serde(other)]
    Unknown,
}

/// Fast mode and the output style, as Claude Code last said, and the switches on their way.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelModes {
    /// Absent until Claude Code has said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_fast: Option<bool>,
    #[serde(default)]
    pub is_switching_fast: bool,
    /// The style in force; absent for Claude Code's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_style: Option<String>,
    #[serde(default)]
    pub output_styles: Vec<String>,
    /// Claude Code listed its styles; otherwise these are the documented ones.
    #[serde(default)]
    pub is_style_list_complete: bool,
    /// The style cannot be changed in this conversation.
    #[serde(default)]
    pub is_style_locked: bool,
    #[serde(default)]
    pub is_switching_style: bool,
    /// `codex`: the speeds the conversation's model lists besides the standard one, in its own
    /// order, for `chat.setting`'s `tier`. Only Codex's models list any, and `isFast` is only
    /// Claude Code's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tiers: Vec<PanelTier>,
    /// `codex`: the id of the one the next message goes at; absent for the standard speed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<String>,
    /// `codex`: the turn that runs goes at another speed than the next message will.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_switching_tier: bool,
}

/// A speed one of Codex's models lists.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelTier {
    pub id: String,
    /// Codex's own name for it: `Fast`.
    #[serde(default)]
    pub label: String,
    /// What Codex says of it, in English.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// `/effort ultracode` for this conversation.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelUltracode {
    /// Set only once Claude Code's own words confirmed it.
    #[serde(default)]
    pub is_on: bool,
    #[serde(default)]
    pub is_switching: bool,
}

/// Whose sign-in the conversation works with (`docs/engines.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelEngine {
    /// What the conversation chose; absent: the account's setting.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::api::lenient::or_none"
    )]
    pub choice: Option<ClaudeEngine>,
    /// What its `claude` was started with; absent when this version cannot name it.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::api::lenient::or_none"
    )]
    pub engine: Option<ClaudeEngine>,
    /// A change was asked: its `claude` starts again once the turn is over.
    #[serde(default)]
    pub is_switching: bool,
}

/// What a permission card still waiting was given, for the phone to draw an edit as a
/// comparison: the card item carries the subject and detail every viewer shows.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelCardInput {
    /// The card's item id.
    pub card: String,
    /// What the tool was given, bounded as the chat contract bounds a tool call's input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<Value>,
}

impl fmt::Debug for PanelCardInput {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PanelCardInput")
            .field("card", &self.card)
            .field("has_input", &self.input.is_some())
            .finish()
    }
}

/// What became of a `chat.setting` or a `chat.stopTask` Claude Code had to answer, by the key it
/// was sent with: the request answers at once, and Claude Code's word comes later, here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelOutcome {
    pub key: String,
    #[serde(default, deserialize_with = "or_unknown")]
    pub result: PanelOutcomeResult,
    /// Claude Code's own sentence for why not, when it gave one: at most 300 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PanelOutcomeResult {
    Done,
    /// Claude Code did not answer in time; it may still act on it once idle.
    Unconfirmed,
    /// It refused: a task that will not stop is stopped in the computer's terminal.
    Failed,
    #[default]
    #[serde(other)]
    Unknown,
}
