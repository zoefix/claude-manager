//! Tasks: each one member's conversation, usually in a worktree of its own, which never comes
//! this way; its branch does.

use std::fmt;

use cm_chat_proto::{ChatRef, Timestamp};
use serde::{Deserialize, Serialize};

use super::command::CrewCommandText;
use super::goal::CrewWiderFolder;
use super::inbox::CrewPassedOn;
use super::review::CrewReportCard;
use super::runs::CrewRunsWith;
use super::task_notes::{CrewQuestionKind, CrewStopCause, CrewTaskNotes};
use super::verify::{CrewTaskBoard, CrewVerification};
use super::waits::{CrewCondition, CrewWatch};
use super::words::{
    CrewActivityKind, CrewActor, CrewClosedHow, CrewHistoryKind, CrewNext, CrewOutcome,
    CrewQuestionTo, CrewShortage, CrewSpeaker, CrewStopReason, CrewTaskState, CrewTextOf,
    CrewWaitReason, CrewWorkspace,
};
use super::words3::CrewTaskResult;
use super::worker::CrewWorkerRef;
use crate::api::lenient::or_unknown;
use crate::redact::Length;

/// A text that may be cut: its start, and how long all of it is, in bytes, when that is more.
/// `Debug` leaves it out.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewText {
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u32>,
}

impl fmt::Debug for CrewText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CrewText")
            .field("text", &Length(self.text.len()))
            .field("total", &self.total)
            .finish()
    }
}

/// One task as lists show it, and its event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewTask {
    pub id: String,
    pub goal: String,
    pub project: String,
    #[serde(default)]
    pub title: String,
    /// The project's own number for it, as 駕駛員 gave it.
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    /// The member card it was given to; `None` once the card is gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
    /// The card's name as it was.
    #[serde(default)]
    pub member_name: String,
    #[serde(default, deserialize_with = "or_unknown")]
    pub worker: CrewWorkerRef,
    #[serde(default)]
    pub worker_name: String,
    /// What it works with now.
    #[serde(flatten)]
    pub runs: CrewRunsWith,
    #[serde(default, deserialize_with = "or_unknown")]
    pub state: CrewTaskState,
    /// Whose move it is, and what.
    #[serde(default, deserialize_with = "or_unknown")]
    pub next: CrewNext,
    /// With `working`: what it does now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<CrewActivity>,
    /// With `waiting`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait: Option<CrewWait>,
    /// With `asking`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<CrewQuestion>,
    /// With `stopped`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<CrewStop>,
    /// With `done`, and kept once closed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<CrewOutcome>,
    /// The first sentences of its report, or of its latest progress note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// With `closed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed: Option<CrewClosed>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub depends_on: Vec<String>,
    /// Capacities it takes while it works.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uses: Vec<String>,
    #[serde(default, deserialize_with = "or_unknown")]
    pub workspace: CrewWorkspace,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// What it changed so far, as last counted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<CrewChanges>,
    /// An account's conversation, for `chat.open`: the running one, else its record. Absent
    /// while there is none. Speak to the member with `crew.send` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<ChatRef>,
    /// The conversation in `chat` runs now; otherwise it is read from its record.
    #[serde(default)]
    pub is_chat_live: bool,
    /// It has a transcript of its own (`crew.transcript`): an agent on the computer.
    #[serde(default)]
    pub has_transcript: bool,
    /// While it works, the member reads messages as they come; otherwise a message waits for
    /// its turn to end, or interrupts it.
    #[serde(default)]
    pub is_live: bool,
    /// A message can go on with it; otherwise it is only read.
    #[serde(default)]
    pub can_continue: bool,
    /// Messages to it not read yet.
    #[serde(default)]
    pub unread: u32,
    pub created_at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settled_at: Option<Timestamp>,
    /// Since when it is in this state.
    pub since: Timestamp,
    /// `crew2`: what its row marks.
    #[serde(flatten)]
    pub notes: CrewTaskNotes,
    /// `crew3`: what its work came to, once it is done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<CrewTaskResult>,
    /// `crew4`: what waits on the board for it, or for its answer; absent when nothing does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board: Option<CrewTaskBoard>,
    /// `crew4`: who verifies its work and how far that is; absent for a task nobody was to
    /// verify.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification: Option<CrewVerification>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewActivity {
    #[serde(default, deserialize_with = "or_unknown")]
    pub kind: CrewActivityKind,
    /// The command, the file, or its own progress note, in one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    pub since: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewWait {
    #[serde(default, deserialize_with = "or_unknown")]
    pub reason: CrewWaitReason,
    /// `dependency`: the tasks it waits for that are not merged or closed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<String>,
    /// `capacity`: its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacity: Option<String>,
    /// `resting`: when its worker is back, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Timestamp>,
    /// `memory`: what is short.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short: Option<CrewShortage>,
    /// `folder`: what the person would have to give its worker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wider: Option<CrewWiderFolder>,
    /// `crew2`: the reason as the computer has it, where `reason` is the nearest an older phone
    /// knows (`quota` reads `resting` there, `chats` `seat`, `condition` `unknown`, `hand_in`
    /// `dependency`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actual_reason: Option<CrewWaitReason>,
    /// `crew2`, with `seat` and `capacity`: its place in the queue, 1 first, and the queue's
    /// length.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue: Option<u32>,
    /// `crew2`, with `seat` and `capacity`: the tasks that hold what it waits for, at most
    /// [`MAX_CREW_HOLDERS`](crate::api::limits::MAX_CREW_HOLDERS).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holders: Vec<String>,
    /// `crew2`: a rough guess of when it starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eta: Option<Timestamp>,
    /// `crew2`, with `condition`: what it waits for (`until` is the deadline), and its watch.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "or_unknown"
    )]
    pub condition: Option<CrewCondition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewQuestion {
    pub id: String,
    /// Cut when long: `crew.taskText` has all of it.
    #[serde(default)]
    pub text: CrewText,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    #[serde(default, deserialize_with = "or_unknown")]
    pub to: CrewQuestionTo,
    pub at: Timestamp,
    /// `crew2`: Claude Manager's own question, to be worded by the phone; absent: the member's
    /// words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<CrewQuestionKind>,
    /// `crew2`, with `command`: the command asked for, to approve with `crew.approve` when it is
    /// whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<CrewCommandText>,
    /// `crew3`, with `command`: the member's own words on what it does, as
    /// [`CrewInboxItem::summary`](super::CrewInboxItem::summary).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// `crew3`, with `command`: 駕駛員 put it to the person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passed_on: Option<CrewPassedOn>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewStop {
    #[serde(default, deserialize_with = "or_unknown")]
    pub reason: CrewStopReason,
    /// What the program or provider said, in one or two lines, without paths or addresses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// `crew2`: what it was, when the computer knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<CrewStopCause>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewClosed {
    #[serde(default, deserialize_with = "or_unknown")]
    pub how: CrewClosedHow,
    /// With `merged`: the merge on the goal's branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    #[serde(default, deserialize_with = "or_unknown")]
    pub by: CrewActor,
    pub at: Timestamp,
    /// `crew2`: its worktree stays until the person removes it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keeps_worktree: bool,
    /// `crew3`, with `merged`: since when its work is in the work branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub landed_at: Option<Timestamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewChanges {
    #[serde(default)]
    pub files: u32,
    #[serde(default)]
    pub insertions: u32,
    #[serde(default)]
    pub deletions: u32,
}

/// `crew.tasks`: a project's or one goal's tasks (one of them is needed, and with both only
/// tasks of both), newest first; with `closed` the closed ones, else the others.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewTasksQuery {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    /// A member card's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
    /// In the title, the summary or the reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub closed: bool,
    /// `crew3`, only to a computer that gave it: the tasks of one result, open or closed;
    /// `closed` does not count then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<CrewTaskResult>,
    /// The `next` of the page before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// At most [`CREW_TASKS_PAGE`](crate::api::limits::CREW_TASKS_PAGE), the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// A page holds fewer than asked for when they would not fit.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewTaskPage {
    #[serde(default)]
    pub tasks: Vec<CrewTask>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    #[serde(default)]
    pub total: u32,
}

/// `crew.taskDetail`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetCrewTask {
    pub task: String,
}

/// One task, whole but for long texts, which `crew.taskText` pages through.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewTaskDetail {
    pub task: Box<CrewTask>,
    #[serde(default)]
    pub spec: CrewText,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The speed it runs at, when the card or 駕駛員 named one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<String>,
    /// Its latest report.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<CrewText>,
    /// With `closed`, while its worktree is still there: why it stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<String>,
    /// The files it changed, as many as fit.
    #[serde(default)]
    pub files: Vec<CrewChangedFile>,
    /// How many files it changed in all, when `files` does not hold each.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files_total: Option<u32>,
    /// What happened to it, oldest first: the latest, as many as fit.
    #[serde(default)]
    pub history: Vec<CrewHistoryEntry>,
    /// `crew2`: its latest structured report.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_card: Option<CrewReportCard>,
    /// `crew2`: what it waits for or waited for, newest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub watches: Vec<CrewWatch>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewChangedFile {
    /// Relative to the repository.
    #[serde(default)]
    pub path: String,
    /// `None` for a binary file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewHistoryEntry {
    pub at: Timestamp,
    /// Absent: Claude Manager itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<CrewSpeaker>,
    #[serde(default, deserialize_with = "or_unknown")]
    pub what: CrewHistoryKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// `crew.taskText`: a page of one of a task's long texts, from byte `offset`. The answer is
/// [`ItemTextPage`](cm_chat_proto::ItemTextPage); a text it does not have is
/// `notFound{what: text}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewTaskTextQuery {
    pub task: String,
    #[serde(deserialize_with = "super::words::known")]
    pub of: CrewTextOf,
    #[serde(default)]
    pub offset: u32,
}
