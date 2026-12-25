//! What keeps an account's Codex from a conversation, as a phone is told it.

use serde::{Deserialize, Serialize};

use crate::id::InstanceId;

/// Why no conversation with the account's Codex starts until the person does something at the
/// computer, as [`EngineBlock`](crate::EngineBlock) says it of Claude Code's sign-ins. Only a phone
/// given [`Capability::Codex`](crate::Capability::Codex) is told it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexBlock {
    pub account: InstanceId,
    #[serde(default, deserialize_with = "crate::lenient::or_unknown")]
    pub problem: CodexProblem,
    /// With `settingsBroken`: the MCP server that both the folder's own `.codex/config.toml` and
    /// the account's settings name, each reached in another way. Absent when it is the account's
    /// `~/.codex/config.toml` that Codex cannot read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CodexProblem {
    /// The account does not have it, or it is not installed in its Linux, or could not be.
    NotInstalled,
    SignedOut,
    /// OpenAI would not renew the sign-in: it needs a new one.
    SignInEnded,
    SettingsBroken,
    /// Its service in the account's Linux does not start, or stopped answering.
    ServerFailed,
    #[default]
    #[serde(other)]
    Unknown,
}
