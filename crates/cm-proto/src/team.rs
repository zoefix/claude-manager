//! Agents on this computer: the programs a person registers to work on tasks. See
//! `docs/delegation.md`.

use serde::{Deserialize, Serialize};

/// One file changed on the branch since the task started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamChangedFile {
    /// Relative to the repository.
    pub path: String,
    /// `None` for a binary file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub added: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub removed: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum HostAgentKind {
    Codex,
    ClaudeCode,
    Gemini,
    /// Google Antigravity's CLI, `agy`.
    Antigravity,
    /// A program the user names, given the task on stdin.
    Custom,
    /// An agent CLI from Claude Manager's catalog (`team.agentCatalog`), named by the agent's
    /// `cli`: it runs in the CLI's own unattended mode and reports in plain text.
    Cli,
}

/// An agent CLI Claude Manager knows how to run unattended (`team.agentCatalog`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AgentCli {
    /// Stable, such as `opencode`.
    pub id: String,
    /// The product's own name, the same in every language.
    pub name: String,
    /// Whether a run of it can be given a model: the agent's own, a card's or a task's. Any
    /// name the CLI itself takes will do.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub takes_model: bool,
    /// Whether it can say which models it has; the model of one that cannot is typed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub lists_models: bool,
    /// The reasoning efforts a run of it can be given, lowest first; empty when it takes none.
    /// A model may lack some of them: what the CLI lists of a model says its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub efforts: Vec<String>,
    /// Whether it takes an effort only together with a model.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub effort_needs_model: bool,
}

/// An agent on this computer that the crew may hand tasks to. It runs as the user,
/// without asking and without a sandbox (`docs/delegation.md`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HostAgent {
    /// Short and stable, such as `a7k2`.
    pub id: String,
    pub name: String,
    pub kind: HostAgentKind,
    /// Which catalog CLI a `cli` agent is; `None` for every other kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cli: Option<AgentCli>,
    /// The program's absolute path on this computer.
    pub program: String,
    /// Fixed arguments; only for `custom`.
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub model: Option<String>,
    /// Reasoning effort passed to the agent (`codex`, `claude_code`, `antigravity` and the
    /// catalog CLIs that take one); `None` uses the agent's own default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub effort: Option<String>,
    /// Tasks it may run at once; at least 1, no upper limit.
    pub concurrency: u32,
    /// What `--version` printed the last time it was checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub version: Option<String>,
    /// Why it cannot run now, in plain words; `None` when it can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub problem: Option<String>,
    /// `codex` only: the `CODEX_HOME` it runs with, so that one computer holds several Codex
    /// sign-ins; absent: Codex's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub codex_home: Option<String>,
}

/// Parameters of `team.addAgent`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewHostAgent {
    pub name: String,
    pub kind: HostAgentKind,
    /// The catalog id (`AgentCli::id`) of a `cli` agent; only for that kind.
    #[serde(default)]
    pub cli: Option<String>,
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default = "one")]
    pub concurrency: u32,
    #[serde(default)]
    pub codex_home: Option<String>,
}

/// Parameters of `team.updateAgent`; replaces every field but the id and kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateHostAgent {
    pub agent: String,
    pub name: String,
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    pub concurrency: u32,
    #[serde(default)]
    pub codex_home: Option<String>,
}

/// Names one agent on this computer by its id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HostAgentTarget {
    pub agent: String,
}

/// An agent program found on this computer's `PATH` (`team.detectAgents`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DetectedHostAgent {
    pub kind: HostAgentKind,
    /// Which catalog CLI it is, for `cli`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cli: Option<AgentCli>,
    pub program: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub version: Option<String>,
}

fn one() -> u32 {
    1
}

/// One model an agent offers, read from the agent itself (`team.agentOptions`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AgentModel {
    /// What the agent takes as its model setting.
    pub id: String,
    /// The full name of the model `id` stands for, when the agent says one: Claude Code's `opus`
    /// is `claude-opus-5-6`, and it takes either.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub model: Option<String>,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub description: Option<String>,
    /// Reasoning efforts this model accepts, in the agent's order; empty when it takes none.
    pub efforts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub default_effort: Option<String>,
    /// Speeds this model may run at besides the standard one (Codex's Fast, Ultrafast), as the
    /// agent lists them for the plan it is signed in with; empty when it lists none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<AgentTier>>"))]
    pub tiers: Vec<AgentTier>,
    /// The model the agent uses when none is set.
    pub is_default: bool,
}

/// One speed an agent's model may run at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AgentTier {
    /// What the agent takes as its service tier (`priority`, `ultrafast`).
    pub id: String,
    /// `Fast`, `Ultrafast`: the agent's own name for it.
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub description: Option<String>,
}

/// The tier that asks an agent for its standard speed whatever it is set to.
pub use cm_chat_proto::STANDARD_TIER;

/// Result of `team.agentOptions`: the models an agent offers right now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AgentOptions {
    pub models: Vec<AgentModel>,
    /// Why the list could not be read, in plain words; `models` is then empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub problem: Option<String>,
}

/// Parameters of `team.agentOptions`; works before the agent is registered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentOptionsQuery {
    pub kind: HostAgentKind,
    /// The catalog id (`AgentCli::id`) of a `cli` agent; only for that kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cli: Option<String>,
    pub program: String,
    /// Ask the agent again instead of using the last answer.
    #[serde(default)]
    pub refresh: bool,
    /// `codex` only: list what the sign-in in this `CODEX_HOME` offers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub codex_home: Option<String>,
}

#[cfg(test)]
#[path = "team_tests.rs"]
mod tests;
