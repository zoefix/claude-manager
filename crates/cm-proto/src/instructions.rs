//! An account's own instructions for Claude Code, and for Codex: `~/.claude/CLAUDE.md` and
//! `~/.codex/AGENTS.md` inside its Linux. Both are read and saved with the same words, which
//! have Claude's name because plugins know them by it.

use serde::{Deserialize, Serialize};

/// What the file holds, read while Linux runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ClaudeInstructions {
    /// Inside Linux, such as `/home/george/.claude/CLAUDE.md`.
    pub path: String,
    /// Empty when there is no file.
    pub content: String,
    /// Names the content read, for the next save; `None` when there is no file.
    pub revision: Option<String>,
    /// The largest content accepted, in bytes of UTF-8.
    pub max_bytes: u32,
}

/// Replaces the file, creating its folder if needed, only while it still holds `revision`
/// (`None`: no file). Otherwise `instructions_changed`, and nothing is written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SetClaudeInstructions {
    pub instance: String,
    pub content: String,
    pub revision: Option<String>,
}
