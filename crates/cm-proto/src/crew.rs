//! 協作 (`docs/crew.md`): projects with member cards, and goals (目標), each one 駕駛員
//! conversation. 駕駛員 names the member of every task; nothing is ever moved to another member
//! by the program.

use cm_model::{FolderId, InstanceId, Provider};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::chat::{ChatRef, ClaudeEngine};
use crate::crew_asks::CrewAsk;
use crate::crew_board::CrewBoardMode;
use crate::crew_handin::CrewHandInCommands;
use crate::crew_rules::CrewRule;
use crate::crew_tasks::{CrewShortage, CrewWiderFolder};
use crate::crew_waits::DEFAULT_CREW_WATCHES;
use crate::team_quota::TeamQuotaReading;
use crate::teams::{PluginActor, TeamActor, TeamMemberName, TeamMemberRef, TeamRoleAvatar};

/// Most projects on this computer.
pub const MAX_CREW_PROJECTS: usize = 64;
/// Most folders one project has.
pub const MAX_CREW_FOLDERS: usize = 16;
/// Most member cards one project has, leads included.
pub const MAX_CREW_MEMBERS: usize = 64;
/// Longest project or member name, in characters.
pub const MAX_CREW_NAME_CHARS: usize = 32;
/// Longest note on a member card, in characters.
pub const MAX_CREW_NOTE_CHARS: usize = 400;
/// Most tasks a member runs at once.
pub const MAX_CREW_SEATS: u32 = 256;
/// Longest project handbook, in bytes.
pub const MAX_CREW_HANDBOOK_BYTES: usize = 32 * 1024;
/// As much of a message that waits for a goal's lead as is shown, in characters.
pub const MAX_CREW_WAITING_CHARS: usize = 500;
/// Most capacities one project has.
pub const MAX_CREW_CAPACITIES: usize = 16;
/// Open goals of a project at which its leads open no more, unless the person sets another
/// number, up to the most.
pub const DEFAULT_CREW_OPEN_GOALS: u32 = 12;
pub const MAX_CREW_OPEN_GOALS: u32 = 100;
/// Minutes apart that a project's pilots hear news that can wait, unless the person sets
/// another number, up to the most; 0 tells each as it comes.
pub const DEFAULT_CREW_NEWS_MINUTES: u32 = 5;
pub const MAX_CREW_NEWS_MINUTES: u32 = 60;

/// Whether `id` is a project id: `g` and five lowercase letters or digits (a team's id before
/// the rewrite).
pub fn is_crew_project_id(id: &str) -> bool {
    is_short(id, b'g')
}

/// Whether `id` is a member id: `m` and five lowercase letters or digits.
pub fn is_crew_member_id(id: &str) -> bool {
    is_short(id, b'm')
}

pub(crate) fn is_short(id: &str, prefix: u8) -> bool {
    let bytes = id.as_bytes();
    bytes.len() == 6
        && bytes[0] == prefix
        && bytes[1..]
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

/// One project, whole: the `crew.project` event and what every change of it answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewProject {
    pub id: String,
    /// `None`: called after its first folder, or after `from_account`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub name: Option<String>,
    /// The account whose old 協作 it came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub from_account: Option<InstanceId>,
    /// Paths on this computer inside shared folders; goals start in the first.
    pub folders: Vec<String>,
    /// In the person's order, leads first.
    pub members: Vec<CrewMember>,
    pub capacities: Vec<CrewCapacity>,
    /// 合併前問我: 駕駛員 asks before it lands a goal on the work branch.
    pub ask_before_landing: bool,
    /// The project's own merge queue: with it, `merge` hands tasks in instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub hand_in: Option<CrewHandInCommands>,
    /// Worktrees stay after a confirmed merge; they are cleaned up otherwise.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub keep_merged_worktrees: bool,
    /// Worktrees made ahead for tasks to come, 0–3.
    #[serde(default, skip_serializing_if = "is_zero")]
    #[cfg_attr(feature = "ts", ts(as = "Option<u32>", optional))]
    pub spare_worktrees: u32,
    /// Commands members may run themselves; anything else they ask for. The person's only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub member_commands: Vec<String>,
    /// Folders members may read without asking, and never change, resolved. The person's only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub member_read_folders: Vec<String>,
    /// Says how other build machines stand, as JSON; runs on this computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub machine_command: Option<String>,
    /// Prints the project's numbers for its dashboard, as JSON; runs on this computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub dashboard_command: Option<String>,
    /// 駕駛員可以開新目標: its leads may open goals. The person's only; always sent.
    #[serde(default = "is_on")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub leads_open_goals: bool,
    /// Its leads open none while this many of its goals are open (not archived),
    /// 1–[`MAX_CREW_OPEN_GOALS`]. The person's only; always sent.
    #[serde(default = "open_goals")]
    #[cfg_attr(feature = "ts", ts(as = "Option<u32>", optional))]
    pub max_open_goals: u32,
    /// 討論板 (`docs/crew-board.md`): on unless the person changed it; always sent.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(as = "Option<CrewBoardMode>", optional))]
    pub board: CrewBoardMode,
    /// Files beyond [`crate::DEFAULT_CREW_BOARD_IGNORED`] that never count as a task's change on
    /// the board (lock and generated files), relative to the repository. The person's only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub board_ignored: Vec<String>,
    /// The verifier card a task is verified by when 駕駛員 names none (`docs/crew-board.md`
    /// 〈驗證員〉): a card's id. The person's only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub default_verifier: Option<String>,
    /// How many minutes apart its pilots hear news that can wait: members' questions at most
    /// every `min(2, this)`, reports and the rest every this many; 0 tells each as it comes, as
    /// before (`docs/crew.md`〈規則〉 7). 0–[`MAX_CREW_NEWS_MINUTES`]. The person's only; always
    /// sent.
    #[serde(default = "news_minutes")]
    #[cfg_attr(feature = "ts", ts(as = "Option<u32>", optional))]
    pub news_minutes: u32,
    /// Watches each goal's lead keeps pending at once, `MIN_CREW_WATCHES` to
    /// `MAX_CREW_WATCHES`; members' waits do not count. The person's only; always sent.
    #[serde(default = "watches")]
    #[cfg_attr(feature = "ts", ts(as = "Option<u32>", optional))]
    pub max_watches: u32,
    /// Once the usage of an account's Codex is used up, work goes on with another account's
    /// Codex among the project's cards by itself (`docs/crew.md`〈額度用完自動換帳號〉). Off unless
    /// the person turned it on, on this computer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub switch_codex_accounts: bool,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

fn is_on() -> bool {
    true
}

fn open_goals() -> u32 {
    DEFAULT_CREW_OPEN_GOALS
}

fn news_minutes() -> u32 {
    DEFAULT_CREW_NEWS_MINUTES
}

fn watches() -> u32 {
    DEFAULT_CREW_WATCHES
}

/// One member card: a duty and who does it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewMember {
    /// See [`is_crew_member_id`].
    pub id: String,
    /// The duty, such as 前端; unique in the project regardless of case.
    pub name: String,
    pub avatar: TeamRoleAvatar,
    pub worker: TeamMemberRef,
    /// The account's or agent's own name.
    pub worker_name: String,
    /// It leads goals (an account); a project has at least one once a goal starts.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_lead: bool,
    /// `None`: the worker's own default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub effort: Option<String>,
    /// Codex's speed for it: one the model lists (`AgentModel::tiers`), or
    /// [`crate::STANDARD_TIER`] for the standard one; `None`: what Codex itself is set to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub tier: Option<String>,
    /// Tasks (for a lead: goals) at once, 1–[`MAX_CREW_SEATS`].
    pub seats: u32,
    /// What 駕駛員 should know about it: what it is good at, what not to give it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub note: Option<String>,
    /// An account: whose sign-in it works with; `None` follows the account's setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub engine: Option<ClaudeEngine>,
    /// Held: it starts nothing. The person holds it, unless `heldBy` names a plugin.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_held: bool,
    /// With `isHeld`: the plugin that holds it; absent: the person does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub held_by: Option<PluginActor>,
    /// The parts a task's spec for it should have, as `##` titles; empty: the usual ones.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub spec_template: Vec<String>,
    /// `##` sections of the handbook that go with its tasks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub handbook_sections: Vec<String>,
    /// It verifies other members' work (`docs/crew-board.md`〈驗證員〉).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_verifier: bool,
}

/// How many tasks that need one scarce thing run at once (「建置 3」).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewCapacity {
    pub name: String,
    pub limit: u32,
}

/// An account or agent as it is now, whatever cards it has (`crew.workers`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewWorker {
    pub worker: TeamMemberRef,
    pub name: String,
    pub kind: crate::team_orders::TeamWorkerKind,
    pub state: CrewWorkerState,
    /// When `resting` ends, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub until: Option<Timestamp>,
    /// With `unavailable`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub problem: Option<CrewProblem>,
    /// What the problem said, in plain words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<TeamQuotaReading>>"))]
    pub windows: Vec<TeamQuotaReading>,
    /// Ids of its tasks running now, in every project.
    pub running: Vec<String>,
    /// Goals it leads now.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub leading: Vec<String>,
    /// It reads messages while it works; otherwise they wait for its turn to end.
    pub is_live: bool,
    /// Nearly full: it starts nothing new until its window resets or the person says to start
    /// anyway.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub holds_new_starts: bool,
    /// An account whose 桌面版 engine is another sign-in than Claude Code's own: how that one
    /// stands. The rest of the worker (`state`, `until`, `problem`, `windows`) is Claude Code's
    /// own then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub desktop: Option<CrewWorkerSignIn>,
    /// An agent whose model families each have their own usage (Antigravity's Gemini and
    /// Claude/GPT): the families at their limit while the agent as a whole works.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<CrewFamilyRest>>"))]
    pub family_rests: Vec<CrewFamilyRest>,
}

/// One model family of an agent at its limit (`CrewWorker::family_rests`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewFamilyRest {
    /// As its usage names it (`Claude/GPT`).
    pub family: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub until: Option<Timestamp>,
    /// Ids of the cards, in every project, whose new tasks run in it.
    pub cards: Vec<String>,
    /// The agent's other families, which go on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub others: Vec<String>,
}

/// An account's second sign-in as a worker (`CrewWorker::desktop`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewWorkerSignIn {
    pub state: CrewWorkerState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub until: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub problem: Option<CrewProblem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub detail: Option<String>,
    /// Read from its own conversations, while they run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<TeamQuotaReading>>"))]
    pub windows: Vec<TeamQuotaReading>,
    /// As `CrewWorker::holds_new_starts`, for this sign-in.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub holds_new_starts: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewWorkerState {
    Ready,
    Working,
    /// At a usage limit.
    Resting,
    /// Signed out, gone, or it cannot start (`problem`).
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewProblem {
    SignedOut,
    /// Its program is gone or does not run.
    ProgramMissing,
    /// Its organization does not allow this Claude Code version.
    VersionNotAllowed,
    /// Claude Desktop's account, for which the person has not authorized Claude Code yet.
    NeedsAuthorization,
    CannotStart,
    /// Its organization's remote managed settings could not be loaded.
    OrgSettings,
}

/// One goal: a 駕駛員 conversation with its branch and its tasks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewGoal {
    /// See [`crate::is_goal_id`].
    pub id: String,
    pub project: String,
    pub title: String,
    pub folder: String,
    pub state: CrewGoalState,
    /// With `waiting`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub waiting: Option<CrewGoalWaiting>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub session: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub lead: Option<TeamMemberName>,
    /// What an answer of its lead waits for just now, while it starts or runs.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub delay: Option<CrewGoalDelay>,
    /// When its lead goes on by itself with a turn that a passing failure cut short.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub goes_on_at: Option<Timestamp>,
    /// What the person said to it that is in no conversation yet, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<CrewWaitingMessage>>"))]
    pub waiting_messages: Vec<CrewWaitingMessage>,
    /// The person stopped it, and news of its tasks waits: until they speak, open it or start
    /// something in it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub news_waits: bool,
    /// Its conversation, while it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub chat: Option<ChatRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub host: Option<String>,
    /// A menu of Claude Code's own has held the terminal since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub menu_since: Option<Timestamp>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::lenient::known"
    )]
    #[cfg_attr(
        feature = "ts",
        ts(optional, as = "Option<Vec<crate::TeamLeadChange>>")
    )]
    pub lead_changes: Vec<crate::teams_goals::TeamLeadChange>,
    /// Its branch (`cm/goal/<id>`), once a task started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub branch: Option<String>,
    /// The local branch its branch starts from and lands in: the one chosen (`base`) until its
    /// branch is made, then the one it was made from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub work_branch: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub landing: Option<CrewLanding>,
    /// What it asks the person, without blocking its lead.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::lenient::known"
    )]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<CrewAsk>>"))]
    pub asks: Vec<CrewAsk>,
    /// Its rules that are proposed or active, oldest first.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::lenient::known"
    )]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<CrewRule>>"))]
    pub rules: Vec<CrewRule>,
    /// A question card has waited in its lead's chat since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub card_since: Option<Timestamp>,
    /// Its conversation's record, once that is large enough to say so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub record: Option<CrewRecordSize>,
    pub counts: CrewCounts,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_archived: bool,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewGoalState {
    Starting,
    Running,
    Idle,
    /// No lead can run it now.
    Waiting,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewGoalWaiting {
    pub reason: CrewGoalWaitReason,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub worker: Option<TeamMemberName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub until: Option<Timestamp>,
    /// In plain words, when the reason alone does not say: English, 駕駛員's and the programs'.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub detail: Option<String>,
    /// What `detail` says, when it is Claude Manager's own words, to be worded for the person.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub why: Option<CrewGoalWaitWhy>,
    /// `memory`: what is short.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub short: Option<CrewShortage>,
    /// What the person would have to give a lead that could take it then, whatever it waits for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub wider: Option<CrewWiderFolder>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewGoalWaitReason {
    /// The project has no lead card.
    NoLead,
    /// Every lead runs as many goals as its seats.
    SeatsFull,
    Resting,
    SignedOut,
    /// Its lead's engine needs the person to authorize Claude Code once (`worker` says whose).
    NeedsAuthorization,
    Held,
    FolderNotShared,
    ClaudeNotReady,
    Unavailable,
    Paused,
    /// This computer, or the lead's Linux, has no room to start it (`short` says which).
    Memory,
    /// Claude Manager keeps as many conversations for crews as it may.
    Chats,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewGoalWaitWhy {
    /// `claude_not_ready`: it asks whether to trust the folder, which could not be answered.
    TrustPrompt,
    /// `claude_not_ready`: it asks whether to turn on Code Mode.
    CodeMode,
    /// `claude_not_ready`: it took too long.
    TimedOut,
    /// `unavailable`: the account is gone.
    Gone,
    /// `folder_not_shared`: what the lead would need is wider than the project (`wider`).
    WiderFolder,
    /// `folder_not_shared`: the folder is none of the project's any more.
    NotTheProjects,
    /// `folder_not_shared`: the folder is in no shared folder any more.
    NotShared,
    /// `claude_not_ready`: the account's conversations are not in its Linux yet; the goal goes on
    /// by itself once they are.
    RecordsNotMounted,
    /// `claude_not_ready`: its Claude Code does not find the conversation's record, which is there.
    RecordNotFound,
    /// `claude_not_ready`: the account (`worker`) does not run, and its Linux may hold the last
    /// part of the conversation, or had too much to do before it stopped. Opening the goal starts
    /// it; the goal goes on by itself once it runs and that part is on this computer.
    RecordsAccountStopped,
}

/// A message of the person's that waits for a lead to take the goal up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewWaitingMessage {
    /// The key it was sent with; `first` for the goal's first message.
    pub key: String,
    /// Its first [`MAX_CREW_WAITING_CHARS`] characters.
    pub text: String,
    /// How many pictures it has.
    #[serde(default, skip_serializing_if = "is_zero")]
    #[cfg_attr(feature = "ts", ts(as = "Option<u32>", optional))]
    pub images: u32,
    pub at: Timestamp,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes a reference"
)]
fn is_zero(count: &u32) -> bool {
    *count == 0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewGoalDelay {
    pub reason: CrewGoalDelayReason,
    pub since: Timestamp,
    /// Whose it is: the lead that starts, or with `handover` the one it leaves.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub worker: Option<TeamMemberName>,
    /// With `handover`: why.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cause: Option<crate::TeamHandoverCause>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewGoalDelayReason {
    /// The account's Linux starts.
    Linux,
    /// Claude Code starts, or is installed first.
    Claude,
    /// Another lead takes the goal over.
    Handover,
    /// Claude Code compacts the conversation.
    Compacting,
}

/// How large the record of the goal's conversation is. Claude Code reads all of it as it takes
/// the conversation up again: past `limit` the lead goes on in a new conversation, and the
/// earlier record is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewRecordSize {
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub bytes: u64,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub limit: u64,
}

/// How a goal's branch gets to the branch its folder is on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewLanding {
    pub state: CrewLandingState,
    /// The work branch.
    pub into: String,
    /// Commits of the goal's branch the work branch lacks.
    pub ahead: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub at: Option<Timestamp>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub by: Option<TeamActor>,
    /// With `blocked`: why, and the files in the way (at most 20).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub problem: Option<CrewLandingProblem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub files: Vec<String>,
    /// The person set aside what blocks it: while `blocked`, nothing brings it up to them.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub dismissed: Option<CrewLandingDismissed>,
}

impl CrewLanding {
    /// Blocked by what the person set aside.
    pub fn is_dismissed(&self) -> bool {
        self.state == CrewLandingState::Blocked && self.dismissed.is_some()
    }
}

/// What blocked a landing as the person set it aside. It holds until something else is in the
/// way or the goal's branch has another commit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewLandingDismissed {
    pub problem: CrewLandingProblem,
    /// The goal's branch's commit then; absent when git could not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub commit: Option<String>,
    pub at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewLandingState {
    /// Nothing to land yet, or more to come.
    Open,
    Landing,
    Landed,
    /// Only the person can unblock it.
    Blocked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewLandingProblem {
    /// The work folder has changes of the person's own in the same files.
    Dirty,
    /// The work folder is on another branch now.
    BranchChanged,
    Conflict,
    /// The project asks before landing.
    AskFirst,
    Git,
}

/// A goal's tasks by what they need.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewCounts {
    /// Wait for the person.
    pub needs_you: u32,
    pub working: u32,
    pub waiting: u32,
    /// `stopped`, or `done` and not merged or closed yet: 駕駛員's to handle.
    pub for_lead: u32,
    pub closed: u32,
    /// What finished work came to (`CrewTaskResult`): `landed` and `unmerged` are closed ones,
    /// `unlanded` open ones that are done or handed in, and closed ones merged into the goal's
    /// branch only.
    #[serde(default)]
    pub landed: u32,
    #[serde(default)]
    pub unlanded: u32,
    #[serde(default)]
    pub unmerged: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewCrewProject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub name: Option<String>,
    pub folders: Vec<String>,
    /// The account of the first lead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub lead: Option<InstanceId>,
    /// Which of that account's two leads. Absent: its Claude, or its Codex where it has no Claude.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub lead_provider: Option<Provider>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewProjectTarget {
    pub project: String,
}

/// What is given replaces what the project had; an empty `name` clears it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateCrewProject {
    pub project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub folders: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub capacities: Option<Vec<CrewCapacity>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub ask_before_landing: Option<bool>,
    /// An empty command takes the hand-in away.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub hand_in: Option<CrewHandInCommands>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub keep_merged_worktrees: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub spare_worktrees: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub member_commands: Option<Vec<String>>,
    /// Absolute paths inside the project's or shared folders, without `..`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub member_read_folders: Option<Vec<String>>,
    /// Empty: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub machine_command: Option<String>,
    /// Empty: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub dashboard_command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub leads_open_goals: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub max_open_goals: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub board: Option<CrewBoardMode>,
    /// At most [`crate::MAX_CREW_BOARD_IGNORED`]; empty: none beyond the usual ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub board_ignored: Option<Vec<String>>,
    /// A verifier card's id; empty: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub default_verifier: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub news_minutes: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub max_watches: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub switch_codex_accounts: Option<bool>,
}

/// A member card as the person or a lineup writes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewCrewMember {
    pub name: String,
    pub worker: TeamMemberRef,
    /// An icon or a monogram; absent: an icon that fits the name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub avatar: Option<TeamRoleAvatar>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_lead: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub tier: Option<String>,
    /// Absent: 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub seats: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub note: Option<String>,
    /// An account's only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub engine: Option<ClaudeEngine>,
    /// Absent: what the card had (a new card: the usual ones); empty: the usual ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub spec_template: Option<Vec<String>>,
    /// Absent: what the card had.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub handbook_sections: Option<Vec<String>>,
    /// Absent: what the card had (a new card: no).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub is_verifier: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddCrewMember {
    pub project: String,
    pub member: NewCrewMember,
}

/// The card as `member` says, whole; its tasks under way keep what they started with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateCrewMember {
    pub project: String,
    pub id: String,
    pub member: NewCrewMember,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewMemberTarget {
    pub project: String,
    pub member: String,
}

/// Puts a card before `before`, or last; leads stay ahead of the others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MoveCrewMember {
    pub project: String,
    pub member: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub before: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HoldCrewMember {
    pub project: String,
    pub member: String,
    pub is_held: bool,
}

/// A picture for a card, base64; `None` takes it off.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetCrewMemberImage {
    pub project: String,
    pub member: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub data: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub crop: Option<crate::avatar::AvatarCrop>,
}

/// What 駕駛員 should know each time it takes a goal of the project up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewHandbook {
    pub project: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub updated_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub by: Option<TeamActor>,
    /// What it said before leads changed it, until the person writes it: the way back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub before: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetCrewHandbook {
    pub project: String,
    pub text: String,
}

/// Lets an account that is a member of the project change a shared folder around the project's
/// (`CrewWiderFolder`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GiveCrewFolder {
    pub project: String,
    pub folder: FolderId,
    pub account: InstanceId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartCrewGoal {
    pub project: String,
    /// May be empty with pictures.
    pub text: String,
    /// Ids of `crew.addImage`, added for the project.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub images: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub folder: Option<String>,
    /// The lead card to run it; absent: the first that can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub lead: Option<String>,
    /// The local branch its branch starts from and lands in; absent: the folder's branch when
    /// its first task starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub base: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewGoalTarget {
    pub goal: String,
}

/// `crew.openGoal`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenCrewGoal {
    pub goal: String,
    /// The lead goes on in a new conversation, from the brief, the open items, the handbook and
    /// what the earlier one summarized last; its record is kept.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub anew: bool,
}

/// A message of the person's for the goal's lead, whether its conversation runs or not: read at
/// once, or as soon as a lead took the goal up, which starts now. It answers at once; the goal
/// says what an answer waits for (`delay`, `waiting`). The same `key` again does nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SendCrewGoal {
    pub goal: String,
    /// 1–64 of `[A-Za-z0-9_-]`.
    pub key: String,
    /// May be empty with pictures.
    pub text: String,
    /// Ids of `crew.addImage`, added for the goal.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub images: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateCrewGoal {
    pub goal: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub title: Option<String>,
    /// Archiving ends its conversation after the turn under way; its tasks go on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub is_archived: Option<bool>,
    /// The local branch its branch starts from; empty: the folder's branch again. Refused once
    /// its branch is made; only the person changes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub base: Option<String>,
}
