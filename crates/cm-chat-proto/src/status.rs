use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::codex::CodexBlock;
use crate::engine::EngineBlock;
use crate::item::ChatImage;

/// Where a conversation stands, for its header and the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatStatus {
    pub state: ConversationState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub need: Option<ChatNeed>,
    /// Its `claude` runs; otherwise only its record is there, and a `send` resumes it.
    #[serde(default)]
    pub is_live: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub turn_started_at: Option<Timestamp>,
    /// Output tokens of the running turn so far.
    #[serde(default)]
    pub turn_tokens: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cannot_send: Option<CannotSend>,
    /// Why a conversation that runs nowhere (`cannotSend: notRunning`) cannot be taken up again
    /// from here; none when it can. Only a daemon that takes conversations up for phones says
    /// it, and only to phones; to windows as well when Codex has it no more, or put away.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cannot_resume: Option<CannotResume>,
    /// A turn ended that nobody has seen since (`chat.seen`), as the list's `isUnseen`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_unseen: bool,
    /// It could not start: its engine waits for the person at the computer. Said only to phones;
    /// the desktop reads it off the host.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_unknown"
    )]
    #[cfg_attr(feature = "ts", ts(skip))]
    pub engine_block: Option<Box<EngineBlock>>,
    /// It could not start: its account's Linux was not there for it. Said only to phones, as
    /// `engine_block` is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(skip))]
    pub cannot_start: Option<CannotStart>,
    /// It could not start: its account's Codex waits for the person at the computer. Said only to
    /// phones given [`Capability::Codex`](crate::Capability::Codex).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_unknown"
    )]
    #[cfg_attr(feature = "ts", ts(skip))]
    pub codex_block: Option<Box<CodexBlock>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ConversationState {
    NeedsApproval,
    NeedsAnswer,
    NeedsPlanReview,
    Replying,
    /// Its `claude` runs and waits for the person.
    Idle,
    /// Its `claude` is not running: only the record is there.
    Finished,
    /// The last turn failed, or `claude` or the bridge ended abnormally.
    Failed,
    #[serde(other)]
    Unknown,
}

/// What a conversation waits on the person for, structured: each viewer words it itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ChatNeed {
    Approval {
        tool: String,
        subject: String,
    },
    Questions {
        count: u8,
    },
    PlanReview,
    /// The CLI waits in the terminal for something the chat was not given: answer it there.
    Terminal {
        reason: AttentionReason,
        /// It was a card nobody answered while the plugin's hook could wait: it moved to the
        /// CLI's own dialog in the terminal. Older viewers leave it out and read the reason.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
        is_expired: bool,
        /// What holds the keys there, once read off the screen: a menu (reason `menu`), or what
        /// the CLI asks before it begins (reason `dialog`). Older viewers leave it out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        prompt: Option<TerminalPrompt>,
    },
    #[serde(other)]
    Unknown,
}

/// A menu of the CLI's own as the terminal shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TerminalPrompt {
    /// Its first line; empty when none was read.
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(as = "Option<Vec<TerminalOption>>", optional))]
    pub options: Vec<TerminalOption>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TerminalOption {
    pub number: u8,
    pub text: String,
    /// The CLI's cursor is on it: Enter would pick it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_selected: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum AttentionReason {
    Question,
    Plan,
    Permission,
    /// An MCP server asks for something.
    Elicitation,
    /// The CLI's own confirmation, such as one before a switch, which the chat could not answer.
    Dialog,
    /// A menu or screen of the CLI's own that the chat cannot show, such as `/mcp`'s, holds the
    /// terminal's keys: no message reaches the box until it closes. Older viewers read it as
    /// `unknown`.
    Menu,
    #[serde(other)]
    Unknown,
}

/// Why a `send` would not be taken now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CannotSend {
    /// The CLI waits on a dialog in the terminal.
    InTerminal,
    QueueFull,
    /// It is open in this computer's own Claude Code or in another account.
    InUse,
    /// It runs nowhere: only its record is there, and nothing goes in until it is taken up
    /// again. Older viewers read it as `unknown`: they cannot send either way.
    NotRunning,
    #[serde(other)]
    Unknown,
}

/// Why a conversation that runs nowhere cannot be taken up again now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CannotResume {
    /// Its record cannot be read here, so neither its session nor its folder is known.
    NoRecord,
    /// The folder it ran in is gone, or no longer shared with its account in good order.
    FolderGone,
    /// The new conversation engine is off at the computer. No longer sent since 0.1.56, where
    /// it is the only engine.
    EngineOff,
    /// The server paused the new conversation engine. No longer sent since 0.1.56.
    EnginePaused,
    /// Codex has it in its archive: it goes on once it is brought back.
    Archived,
    /// Codex does not have it any more.
    Missing,
    #[serde(other)]
    Unknown,
}

/// Why a conversation could not start, where that is over once something of its account's is back
/// in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CannotStart {
    /// The disk of the account's Linux is on its way to another place.
    DiskMoving,
    /// The disk of the account's Linux is not connected, or cannot be read.
    DiskMissing,
    /// This computer's folder of conversations is not mounted in the account's Linux, whose own
    /// copy of this one may be an old one.
    ConversationsNotMounted,
    #[serde(other)]
    Unknown,
}

/// The session's modes and model, and the choices a viewer may offer.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatControls {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub mode: Option<PermissionModeId>,
    #[serde(default)]
    pub modes: Vec<PermissionModeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub model: Option<String>,
    /// What the account's Claude Code offers, its earlier models last (`ModelChoice::is_older`).
    #[serde(default)]
    pub models: Vec<ModelChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub effort: Option<String>,
    /// The efforts the running model takes, lowest first; empty when it takes none.
    #[serde(default)]
    pub efforts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub switching: Option<Switching>,
    /// The model as a viewer last named it to the CLI (`--model`, `setModel`), in that very
    /// spelling, while the CLI runs on it: the CLI reports its own name (`model`). None when the
    /// CLI picked the model or moved off it since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub picked_model: Option<String>,
    /// What the CLI's own model menu lists, as its plugin said: `models` is these where the
    /// account's list is not known.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(as = "Option<Vec<String>>", optional))]
    pub model_options: Vec<String>,
}

/// The CLI's permission modes, and full access (`bypass`). A viewer never sends `Unknown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PermissionModeId {
    Default,
    AcceptEdits,
    Plan,
    Auto,
    Bypass,
    /// Whatever was not allowed beforehand is refused, never asked about. Only the CLI's settings
    /// or a launch start a session in it: no viewer switches to it.
    DontAsk,
    #[serde(other)]
    Unknown,
}

/// A model to offer, as the account's Claude Code lists it (`claude.models`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ModelChoice {
    /// What `/model` and `--model` take: an alias (`opus`) or a full name.
    pub id: String,
    pub label: String,
    /// What the CLI says it is for, when it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub description: Option<String>,
    /// The full name of the model `id` stands for now (`claude-opus-5-6`), when the CLI said it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub model: Option<String>,
    /// The efforts it takes, lowest first, by the CLI's own words: empty when it takes none,
    /// absent when the CLI said nothing of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub efforts: Option<Vec<String>>,
    /// The effort it goes at where nobody chose one; absent when the CLI said nothing of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub default_effort: Option<String>,
    /// Whether it has fast mode; absent when the CLI said nothing of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub has_fast: Option<bool>,
    /// The speeds it may run at beside its standard one, as the CLI lists them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(as = "Option<Vec<ModelTier>>", optional))]
    pub tiers: Vec<ModelTier>,
    /// An earlier model, which the CLI takes by its full name and lists no more.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_older: bool,
}

/// One speed a model may run at.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ModelTier {
    /// What the CLI takes for it (`priority`).
    pub id: String,
    /// The CLI's own name for it (`Fast`).
    pub label: String,
    /// What the CLI says of it (`1.5x speed, increased usage`), when it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub description: Option<String>,
}

/// The tier that asks for a model's standard speed, whatever the CLI is set to.
pub const STANDARD_TIER: &str = "default";

/// What a switch asked for and the CLI has not confirmed yet; several may be on their way.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Switching {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub mode: Option<PermissionModeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub effort: Option<String>,
}

/// Where a message sent while Claude works is on its way, in a conversation whose messages do
/// not wait for the turn's end. Read, it is a row of the conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum QueuedStage {
    /// Not in Claude Code yet: something holds its box.
    Waiting,
    /// Claude Code has it, and reads it at its next step; it cannot be taken back.
    Handed,
    /// Handed, and what runs is being moved to the background for it.
    Backgrounding,
    /// Handed, and the turn is being stopped for it.
    Interrupting,
    /// Handed, and Claude Code is compacting the conversation first.
    Compacting,
    #[serde(other)]
    Unknown,
}

/// A message sent while Claude was busy: waiting for the turn to end, or on its way to Claude's
/// next step (`stage`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct QueuedMessage {
    pub id: String,
    /// The key of the `send` that queued it.
    pub key: String,
    /// Its first [`crate::limits::MAX_QUEUE_PREVIEW_CHARS`] characters.
    pub text: String,
    #[serde(default)]
    pub images: Vec<ChatImage>,
    /// Its images could not be attached: it stays first, and nothing after it goes.
    #[serde(default)]
    pub is_failed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub stage: Option<QueuedStage>,
}
