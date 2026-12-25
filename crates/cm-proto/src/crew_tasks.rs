//! Tasks of a goal (`docs/crew.md`): each is one member's conversation, usually in a worktree
//! of its own. A task waits, works, asks, stops, is done, or is closed; a question and a stop
//! are not failures, and nothing but 駕駛員 or the person moves a task to another member.

use cm_model::{FolderId, InstanceId};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::chat::ChatRef;
use crate::crew::{CrewProblem, is_short};
use crate::crew_agents::CrewAgents;
use crate::crew_board::{CrewTaskBoard, CrewVerification};
use crate::crew_handin::CrewHandIn;
use crate::crew_overview::{CrewToolCall, CrewVariant};
use crate::crew_report::{CrewReportCard, CrewReview, CrewStanding};
use crate::crew_rules::CrewScript;
use crate::crew_waits::{CrewCondition, CrewWatch};
use crate::team_live::{TeamDeliveryState, TeamInput};
use crate::teams::{PluginActor, TeamActor, TeamMemberRef};

/// Longest task title, in characters.
pub const MAX_CREW_TITLE_CHARS: usize = 120;
/// Longest spec, in bytes.
pub const MAX_CREW_SPEC_BYTES: usize = 32 * 1024;
/// Longest message to a task, in bytes.
pub const MAX_CREW_MESSAGE_BYTES: usize = 16 * 1024;
/// Longest report kept, in characters.
pub const MAX_CREW_REPORT_CHARS: usize = 30_000;
/// Most tasks one `start` call makes.
pub const MAX_CREW_START: usize = 20;
/// Most rows one `crew.tasks` answer holds.
pub const MAX_CREW_TASK_PAGE: u32 = 500;

/// Whether `id` is a task id: `t` and five lowercase letters or digits (a job's id before the
/// rewrite has four after the `t`, and is kept as it was).
pub fn is_crew_task_id(id: &str) -> bool {
    is_short(id, b't')
        || (id.len() == 5
            && id.starts_with('t')
            && id
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit()))
}

/// One task as lists show it (the `crew.task` event).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewTask {
    pub id: String,
    pub goal: String,
    pub project: String,
    pub title: String,
    /// The project's own number for it (an issue, a ticket), as 駕駛員 gave it.
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub reference: Option<String>,
    /// The member card it was given to; `None` once the card is gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub member: Option<String>,
    /// The card's name as it was.
    pub member_name: String,
    pub worker: TeamMemberRef,
    pub worker_name: String,
    /// The model it works with: as its program last said, else as 駕駛員 or its card chose;
    /// `None` leaves it to its worker's own default, not said yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub model: Option<String>,
    /// Its reasoning effort, the same way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub effort: Option<String>,
    /// The speed it asks Codex for, when the card or 駕駛員 named one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub tier: Option<String>,
    pub state: CrewTaskState,
    /// Whose move it is, and what.
    pub next: CrewNext,
    /// With `working`: what it does now.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub activity: Option<CrewActivity>,
    /// With `waiting`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub wait: Option<CrewWait>,
    /// With `asking`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub question: Option<CrewQuestion>,
    /// With `stopped`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub stop: Option<CrewStop>,
    /// With `done`, and kept once closed.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub outcome: Option<CrewOutcome>,
    /// The first sentences of its report, or of its latest progress note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub summary: Option<String>,
    /// With `closed`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub closed: Option<CrewClosed>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub depends_on: Vec<String>,
    /// Capacities it takes while it works.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub uses: Vec<String>,
    pub workspace: CrewWorkspace,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub branch: Option<String>,
    /// A path on this computer, while it exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub worktree: Option<String>,
    /// What it changed so far, as last counted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub changes: Option<CrewChanges>,
    /// An account's conversation, while its program runs; `host` is the chat host that holds its
    /// terminal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub chat: Option<ChatRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub host: Option<String>,
    /// The account's Claude Code conversation, once it has one: `conversations` opens it when
    /// its program does not run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub session: Option<String>,
    /// An agent on this computer does it, with a transcript of its own and no conversation.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub has_transcript: bool,
    pub input: TeamInput,
    /// Messages to it not read yet.
    #[serde(default, skip_serializing_if = "is_zero")]
    #[cfg_attr(feature = "ts", ts(as = "Option<u32>", optional))]
    pub unread: u32,
    pub created_at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub started_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub settled_at: Option<Timestamp>,
    /// Since when it is in this state.
    pub since: Timestamp,
    /// Path prefixes it is meant to change.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub scope: Vec<String>,
    /// Unclosed tasks whose scope overlaps its.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub overlaps: Vec<String>,
    /// Files it changed outside its scope.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub outside_scope: Vec<String>,
    /// One of several members given the same spec.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub variant: Option<CrewVariant>,
    /// The task it was forked from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub forked_from: Option<String>,
    /// It reviews another task.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub review: Option<CrewReview>,
    /// Where its latest report said the work stands.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub standing: Option<CrewStanding>,
    /// Handed to the project's merge queue.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub hand_in: Option<CrewHandIn>,
    /// What its work came to, once it is done.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub result: Option<CrewTaskResult>,
    /// With `working`: the last tool it called.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub last_tool: Option<CrewToolCall>,
    /// With `working`: when it last put anything out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub last_output_at: Option<Timestamp>,
    /// Its place in the queue for a build slot; 1 is next.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub build_queue: Option<u32>,
    /// Its program's sandbox lets it write less than it should (no commits).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_restricted: bool,
    /// The board in one glance: questions it owes, warnings it has not read, its own questions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub board: Option<CrewTaskBoard>,
    /// Who verifies its work and how far that is (`docs/crew-board.md`〈驗證員〉).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub verification: Option<CrewVerification>,
    /// The subagents its program started in its current run; none when it started none.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub agents: Option<CrewAgents>,
    /// Since when Claude Code's terminal holds its conversation (a menu of its own, or what only
    /// the person answers there): messages to it wait until that frees up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub held_since: Option<Timestamp>,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes a reference"
)]
fn is_zero(count: &u32) -> bool {
    *count == 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewTaskState {
    Waiting,
    Working,
    /// It asked; the answer goes on in its conversation.
    Asking,
    Stopped,
    /// It reported; 駕駛員 merges it, closes it or sends it more.
    Done,
    Closed,
}

/// Whose move it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewNext {
    /// It starts or goes on by itself.
    Itself,
    /// The member works.
    Member,
    /// 駕駛員 answers, merges, closes, sends more, moves or stops it.
    Lead,
    /// The person answers, signs a worker in, or unblocks it.
    You,
    Nobody,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewActivity {
    pub kind: CrewActivityKind,
    /// The command, the file, or its own progress note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub text: Option<String>,
    pub since: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewActivityKind {
    /// Its program, Linux or worktree is getting ready.
    Starting,
    /// The model writes.
    Thinking,
    /// A command runs.
    Command,
    /// Another tool runs.
    Tool,
    /// Between turns, about to go on (a transient error, a nudge).
    Retrying,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewWait {
    pub reason: CrewWaitReason,
    /// `dependency`: the tasks it waits for that are not merged or closed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub tasks: Vec<String>,
    /// `capacity`: its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub capacity: Option<String>,
    /// `resting` and `quota`: when its worker is back, when known; `condition`: the deadline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub until: Option<Timestamp>,
    /// `resting`: what keeps its worker from working, when that is no usage limit.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub problem: Option<CrewProblem>,
    /// `memory`: what is short.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub short: Option<CrewShortage>,
    /// `folder`: what the person would have to give its worker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub wider: Option<CrewWiderFolder>,
    /// `seat` and `capacity`: its place in the queue, 1 first, and the queue's length.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub position: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub queue: Option<u32>,
    /// `seat` and `capacity`: the tasks that hold what it waits for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub holders: Vec<String>,
    /// A rough guess of when it starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub eta: Option<Timestamp>,
    /// The order in which the scheduler takes waiting tasks, smallest first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub order: Option<u32>,
    /// `condition`: what it waits for (`until` is the deadline), and its watch.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub condition: Option<CrewCondition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub watch: Option<String>,
}

impl CrewWait {
    /// A wait for `reason` that says no more.
    pub fn of(reason: CrewWaitReason) -> Self {
        Self {
            reason,
            tasks: Vec::new(),
            capacity: None,
            until: None,
            problem: None,
            short: None,
            wider: None,
            position: None,
            queue: None,
            holders: Vec::new(),
            eta: None,
            order: None,
            condition: None,
            watch: None,
        }
    }
}

/// A shared folder around the project's, which an account gets only from the person
/// (`crew.giveFolder`): the project's own folder cannot be shared by itself inside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewWiderFolder {
    pub folder: FolderId,
    /// On this computer.
    pub path: String,
    pub account: InstanceId,
    /// The account's.
    pub name: String,
}

/// What a wait for memory is short of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewShortage {
    /// This computer's memory.
    Computer,
    /// The memory of the worker's Linux: its account's settings can raise it.
    Linux,
    /// The MCP connections the account's conversations may hold.
    Connections,
    /// The files this computer may have open at once: agents on it start nothing new.
    Files,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewWaitReason {
    /// A task it depends on is not merged or closed; one that was discarded or stopped shows
    /// in `tasks` and is 駕駛員's to handle.
    Dependency,
    /// Its member runs as many as its seats, or the person holds it.
    Seat,
    /// Its worker is at a usage limit or unavailable.
    Resting,
    /// This computer, or the account's Linux, has no room for one more run (`short` says which).
    Memory,
    Capacity,
    Paused,
    /// Its worker's account may not use the project's folder, and what it would need is wider
    /// (`wider`): the person gives it.
    Folder,
    /// Its worker's sign-in is nearly full: new starts wait for the reset or the person.
    Quota,
    /// Claude Manager keeps as many conversations for crews as it may.
    Chats,
    /// An external condition (`condition`).
    Condition,
    /// A task it depends on is handed in and not confirmed merged (`tasks`).
    HandIn,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewQuestion {
    pub id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub options: Vec<String>,
    pub to: CrewQuestionTo,
    pub at: Timestamp,
    /// `kind` `command`: the command asked for, verbatim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub command: Option<String>,
    /// Claude Manager's own question, to be worded by the app; absent: the member's words.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub kind: Option<CrewQuestionKind>,
    /// `kind` `command`: the member's plain words on it, in the person's language: what it
    /// reads, what it writes and how risky it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub summary: Option<String>,
    /// `kind` `command` put to 駕駛員 that waits for the person too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub passed_on: Option<CrewPassedOn>,
    /// `kind` `permission`, `plan` or `terminal`: the latest reminder the person had of it while
    /// it went unanswered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub reminded: Option<CrewQuestionReminder>,
    /// `kind` `command` that runs a script of the project: the script as it was read when asked.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub script: Option<CrewScript>,
    /// `kind` `command` that runs a script Claude Manager did not read (one of several parts,
    /// say): an approval is for this once only, `always` or not.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_once_only: bool,
}

/// A reminder of a question only the person answers, after it waited `minutes`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewQuestionReminder {
    pub minutes: u32,
    pub at: Timestamp,
}

/// A command put to 駕駛員 that the person decides too: 駕駛員 passed it on with its advice, or
/// nobody decided it in time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewPassedOn {
    /// None: nobody decided it in time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub advice: Option<CrewAdvice>,
    pub at: Timestamp,
}

/// What 駕駛員 advises the person on a command it passed on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewAdvice {
    pub approve: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewQuestionKind {
    /// A tool waits for permission in its conversation.
    Permission,
    /// A plan waits for approval in its conversation.
    Plan,
    /// Its terminal shows something only a person can answer.
    Terminal,
    /// It asks to run a command that is not on the project's list.
    Command,
    /// It asks something in its conversation, where only a person answers.
    Question,
}

impl CrewQuestionKind {
    /// Whether only a person answers it, where the conversation or its terminal shows it.
    pub fn is_answered_there(self) -> bool {
        match self {
            Self::Permission | Self::Plan | Self::Terminal | Self::Question => true,
            Self::Command => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewQuestionTo {
    Lead,
    /// Only the person can answer it (the member said so, or 駕駛員 passed it on).
    You,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewStop {
    pub reason: CrewStopReason,
    /// What the program or provider said, in one or two lines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub detail: Option<String>,
    /// What it was, when known: the app says it plainly and offers the way out.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cause: Option<CrewStopCause>,
    /// With `by_plugin`: which plugin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub plugin: Option<PluginActor>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewStopCause {
    /// Another program holds its conversation (the Codex app).
    OpenElsewhere,
    /// The organization's remote managed settings could not be loaded.
    OrgSettings,
    /// Claude Manager keeps as many conversations as it may.
    ChatsFull,
    /// Its conversation is too long to go on.
    ContextFull,
    DiskFull,
    Network,
    SignedOut,
    /// Its account's Linux has as many files open in shared folders at once as it may.
    OpenFiles,
    /// This computer's folder of conversations is not mounted in its account's Linux.
    RecordsNotMounted,
    /// The Linux disk of an account it needs, its member's or the one that makes its worktree, is
    /// being moved to another place. It can go on once the move is over.
    DiskMoving,
    /// The Linux disk of an account it needs, its member's or the one that makes its worktree,
    /// can't be read: most often it is on an external disk that is not connected.
    DiskMissing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewStopReason {
    /// Its turn ended without a report or a question, and again after one nudge.
    Quiet,
    /// Its program ended by itself.
    Exited,
    /// The same transient error three times in a row.
    Error,
    /// The provider refuses the request (flagged content, say): the same worker would be
    /// refused again.
    Refused,
    CannotStart,
    ByLead,
    ByYou,
    /// Claude Manager was updated or restarted, or it comes from before the rewrite.
    Update,
    /// A plugin stopped it; [`CrewStop::plugin`] says which.
    ByPlugin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewOutcome {
    Succeeded,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewClosed {
    pub how: CrewClosedHow,
    /// With `merged`: the merge on the goal's branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub commit: Option<String>,
    pub by: TeamActor,
    pub at: Timestamp,
    /// Its worktree stays until the person removes it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub keeps_worktree: bool,
    /// With `merged`: since when its work is in the work branch (the project's queue took it
    /// in, or the goal landed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub landed_at: Option<Timestamp>,
    /// With `by` `plugin`: which plugin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub plugin: Option<PluginActor>,
}

/// What a finished task's work came to (`docs/crew.md`〈結果〉).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewTaskResult {
    /// Merged, and in the work branch.
    Landed,
    /// Done and not in the work branch yet: done or handed in and not taken in, or merged into
    /// the goal's branch, which has not landed since.
    Unlanded,
    /// Closed without being merged: accepted, kept or discarded.
    Unmerged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewClosedHow {
    Merged,
    /// Nothing to merge (research, a review), or merged some other way.
    Accepted,
    /// Not merged; its branch stays.
    Kept,
    Discarded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewWorkspace {
    /// A worktree and branch of its own from the goal's branch.
    Own,
    /// The goal's own worktree, for work that changes nothing (research, review).
    Goal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewChanges {
    pub files: u32,
    pub insertions: u32,
    pub deletions: u32,
}

/// Parameters of `crew.tasks`: a project's or one goal's (one of them is needed), newest first;
/// with `closed` the closed ones, else the others.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewTasksQuery {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub goal: Option<String>,
    /// A member card's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub member: Option<String>,
    /// In the id, reference, title, summary, spec, report, scope or changed paths.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub closed: bool,
    /// The tasks of one result, open or closed: `closed` does not count then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub result: Option<CrewTaskResult>,
    /// The `next` of the page before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub after: Option<String>,
    /// 1–[`MAX_CREW_TASK_PAGE`]; 200 when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewTaskPage {
    pub tasks: Vec<CrewTask>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub next: Option<String>,
    pub total: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewTaskTarget {
    pub task: String,
}

/// One task, whole (`crew.taskDetail`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewTaskDetail {
    pub task: CrewTask,
    pub spec: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub effort: Option<String>,
    /// The speed it runs at, when the card or 駕駛員 named one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub tier: Option<String>,
    /// Its latest report, whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub report: Option<String>,
    /// With `closed`, while its worktree is still there: why it stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub kept: Option<String>,
    /// The files it changed, at most 200.
    pub files: Vec<crate::team::TeamChangedFile>,
    /// What happened to it, oldest first, at most the latest 200.
    pub history: Vec<CrewEvent>,
    /// Its latest structured report.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub report_card: Option<CrewReportCard>,
    /// What it waits for or waited for, newest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<CrewWatch>>"))]
    pub watches: Vec<CrewWatch>,
}

/// What tasks of before the rewrite left (`crew.oldWorktrees`): their worktrees are cleaned up only
/// once the person agreed, for the project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewOldWorktrees {
    /// Oldest first, at most [`MAX_CREW_TASK_PAGE`].
    pub tasks: Vec<CrewOldWorktree>,
    pub total: u32,
    /// They are cleaned up in the background, as far as they may be.
    pub is_agreed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewOldWorktree {
    pub task: String,
    pub title: String,
    /// The name of its folder.
    pub folder: String,
    /// Why it stayed when it was last tried.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub kept: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewEvent {
    pub at: Timestamp,
    /// Absent: Claude Manager itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub by: Option<CrewSpeaker>,
    /// With `by` `plugin`: which plugin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub plugin: Option<PluginActor>,
    pub what: CrewEventKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub text: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewSpeaker {
    You,
    Lead,
    Member,
    /// A plugin, whose words are information, never the person's: which one is beside it.
    Plugin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewEventKind {
    Created,
    Started,
    Resumed,
    Asked,
    Answered,
    Messaged,
    Note,
    Rested,
    Retried,
    Nudged,
    Stopped,
    Reported,
    Moved,
    Merged,
    MergeConflict,
    Closed,
    /// Closed, yet its worktree stays; the text says why.
    Kept,
    /// A task was forked from it, or it was forked from one.
    Forked,
    /// Handed to the project's merge queue.
    HandedIn,
    /// Its hand-in was rejected or withdrawn.
    Returned,
    /// A command it asked for was approved.
    Approved,
    Denied,
    /// It waits for a condition.
    Waits,
    /// The condition was met, or its deadline passed.
    Woke,
    /// A review's comments, or why its hand-in was rejected, went back to it.
    SentBack,
}

/// A message to a task (`crew.send`), in any state: a working member reads it at its next step
/// (or at the end of its turn), `interrupt` stops the turn so that it goes in at once; a task
/// that stopped, is done or closed goes on with it in the same conversation; a waiting one gets
/// it when it starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SendCrewTask {
    pub task: String,
    pub text: String,
    /// Ids of `crew.addImage`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub images: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub interrupt: bool,
}

/// The receipt: what exactly happened to the message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewSent {
    pub id: String,
    pub when: CrewDelivery,
    pub state: TeamDeliveryState,
    pub task: CrewTask,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewDelivery {
    /// The member reads it at its next step.
    NextStep,
    /// Its turn was interrupted for it.
    Interrupts,
    /// This member cannot read while it works: when its turn ends, before it may settle.
    TurnEnd,
    /// It goes on with it now.
    Resumes,
    /// It goes on with it once it has a seat.
    WithStart,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnswerCrewTask {
    pub task: String,
    pub question: String,
    pub answer: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MoveCrewTask {
    pub task: String,
    /// The member card that goes on with it, from its branch.
    pub member: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MergeCrewTasks {
    pub tasks: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewMerge {
    pub task: CrewTask,
    pub result: CrewMergeResult,
    /// With `conflict`: the files in conflict (at most 50); the goal's branch is as it was.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub files: Vec<String>,
    /// With `refused`: why, in plain words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewMergeResult {
    Merged,
    /// It changed nothing: accepted.
    Nothing,
    Conflict,
    Refused,
    /// Handed to the project's merge queue; the task closes once it is confirmed merged.
    HandedIn,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloseCrewTask {
    pub task: String,
    /// `accepted`, `kept` or `discarded`.
    pub how: CrewClosedHow,
    /// Its worktree stays too (「完成，保留工作树」).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub keep_worktree: bool,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn task_ids_are_new_ones_or_a_jobs() {
        assert!(is_crew_task_id("t4k2az"));
        assert!(is_crew_task_id("ta7k2"));
        for id in ["a7k2", "xa7k2", "T4k2az", "../a7", "", "ta7"] {
            assert!(!is_crew_task_id(id), "{id}");
        }
    }

    #[test]
    fn a_message_is_queued_unless_it_interrupts() {
        let sent: SendCrewTask =
            serde_json::from_value(json!({"task": "t4k2az", "text": "hi"})).unwrap();
        assert!(!sent.interrupt);
        assert_eq!(
            serde_json::to_value(&sent).unwrap(),
            json!({"task": "t4k2az", "text": "hi"})
        );
    }

    #[test]
    fn a_question_says_so_only_where_an_approval_is_for_once() {
        let mut asked = json!({
            "id": "q1", "text": "May I?", "to": "you", "at": "2026-12-23T06:00:00Z",
            "command": "cd scripts && ./check.sh", "kind": "command",
        });
        let question: CrewQuestion = serde_json::from_value(asked.clone()).unwrap();
        assert!(!question.is_once_only);
        assert_eq!(serde_json::to_value(&question).unwrap(), asked);

        asked["isOnceOnly"] = json!(true);
        let question: CrewQuestion = serde_json::from_value(asked.clone()).unwrap();
        assert!(question.is_once_only);
        assert_eq!(serde_json::to_value(&question).unwrap(), asked);
    }

    #[test]
    fn a_reference_is_called_ref_on_the_wire() {
        let query = CrewTasksQuery {
            goal: Some("o1a2b3".into()),
            ..CrewTasksQuery::default()
        };
        assert_eq!(
            serde_json::to_value(query).unwrap(),
            json!({"goal": "o1a2b3"})
        );
    }
}
