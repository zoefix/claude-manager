//! A goal's board (`crew.board`, `docs/crew-board.md`): threads where members ask, answer, warn
//! and claim paths, with 駕駛員's and the person's pinned decisions, and what a phone does on it:
//! post, decide, close, reopen or pass a thread up, and wake a done task to answer. All of it is
//! `crew4`: only a session given [`PhoneFeature::Crew4`](crate::api::PhoneFeature) reads or
//! sends any of it, and the computer sends a phone without it none of its fields. What members
//! wrote is data, cut to fit, each line that looks like it holds a key replaced with `…`; paths
//! are relative to the repository.

use cm_chat_proto::Timestamp;
use serde::{Deserialize, Serialize};

use super::task::CrewText;
use super::words::words;
use crate::api::lenient::or_unknown;

words! {
    /// What a post is.
    CrewPostKind {
        /// To exactly one task, or to 駕駛員.
        Question,
        /// To whoever asked.
        Answer,
        /// To those a change affects.
        Warning,
        /// Paths its member will change; it reaches nobody.
        Claim,
        /// 駕駛員's or the person's, pinned.
        Decision,
        /// The computer's own, from facts: `fact` says which.
        System,
    }

    /// Where a thread stands.
    CrewThreadState {
        Open,
        Answered,
        /// Passed up to 駕駛員: `passedUp` says why.
        WithLead,
        Decided,
        Closed,
    }

    /// Why a thread went to 駕駛員.
    CrewPassUp {
        Named,
        CannotAnswer,
        Unanswered,
        TooLong,
        Withdrawn,
        LeadOnly,
        ByYou,
    }

    /// Who wrote a post, or whom it reaches.
    CrewPosterKind {
        /// A member, by its task.
        Task,
        Lead,
        You,
        System,
    }

    /// How far a post got to one of those it is for.
    CrewPostStage {
        Pending,
        Delivered,
        Read,
        /// Kept for when it starts again.
        Later,
        Withdrawn,
    }

    /// What a system post tells of.
    CrewBoardFact {
        Merged,
        GoalMerged,
        Landed,
        Overlap,
        Handoff,
        Review,
    }

    /// The project's 討論板 setting.
    CrewBoardMode {
        On,
        LeadOnly,
        Off,
    }

    /// Where `crew.boardSettle` puts a thread.
    CrewSettleTo {
        /// 「我來決定」: `text` is the decision.
        Decided,
        Closed,
        Open,
        /// 「交給駕駛員」.
        Lead,
    }

    /// How far a task's verification is (`docs/crew-board.md`〈驗證員〉).
    CrewVerifyState {
        /// To be verified once it reports done.
        Pending,
        /// Done; its verifier card has no free seat yet.
        Waiting,
        Verifying,
        Passed,
        /// Its comments went back to its author: `round` of 3.
        SentBack,
        /// Three rounds went by: 駕駛員 judges it.
        WithLead,
        /// Nobody verifies it: `skip` says why.
        Skipped,
    }

    /// How a task's verifier was chosen.
    CrewVerifyChoice {
        Named,
        Default,
    }

    /// Why nobody verifies a task.
    CrewVerifySkip {
        Declined,
        Review,
        NoBranch,
        NoVerifier,
    }
}

/// Who wrote a post, or whom it reaches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewPoster {
    #[serde(default, deserialize_with = "or_unknown")]
    pub kind: CrewPosterKind,
    /// `task`: which.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// `task`: its member card, while the card is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
    /// The card's name when it posted; `lead`: the lead card's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewPostTo {
    pub who: CrewPoster,
    #[serde(default, deserialize_with = "or_unknown")]
    pub stage: CrewPostStage,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewPostFact {
    #[serde(default, deserialize_with = "or_unknown")]
    pub kind: CrewBoardFact,
    /// The other task it is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// That task's title, or the landing goal's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// One post; never changed once made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewPost {
    pub id: String,
    pub thread: String,
    #[serde(default, deserialize_with = "or_unknown")]
    pub kind: CrewPostKind,
    pub by: CrewPoster,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub to: Vec<CrewPostTo>,
    /// For every task of the goal not closed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_to_all: bool,
    /// Relative to the repository, each at most
    /// [`CREW_PATH_BYTES`](crate::api::limits::CREW_PATH_BYTES).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// Its first [`CREW_POST_BYTES`](crate::api::limits::CREW_POST_BYTES), or on a page of
    /// `crew.board` [`CREW_POST_PREVIEW_BYTES`](crate::api::limits::CREW_POST_PREVIEW_BYTES).
    #[serde(default)]
    pub text: CrewText,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fact: Option<CrewPostFact>,
    /// Read from a member's last words, not posted with the tool: the phone says so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_from_text: bool,
    pub at: Timestamp,
}

/// A question, a warning or one other post, and what followed it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewThread {
    pub id: String,
    pub project: String,
    pub goal: String,
    /// The kind of the post that opened it.
    #[serde(default, deserialize_with = "or_unknown")]
    pub kind: CrewPostKind,
    #[serde(default, deserialize_with = "or_unknown")]
    pub state: CrewThreadState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passed_up: Option<CrewPassUp>,
    /// It waits for the person.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_for_you: bool,
    /// The task asked is done or stopped: `crew.boardWake` has it answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_wake: Option<String>,
    /// Oldest first. On a page of `crew.board`, the one that opened it and the latest
    /// ([`CREW_THREAD_PREVIEW_POSTS`](crate::api::limits::CREW_THREAD_PREVIEW_POSTS)), each text
    /// cut to [`CREW_POST_PREVIEW_BYTES`](crate::api::limits::CREW_POST_PREVIEW_BYTES);
    /// `crew.thread` and the event carry all that fit, the oldest after the first left out
    /// first.
    #[serde(default)]
    pub posts: Vec<CrewPost>,
    /// Posts left out of `posts`, after the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more: Option<u32>,
    pub at: Timestamp,
    pub updated_at: Timestamp,
}

/// Which threads a page holds; absent fields do not filter.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewBoardFilter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<CrewPostKind>,
    /// A member card's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
}

/// `crew.board`. Needs to view; `crew4`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewBoardQuery {
    pub goal: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<CrewBoardFilter>,
    /// The `next` of the page before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

/// What the board cost this hour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewBoardBudget {
    /// Turns the board caused in the goal this hour.
    #[serde(default)]
    pub turns: u32,
    #[serde(default)]
    pub limit: u32,
    #[serde(default, deserialize_with = "or_unknown")]
    pub mode: CrewBoardMode,
    /// The hour's turns ran out: the goal's board reaches 駕駛員 only until then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub braked_until: Option<Timestamp>,
}

/// A page of a goal's board, at most [`CREW_PAGE_BYTES`](crate::api::limits::CREW_PAGE_BYTES).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewBoard {
    pub project: String,
    pub goal: String,
    /// The latest changed first, at most
    /// [`MAX_CREW_BOARD_THREADS`](crate::api::limits::MAX_CREW_BOARD_THREADS).
    #[serde(default)]
    pub threads: Vec<CrewThread>,
    /// The goal's pinned decisions, newest first, whatever the filter, at most
    /// [`MAX_CREW_BOARD_DECISIONS`](crate::api::limits::MAX_CREW_BOARD_DECISIONS).
    #[serde(default)]
    pub decisions: Vec<CrewPost>,
    pub budget: CrewBoardBudget,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

/// `crew.thread`: a thread whole; what was on its way to the person in it is read. Needs to
/// view; `crew4`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetCrewThread {
    pub thread: String,
}

/// `crew.boardWake`: 「叫醒它回答」, the thread's `canWake` task goes on to answer it. Needs to
/// command 協作; `crew4`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WakeCrewThread {
    pub thread: String,
}

/// `crew.boardPost`: the person posts. Needs to command 協作; `crew4`. Without `thread` a
/// question, warning or decision opens one; an answer always goes in one. Refused while the
/// project's board is off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PostCrewBoard {
    pub goal: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    /// `question`, `answer`, `warning` or `decision`.
    pub kind: CrewPostKind,
    /// Task ids of the goal, at most
    /// [`MAX_CREW_POST_NAMED`](crate::api::limits::MAX_CREW_POST_NAMED); a question names
    /// exactly one, or `isToLead`, or else goes to whoever owns its `paths`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub to: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_to_lead: bool,
    /// A warning or a decision for every task of the goal not closed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_to_all: bool,
    /// Relative to the repository, at most
    /// [`MAX_CREW_POST_PATHS`](crate::api::limits::MAX_CREW_POST_PATHS).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// At most [`MAX_CREW_POST_CHARS`](crate::api::limits::MAX_CREW_POST_CHARS).
    pub text: String,
}

/// `crew.boardSettle`. Needs to command 協作; `crew4`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettleCrewThread {
    pub thread: String,
    pub to: CrewSettleTo,
    /// `decided`: the decision (needed); otherwise a line posted with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// The `board` change of the crew stream: a thread of a goal that changed, as `crew.thread`
/// gives it, and the hour's budget; only the budget when `threads` is empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewBoardChange {
    pub project: String,
    pub goal: String,
    #[serde(default)]
    pub threads: Vec<CrewThread>,
    pub budget: CrewBoardBudget,
}

/// A task's board mark on its row; `crew4`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewTaskBoard {
    /// Questions asked of it, not answered yet.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub owed: u32,
    /// Warnings for it, not read yet.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub warnings: u32,
    /// Its own questions not answered yet.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub asked: u32,
}

/// Who verifies a task's work and how far that is; `crew4`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewVerification {
    #[serde(default, deserialize_with = "or_unknown")]
    pub state: CrewVerifyState,
    /// The verifier card, while it is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chosen: Option<CrewVerifyChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip: Option<CrewVerifySkip>,
    /// The verification review under way, or the last one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<String>,
    /// The round under way or last, from 1; 0 before the first.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub round: u32,
    /// Rounds before it goes to 駕駛員 to judge; absent for a task nobody verifies.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub round_limit: u32,
    /// Its verifier works with the same family of models as its author.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_same_family: bool,
}

fn is_zero(count: &u32) -> bool {
    *count == 0
}
