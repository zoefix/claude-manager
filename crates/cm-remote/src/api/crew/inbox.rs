//! What waits for the person without blocking anyone (`crew.inbox`): 駕駛員's questions with their
//! options, a report's line for the person, a member's request to run a command, and every other
//! card of the computer's 「等你決定」, each acted on with the method of its own.

use std::fmt;

use cm_chat_proto::Timestamp;
use serde::{Deserialize, Serialize};

use super::command::CrewCommandText;
use super::goal::CrewWiderFolder;
use super::task::CrewText;
use super::words::words;
use super::words3::{CrewDueStage, CrewUrgency};
use super::worker::CrewWorkerName;
use crate::api::lenient::or_unknown;
use crate::redact::Length;

words! {
    /// What a question of a goal's is.
    CrewAskKind {
        /// 駕駛員's own question to the person (`ask_user`).
        Question,
        /// A task's report has a line for the person (`for_boss`).
        Report,
        /// `crew3`: another goal's 駕駛員 opened this goal: `text` is that goal's title. Dismissing
        /// it is all it needs.
        NewGoal,
    }

    /// What one card of the inbox is about; each says which of [`CrewInboxItem`]'s fields it
    /// fills.
    CrewInboxKind {
        /// A member asks the person: `task`, `id` (the question), `text`, `options`.
        Question,
        /// A member asks to run a command: `task`, `id` (the question), `text` (why), `command`.
        Approval,
        /// 駕駛員 asks: `goal`, `id` (the ask), `text`, `options`, `recommended`.
        Ask,
        /// A report's line for the person: `task`, `id` (the ask), `text`.
        Report,
        /// A goal's branch waits for the person's yes before it lands: `goal`.
        Merge,
        /// 駕駛員 merged a task in a project that asks before handing in: `task`, `command` (the
        /// hand-in command that runs on the computer once the person hands it in).
        HandIn,
        /// A proposed lineup: `goal`, `id` (the lineup), `text` (its intro).
        Lineup,
        /// An account needs a folder only the person can give: `folder`, `goal`, `task`.
        Folder,
        /// A worker is signed out: `worker`.
        SignIn,
        /// An account needs Claude Code authorized once, at the computer: `worker`.
        Authorize,
        /// An account cannot load the remote managed settings its organization requires:
        /// `worker`.
        OrgSettings,
        /// A menu of Claude Code's own holds 駕駛員's terminal: `goal`. Only at the computer.
        LeadMenu,
        /// A question card waits in 駕駛員's conversation: `goal`.
        ChatCard,
        /// `crew3`: a goal's 駕駛員 opened a new goal: `goal` (the new one), `title` (its title),
        /// `text` (the title of the goal whose 駕駛員 opened it), `id` (the ask).
        NewGoal,
        /// `crew4`: a thread of the goal's board waits for the person: `goal`, `id` (the
        /// thread), `task` (who opened it, when a member did), `title` (the goal's), `text` (its
        /// opening post). Read at the computer for now.
        Thread,
    }
}

/// A question of a goal's for the person, which blocks nobody.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewAsk {
    pub id: String,
    pub goal: String,
    /// With `report`: the task whose report it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    #[serde(default, deserialize_with = "or_unknown")]
    pub kind: CrewAskKind,
    /// Its first [`CREW_ASK_BYTES`](crate::api::limits::CREW_ASK_BYTES).
    #[serde(default)]
    pub text: CrewText,
    /// To choose from, each at most
    /// [`CREW_ASK_OPTION_BYTES`](crate::api::limits::CREW_ASK_OPTION_BYTES); the person may
    /// write their own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// One of `options`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended: Option<String>,
    pub at: Timestamp,
    /// `crew3`: how soon 駕駛員 needs the answer; left out when normal.
    #[serde(default, skip_serializing_if = "CrewUrgency::is_normal")]
    pub urgency: Option<CrewUrgency>,
    /// `crew3`: by when 駕駛員 needs the answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<Timestamp>,
    /// `crew3`: the latest reminder of `due` the person had.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reminded: Option<CrewDueReminder>,
}

/// A reminder of a question's due time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewDueReminder {
    #[serde(default, deserialize_with = "or_unknown")]
    pub stage: CrewDueStage,
    pub at: Timestamp,
}

/// A command a member asked 駕駛員 to approve, which the person decides now: 駕駛員 passed it on
/// with its advice, or did not decide in time. 駕駛員's words are a model's: the phone says they
/// are its.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewPassedOn {
    /// None: nobody decided it in time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advice: Option<CrewAdvice>,
    pub at: Timestamp,
}

/// What 駕駛員 advises the person on a command it passed on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewAdvice {
    #[serde(default)]
    pub approve: bool,
    /// Its first [`CREW_ASK_BYTES`](crate::api::limits::CREW_ASK_BYTES), lines that look like
    /// they hold a secret replaced with `…`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// One thing that waits for the person, as data: the phone words it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewInboxItem {
    /// Stable while it waits.
    pub key: String,
    #[serde(default, deserialize_with = "or_unknown")]
    pub kind: CrewInboxKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// The task's or the goal's title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker: Option<CrewWorkerName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<CrewText>,
    /// With `approval` and `hand_in`: the command, verbatim, hidden characters named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<CrewCommandText>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended: Option<String>,
    /// The question, ask or lineup to act on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<CrewWiderFolder>,
    pub at: Timestamp,
    /// `crew3`: with `ask`, how soon and by when 駕駛員 needs the answer.
    #[serde(default, skip_serializing_if = "CrewUrgency::is_normal")]
    pub urgency: Option<CrewUrgency>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<Timestamp>,
    /// `crew3`: with `approval`, the member's own words on what the command does, at most
    /// [`MAX_CREW_COMMAND_SUMMARY_CHARS`](crate::api::limits::MAX_CREW_COMMAND_SUMMARY_CHARS),
    /// lines that look like they hold a secret replaced with `…`. A model's words: the phone
    /// says they are the member's, below the command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// `crew3`: with `approval`, 駕駛員 put it to the person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passed_on: Option<CrewPassedOn>,
}

/// `crew.inbox`: everything of a project that waits for the person, the most urgent first and,
/// as urgent, the oldest first; at most
/// [`MAX_CREW_INBOX`](crate::api::limits::MAX_CREW_INBOX), in pages. `crew.watch` says `inbox`
/// when it changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetCrewInbox {
    pub project: String,
    /// The `next` of the page before; without it, the first page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewInbox {
    pub project: String,
    #[serde(default)]
    pub items: Vec<CrewInboxItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

/// `crew.answerAsk`: one of the options, or the person's own words; it goes to the goal's 駕駛員.
/// The answer is the goal. `Debug` leaves the answer out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnswerCrewAsk {
    pub goal: String,
    pub ask: String,
    pub answer: String,
}

impl fmt::Debug for AnswerCrewAsk {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AnswerCrewAsk")
            .field("goal", &self.goal)
            .field("ask", &self.ask)
            .field("answer", &Length(self.answer.len()))
            .finish()
    }
}

/// `crew.dismissAsk`: it needs no answer (「不用回答」). The answer is the goal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DismissCrewAsk {
    pub goal: String,
    pub ask: String,
}

/// `crew.approve`: the person decides on a member's request to run a command, shown whole
/// (`CrewCommandText::is_whole`); one cut is refused. The answer is the task. `Debug` leaves the
/// note out. `always` goes only to a computer that gave `crew3`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApproveCrewCommand {
    pub task: String,
    /// The task's question (`CrewQuestion::id`).
    pub question: String,
    pub approve: bool,
    /// Said along with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// `crew3`, with `approve` only: the same command, trimmed and letter for letter, asked again
    /// by the same task is approved at once until the task closes or the computer's service
    /// restarts; at most 32 such a task. A phone asks its person to confirm what that covers,
    /// and to confirm it is them, first.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub always: bool,
}

impl fmt::Debug for ApproveCrewCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ApproveCrewCommand")
            .field("task", &self.task)
            .field("question", &self.question)
            .field("approve", &self.approve)
            .field("note", &self.note.as_ref().map(|note| Length(note.len())))
            .field("always", &self.always)
            .finish()
    }
}
