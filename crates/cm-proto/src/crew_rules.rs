//! Fewer approvals (`docs/crew.md`〈指令核准〉): rules 駕駛員 proposes for its goal and only the
//! person makes active, the scripts members ask to run as they were read, and several approvals
//! decided at once.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Most rules of one goal that are proposed or active.
pub const MAX_CREW_RULES: usize = 32;
/// Longest value of a rule, in characters.
pub const MAX_CREW_RULE_CHARS: usize = 1000;
/// Most commands `crew.approveMany` decides at once.
pub const MAX_CREW_APPROVALS: usize = 50;
/// Longest script an approval card shows, in bytes.
pub const MAX_CREW_SCRIPT_BYTES: usize = 64 * 1024;
/// Most entries of one `crew.ruleHits`.
pub const MAX_CREW_RULE_HITS: u32 = 100;

/// What a rule lets through without a question.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewRuleKind {
    /// This very command, blanks around it aside.
    Exact,
    /// A command that starts with these words and has no shell syntax (`;|&$()<>`, a backquote,
    /// a new line).
    Prefix,
    /// Reading the files of this folder with a program that only reads, or copying them into
    /// the task's own folder.
    Read,
    /// Running this program, by its path.
    Tool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewRuleState {
    /// 駕駛員 proposed it; it waits for the person.
    Proposed,
    Active,
    Declined,
    Revoked,
}

/// A rule of a goal's: what it lets members run without asking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewRule {
    pub id: String,
    pub goal: String,
    pub kind: CrewRuleKind,
    /// The command, its start, the folder or the program.
    pub value: String,
    /// Why 駕駛員 proposes it, in its words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub reason: Option<String>,
    pub state: CrewRuleState,
    pub proposed_at: Timestamp,
    /// When the person confirmed, declined or revoked it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub decided_at: Option<Timestamp>,
    /// How many commands it approved.
    #[serde(default, skip_serializing_if = "is_zero")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<u32>"))]
    pub hits: u32,
    /// When it last approved one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub hit_at: Option<Timestamp>,
}

fn is_zero(count: &u32) -> bool {
    *count == 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewRuleDecision {
    /// A proposed rule becomes active.
    Confirm,
    /// A proposed rule is not taken.
    Decline,
    /// An active rule ends.
    Revoke,
}

/// `crew.decideRule`: only the person makes a rule active, and may end it any time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DecideCrewRule {
    pub goal: String,
    pub rule: String,
    pub decision: CrewRuleDecision,
}

/// `crew.ruleHits`: the commands a goal's rules approved, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewRuleHitsQuery {
    pub goal: String,
    /// Only this rule's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub rule: Option<String>,
    /// 1–[`MAX_CREW_RULE_HITS`]; 50 when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub limit: Option<u32>,
}

/// A command a rule approved without asking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewRuleHit {
    pub rule: String,
    pub task: String,
    /// The command, verbatim.
    pub command: String,
    pub at: Timestamp,
}

/// How a script a member asks to run compares with the version approved last in its goal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewScriptChange {
    /// Never approved in this goal.
    New,
    /// As it was when it was approved last.
    Same,
    /// Changed since it was approved last.
    Changed,
}

/// The project's script a command runs (`bash`, `sh` or `python3` with a file, or `./file`), as
/// Claude Manager read it when the member asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewScript {
    /// As the command names it, from the task's folder.
    pub path: String,
    /// Its SHA-256 then, in hex.
    pub sha256: String,
    /// Its size then; a script past 32 MiB has no fingerprint, so this stays far below 2^53.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub bytes: u64,
    pub change: CrewScriptChange,
}

/// `crew.commandScript`: the script of a task's open question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewCommandScriptQuery {
    pub task: String,
    pub question: String,
}

/// The version of a script approved last in its goal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewApprovedScript {
    pub sha256: String,
    pub at: Timestamp,
    /// From it to the script asked now, as a unified diff; none when either is not text, or
    /// they differ too much to show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub diff: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewCommandScript {
    pub script: CrewScript,
    /// Its text when asked; none when it is not text or longer than [`MAX_CREW_SCRIPT_BYTES`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub text: Option<String>,
    /// With `change` `changed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub approved: Option<CrewApprovedScript>,
}

/// One command of `crew.approveMany`: the task, and its question as the person read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewApprovalTarget {
    pub task: String,
    pub question: String,
}

/// `crew.approveMany`: the person decides several commands the same way at once; each answers
/// for itself, as `crew.approve` would.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApproveCrewCommands {
    /// 1–[`MAX_CREW_APPROVALS`].
    pub items: Vec<CrewApprovalTarget>,
    pub approve: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub note: Option<String>,
    /// With `approve`: as `crew.approve`'s.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub always: bool,
}
