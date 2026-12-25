use std::collections::BTreeMap;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::card::Card;
use crate::desktop::DesktopWorktreeBase;
use crate::tool::{FileChange, ToolCall};

/// How a message the app passes on from sub-sessions to their parent begins.
pub const REPORT_HEAD: &str = "[Sub-session update]";

/// Whether a message reads as sub-sessions' report, which the app passed on (`ItemBody::User`'s
/// `isReport`).
pub fn is_report_text(text: &str) -> bool {
    text.starts_with(REPORT_HEAD)
}

/// One row of a conversation's timeline. A later [`ItemBody`] for the same `id` replaces it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatItem {
    pub id: String,
    /// The `seq` it was added at: items sort by it.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub order: u64,
    pub at: Timestamp,
    /// Plain text for a viewer that cannot show `body`, such as one older than its kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub fallback: Option<String>,
    #[serde(deserialize_with = "crate::lenient::or_unknown")]
    pub body: ItemBody,
}

/// What an item is. `textTotal` is the whole text's length in bytes when the item holds only its
/// start; `chat.itemText` gives the rest.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ItemBody {
    User {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        text_total: Option<u32>,
        #[serde(default)]
        images: Vec<ChatImage>,
        /// It waited in the queue until a turn ended.
        #[serde(default)]
        from_queue: bool,
        /// Nobody's words: a scheduled wake-up, another session's message.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
        is_automatic: bool,
        /// What sub-sessions reported back, passed on by the app: not the person's words. A
        /// viewer without `subSessions` never gets it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
        is_report: bool,
        /// Its id in Claude Code's session file, once it is there: what going back to it and
        /// branching from it name. Only a viewer with `terminal` gets it
        /// ([`ChatItem::redact_for`]).
        #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        reference: Option<String>,
    },
    Assistant {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        text_total: Option<u32>,
        #[serde(default)]
        is_streaming: bool,
    },
    Thinking {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        text_total: Option<u32>,
        #[serde(default)]
        is_streaming: bool,
        /// When its last piece came, once the block is over: with `at`, how long Claude thought.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        ended_at: Option<Timestamp>,
    },
    Tool(Box<ToolCall>),
    Card(Box<Card>),
    /// Something to tell the person, by a code such as `turn_stopped`; viewers word it
    /// themselves.
    Notice {
        code: String,
        #[serde(default)]
        params: BTreeMap<String, String>,
    },
    /// Closes a main turn: what it changed and what it took, each when known.
    TurnEnd {
        reason: TurnEndReason,
        #[serde(default)]
        files: Vec<FileChange>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        duration_ms: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        tokens: Option<TurnTokens>,
        /// What the turn cost, as the CLI reported it: only sessions billed by usage say.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional, type = "number"))]
        cost_usd: Option<Usd>,
    },
    /// A slash command's output (desktop).
    Command {
        name: String,
        text: String,
    },
    /// The session started in a worktree, or Claude went into one or out of it (desktop).
    Worktree {
        change: WorktreeChange,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        branch: Option<String>,
        /// What a worktree the session `created` started from; none for any other change.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        base: Option<DesktopWorktreeBase>,
        /// The repository's default branch, which `fresh` starts from, when it was known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        default_branch: Option<String>,
    },
    /// A background task ended (desktop).
    TaskResult {
        task: String,
        title: String,
        state: TaskEnd,
        summary: String,
    },
    #[default]
    #[serde(other)]
    Unknown,
}

/// The codes of [`ItemBody::Notice`], as the desktop's `NoticeCode`.
pub mod notice {
    pub const HISTORY_FAILED: &str = "history_failed";
    pub const HISTORY_PARTIAL: &str = "history_partial";
    /// The turn ended in an error; [`DETAIL`] holds the CLI's words. When a used-up limit ended
    /// it, [`KIND`] is [`USAGE_LIMIT`], with its [`WINDOW`] and [`RESETS_AT`] where known.
    pub const TURN_ERROR: &str = "turn_error";
    /// [`TASKS`] says how many tasks go on in the background, where any do.
    pub const TURN_STOPPED: &str = "turn_stopped";
    /// Cut short only so that the person's message is answered at once.
    pub const TURN_STOPPED_FOR_PERSON: &str = "turn_stopped_for_person";
    /// The turn ended with what the conversation ran on, which was started again since.
    pub const TURN_INTERRUPTED: &str = "turn_interrupted";
    /// Events from the bridge were lost; [`LOST`] says how many.
    pub const EVENTS_LOST: &str = "events_lost";
    pub const SUBMIT_FAILED: &str = "submit_failed";
    /// The terminal's box would not take a message; [`DETAIL`] is `draft` or `dialog`.
    pub const SUBMIT_BLOCKED: &str = "submit_blocked";
    /// An image of a message could not go along, so the message waits for the person. Codex's
    /// engine says which of them it was, [`IMAGE`] from 1 of [`IMAGES`], and why ([`REASON`]).
    pub const IMAGE_FAILED: &str = "image_failed";
    /// A message entered into the terminal started no turn, and the CLI told nothing of it;
    /// [`DETAIL`] is how it begins.
    pub const TURN_NOT_STARTED: &str = "turn_not_started";
    /// An approved plan's mode could not be set; [`DETAIL`] is that mode.
    pub const PLAN_MODE_FAILED: &str = "plan_mode_failed";
    /// A new `claude` would not start in the mode asked for ([`DETAIL`]): the conversation goes
    /// on in the mode it had.
    pub const MODE_SWITCH_FAILED: &str = "mode_switch_failed";
    /// A new `claude` would not start with the sign-in asked for: the conversation goes on with
    /// the one it had.
    pub const ENGINE_SWITCH_FAILED: &str = "engine_switch_failed";
    pub const MODEL_REREAD: &str = "model_reread";
    pub const EFFORT_REREAD: &str = "effort_reread";
    /// The person's yes to a plan of Codex's, whose official words nobody is shown; [`REF`] is
    /// the `ref` that message has.
    pub const PLAN_GO_AHEAD: &str = "codex_plan_go_ahead";

    pub const DETAIL: &str = "detail";
    pub const LOST: &str = "lost";
    pub const TASKS: &str = "tasks";
    pub const KIND: &str = "kind";
    pub const USAGE_LIMIT: &str = "usage_limit";
    /// Claude Code's name for a limit's window, such as `five_hour`.
    pub const WINDOW: &str = "window";
    pub const RESETS_AT: &str = "resetsAt";
    /// What [`HISTORY_PARTIAL`] left out of Claude Code's record: bytes before the part read,
    /// and lines too long to read.
    pub const SKIPPED_BYTES: &str = "skippedBytes";
    pub const SKIPPED_LINES: &str = "skippedLines";
    pub const IMAGE: &str = "image";
    pub const IMAGES: &str = "images";
    /// Why an image did not go: its `format`, its `size`, it is `gone` from the daemon, or the
    /// account's Linux had no `storage` for it.
    pub const REASON: &str = "reason";
    /// The `ref` of the person's message a notice stands for; only a viewer with `terminal` gets
    /// it.
    pub const REF: &str = "ref";
}

/// An image of a message: its id for `chat.image`, and a small preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatImage {
    pub id: String,
    pub media_type: ImageType,
    /// The original's size.
    pub bytes: u32,
    /// Base64 of a preview of at most [`crate::limits::MAX_THUMBNAIL_BYTES`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub thumbnail: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum ImageType {
    #[serde(rename = "image/png")]
    Png,
    #[serde(rename = "image/jpeg")]
    Jpeg,
    #[serde(rename = "image/gif")]
    Gif,
    #[serde(rename = "image/webp")]
    Webp,
    #[serde(other, rename = "unknown")]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum TurnEndReason {
    Done,
    Error,
    /// The person stopped it.
    Stopped,
    #[serde(other)]
    Unknown,
}

/// An amount of US dollars as the CLI reported it, a JSON number. Two amounts are equal when
/// they are the same number to the bit, so that items stay comparable.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Usd(pub f64);

impl PartialEq for Usd {
    fn eq(&self, other: &Self) -> bool {
        self.0.to_bits() == other.0.to_bits()
    }
}

impl Eq for Usd {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TurnTokens {
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub input: u64,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub output: u64,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub cache_read: u64,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub cache_write: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum WorktreeChange {
    Created,
    Opened,
    Entered,
    Left,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum TaskEnd {
    Done,
    Failed,
    Stopped,
    #[serde(other)]
    Unknown,
}
