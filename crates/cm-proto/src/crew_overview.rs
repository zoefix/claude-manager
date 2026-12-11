//! Seeing and steering many tasks at once: what waits for the person (`crew.inbox`), one day's
//! page (`crew.digest`), batches, forks, variants and liveness (`docs/crew.md`).

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::crew_asks::CrewUrgency;
use crate::crew_rules::{CrewRule, CrewScript};
use crate::crew_tasks::{CrewClosedHow, CrewPassedOn, CrewTask, CrewWiderFolder};
use crate::team_quota::TeamQuotaReading;
use crate::teams::{TeamMemberName, TeamMemberRef};

/// Most items of one inbox.
pub const MAX_CREW_INBOX: usize = 100;
/// Most entries of each list of a day's page.
pub const MAX_CREW_DIGEST_ENTRIES: usize = 200;
/// Most tasks one batch takes.
pub const MAX_CREW_BATCH: usize = 200;
/// Most path prefixes of one task's scope.
pub const MAX_CREW_SCOPE: usize = 20;
/// Longest path prefix of a scope, in characters.
pub const MAX_CREW_SCOPE_CHARS: usize = 200;
/// Most overlapping tasks and out-of-scope paths a task names.
pub const MAX_CREW_WARNINGS: usize = 20;
/// Fewest and most members one spec goes to at once.
pub const MIN_CREW_VARIANTS: usize = 2;
pub const MAX_CREW_VARIANTS: usize = 3;
/// Most parts of a card's spec template.
pub const MAX_CREW_TEMPLATE_PARTS: usize = 12;
/// Longest part of a spec template, in characters.
pub const MAX_CREW_TEMPLATE_CHARS: usize = 40;
/// Most handbook sections a card or a task takes along.
pub const MAX_CREW_HANDBOOK_SECTIONS: usize = 16;
/// As much of the handbook's sections as goes with a task, in bytes.
pub const MAX_CREW_SECTION_BYTES: usize = 8 * 1024;

/// The same spec given to several members: pick one to merge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewVariant {
    /// Shared by the tasks of one fan-out.
    pub group: String,
    /// 1-based.
    pub index: u32,
    pub of: u32,
}

/// The last tool a task's member called.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewToolCall {
    pub text: String,
    pub at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewInboxKind {
    /// A member asks the person: `task`, `id` (the question), `text`, `options`.
    Question,
    /// A member asks to run a command: `task`, `id` (the question), `text` (why), `detail`
    /// (the command, verbatim).
    Approval,
    /// The lead's `ask_user`: `id` (the ask), `text`, `options`, `recommended`.
    Ask,
    /// A report's line for the person: `task`, `id` (the ask), `text`.
    Report,
    /// A goal's branch waits for the person's yes before it lands: `goal`.
    Merge,
    /// 駕駛員 merged a task where the project asks before handing in: `task`, `detail` (the
    /// hand-in command that runs on this computer once the person hands it in, verbatim).
    HandIn,
    /// A proposed lineup: `goal`, `id` (the lineup), `text` (its intro).
    Lineup,
    /// An account needs a folder only the person can give: `folder`, `goal`, `task`.
    Folder,
    /// A worker is signed out: `worker`.
    SignIn,
    /// An account needs Claude Code authorized once: `worker`.
    Authorize,
    /// An account cannot load the remote managed settings its organization requires: `worker`.
    OrgSettings,
    /// A menu of Claude Code's own holds the lead's terminal: `goal`.
    LeadMenu,
    /// A question card waits in the lead's chat: `goal`.
    ChatCard,
    /// Another goal's lead opened a goal: `goal`, `id` (the ask), `text` (the title of the goal
    /// whose lead opened it).
    NewGoal,
    /// 駕駛員 proposes a rule for its goal, which only the person makes active: `goal`, `id` (the
    /// rule), `rule`.
    Rule,
}

/// One thing that waits for the person, as data; the app words it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewInboxItem {
    /// Stable while it waits.
    pub key: String,
    pub kind: CrewInboxKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub goal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub task: Option<String>,
    /// The task's or the goal's title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub worker: Option<TeamMemberName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub recommended: Option<String>,
    /// `ask`: how soon, and by when, the lead needs the answer.
    #[serde(default, skip_serializing_if = "CrewUrgency::is_normal")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<CrewUrgency>"))]
    pub urgency: CrewUrgency,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub due: Option<Timestamp>,
    /// An approval's plain words on what the command does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub summary: Option<String>,
    /// An approval put to 駕駛員 first: passed on with its advice, or not decided in time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub passed_on: Option<CrewPassedOn>,
    /// An approval's script, as it was read when asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub script: Option<CrewScript>,
    /// The rule proposed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub rule: Option<CrewRule>,
    /// The question, ask or lineup to act on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub folder: Option<CrewWiderFolder>,
    pub at: Timestamp,
}

/// `crew.inbox` and the event of the same name: everything of a project that waits for the
/// person, by urgency, then oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewInbox {
    pub project: String,
    pub items: Vec<CrewInboxItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewDay {
    Today,
    Yesterday,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewDigestQuery {
    pub project: String,
    pub day: CrewDay,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewDigestEntry {
    pub task: String,
    pub goal: String,
    pub title: String,
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub reference: Option<String>,
    pub member_name: String,
    /// When it was merged or returned, or since when it works or waits.
    pub at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub how: Option<CrewClosedHow>,
    /// Why it was returned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewDigestQuota {
    pub worker: TeamMemberRef,
    pub name: String,
    pub windows: Vec<TeamQuotaReading>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub holds_new_starts: bool,
}

/// `crew.digest`: one day of a project on one page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewDigest {
    pub project: String,
    pub day: CrewDay,
    /// The day's bounds on this computer's clock.
    pub from: Timestamp,
    pub to: Timestamp,
    /// Merged that day.
    pub merged: Vec<CrewDigestEntry>,
    /// Rejected by a hand-in or discarded that day.
    pub returned: Vec<CrewDigestEntry>,
    /// Under way now (today only).
    pub working: Vec<CrewDigestEntry>,
    /// Waiting now (today only).
    pub waiting: Vec<CrewDigestEntry>,
    /// Waiting for the person now.
    pub boss: Vec<CrewInboxItem>,
    /// Every worker of the project.
    pub quota: Vec<CrewDigestQuota>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewBatchAction {
    /// With `text`.
    Send,
    /// With `how`: `accepted` or `kept` only.
    Close,
    /// With `member`.
    Move,
    Stop,
    /// Ahead of everything that waits.
    First,
    /// A stopped task goes on.
    Continue,
}

/// `crew.batch`: one action on several tasks; each answers for itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewBatch {
    /// 1–[`MAX_CREW_BATCH`] ids.
    pub tasks: Vec<String>,
    pub action: CrewBatchAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub how: Option<CrewClosedHow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub member: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewBatchOutcome {
    /// The task's id.
    pub id: String,
    /// As it is now, when the action took.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub task: Option<CrewTask>,
    /// Why it did not, in plain words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub error: Option<String>,
    /// With `error`: the refusal reason a client words it by (`handed_in`, `not_now`, …), as
    /// `params.reason` of the same call on one task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub reason: Option<String>,
}

/// `crew.forkTask`: a new task with the same spec plus a direction, from the original's branch
/// as it is now; the original goes on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ForkCrewTask {
    pub task: String,
    /// What the new one tries instead.
    pub direction: String,
    /// A member card's id; absent: the original's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub member: Option<String>,
}
