//! The task panel: what the session has running on the side, as the desktop shows it. Each
//! task's text is bounded here; a background command's whole output is `chat.ask`'s
//! `read_task_output`.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::tool::ToolState;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DesktopTask {
    /// The call that started it when there was one, else the CLI's own id for it.
    pub id: String,
    pub kind: DesktopTaskKind,
    pub title: String,
    /// Which agent it runs, or the CLI's word for a kind of task without a name here.
    #[serde(default)]
    pub detail: String,
    /// A background command's command line, to show.
    #[serde(default)]
    pub command: String,
    pub state: DesktopTaskState,
    /// It outlives the call that started it: the turn may end while it runs.
    #[serde(default)]
    pub is_background: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub started_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub ended_at: Option<Timestamp>,
    /// What the CLI calls it: an agent's id, or a background task's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cli_id: Option<String>,
    /// The newest [`crate::limits::DESKTOP_TASK_STEPS`] calls a subagent made, oldest first.
    #[serde(default)]
    pub steps: Vec<DesktopTaskStep>,
    /// How many calls it made in all.
    #[serde(default)]
    pub step_count: u32,
    /// The CLI's own line on how it ended.
    #[serde(default)]
    pub summary: String,
    /// A subagent's answer, or the tail of what a command wrote: its first
    /// [`crate::limits::DESKTOP_TASK_RESULT_BYTES`].
    #[serde(default)]
    pub result: String,
    /// The whole result's length in bytes when `result` holds only its start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub result_total: Option<u32>,
    /// The subagent handed its report back: what else comes as its result only points to it.
    #[serde(default)]
    pub is_handed_back: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub effort: Option<String>,
    /// The branch of the worktree a subagent works in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub branch: Option<String>,
    /// The `cliId` of the subagent that started it; none for one of the main loop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub parent: Option<String>,
    /// A `stopTask` for it waits on the CLI's answer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_stopping: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DesktopTaskKind {
    Agent,
    Shell,
    Monitor,
    Workflow,
    Other,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DesktopTaskState {
    Running,
    Done,
    Failed,
    Stopped,
    #[serde(other)]
    Unknown,
}

/// A call a subagent made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DesktopTaskStep {
    pub id: String,
    pub tool: String,
    /// What the call was given, bounded as a tool's input is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional, type = "unknown"))]
    pub input: Option<Value>,
    pub state: ToolState,
    /// What it gave back: its first [`crate::limits::DESKTOP_STEP_OUTPUT_BYTES`].
    #[serde(default)]
    pub output: String,
    pub started_at: Timestamp,
    /// The CLI's worktree isolation refused it.
    #[serde(default)]
    pub is_blocked: bool,
    /// Turned down, as [`crate::ToolCall::is_refused`] has it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_refused: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub ended_at: Option<Timestamp>,
}

/// A task still running, as the app lists it beside the conversation that runs it
/// (`chat.tasks`): enough to name it, say what runs it and for how long, and its latest call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DesktopRunningTask {
    /// The task's id in the conversation's panel ([`DesktopTask::id`]).
    pub id: String,
    pub kind: DesktopTaskKind,
    /// At most [`crate::limits::RUNNING_TITLE_CHARS`].
    pub title: String,
    /// Which agent it runs; at most [`crate::limits::RUNNING_DETAIL_CHARS`].
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub is_background: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub started_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cli_id: Option<String>,
    /// The `cliId` of the subagent that started it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub effort: Option<String>,
    /// A subagent's latest call: no output, and of its input only the first
    /// [`crate::limits::RUNNING_STEP_FIELDS`] plain fields, each string cut to
    /// [`crate::limits::RUNNING_STEP_STRING_BYTES`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub latest_step: Option<DesktopTaskStep>,
}
