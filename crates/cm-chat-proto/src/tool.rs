use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::crew_call::CrewCall;
use crate::item::ImageType;

/// A tool call of the main loop. A subagent's calls are not items: they go to the desktop's tasks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ToolCall {
    /// The CLI's id of the call.
    pub call: String,
    /// The CLI's name of the tool: `Bash`, `Edit`, `mcp__server__tool`.
    pub name: String,
    pub category: ToolCategory,
    /// Calls in a row share it, and the phone shows them as one summary line.
    pub group: String,
    /// What it acts on in one line: a command, a file name, a host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub target: Option<String>,
    pub state: ToolState,
    /// The CLI's worktree isolation refused it: something to explain, not a failure.
    #[serde(default)]
    pub is_blocked: bool,
    /// The person, or a rule in their stead, turned it down: it never ran (Codex).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_refused: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub file_change: Option<FileChange>,
    /// What the call was given, each string and the whole bounded (desktop).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional, type = "unknown"))]
    pub input: Option<Value>,
    /// What it gave back, its start and end when long.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub output: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub output_total: Option<u32>,
    /// What a call that ended well gave back, typed (desktop).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub detail: Option<ToolDetail>,
    /// When it ended, as this conversation heard it; with the item's `at`, how long it took.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub ended_at: Option<Timestamp>,
    /// A call of 駕駛員's tools, for a viewer that gets neither `input` nor `output` (a phone):
    /// what it came to. The desktop reads those itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(skip))]
    pub crew: Option<Box<CrewCall>>,
}

/// Which phrase of a group's summary a call counts under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ToolCategory {
    Read,
    Edit,
    Create,
    Command,
    Search,
    Web,
    Agent,
    Other,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ToolState {
    Running,
    Done,
    Error,
    /// The turn was stopped before the call ended.
    Stopped,
    #[serde(other)]
    Unknown,
}

/// The change a call made to one file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FileChange {
    pub path: String,
    pub added: u32,
    pub removed: u32,
    #[serde(default)]
    pub is_created: bool,
}

/// What a finished call gave back, as the CLI typed it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ToolDetail {
    Bash {
        stdout: String,
        stderr: String,
        #[serde(default)]
        is_interrupted: bool,
        #[serde(default)]
        note: String,
        /// Characters the plugin cut from the output.
        #[serde(default)]
        cut_chars: u32,
    },
    Patch {
        path: String,
        #[serde(default)]
        hunks: Vec<PatchHunk>,
        #[serde(default)]
        is_new_file: bool,
        #[serde(default)]
        cut_lines: u32,
    },
    Sources {
        #[serde(default)]
        query: String,
        #[serde(default)]
        sources: Vec<Source>,
    },
    Fetch {
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        code: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional, type = "number"))]
        bytes: Option<u64>,
    },
    Image {
        media_type: ImageType,
        /// Base64; left out of all but the newest images.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        data: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional, type = "number"))]
        bytes: Option<u64>,
    },
    /// What the subagent an `Agent` call started last ran on, as its own record says (the
    /// desktop's tasks).
    Agent {
        model: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        effort: Option<String>,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PatchHunk {
    pub old_start: u32,
    pub old_lines: u32,
    pub new_start: u32,
    pub new_lines: u32,
    #[serde(default)]
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub title: String,
    pub url: String,
}
