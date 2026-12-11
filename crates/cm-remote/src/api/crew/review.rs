//! A member's structured report, and the review loop between a task and the one that reviews it:
//! the reviewer's comments go back to the author, at most
//! [`MAX_CREW_REVIEW_ROUNDS`](crate::api::limits::MAX_CREW_REVIEW_ROUNDS) times.

use std::fmt;

use cm_chat_proto::Timestamp;
use serde::{Deserialize, Serialize};

use super::task::CrewText;
use super::words::words;
use crate::api::lenient::or_unknown;
use crate::redact::Length;

words! {
    /// Where the work stands, in the member's own judgement.
    CrewReportStanding {
        Done,
        /// Done, and not verified yet.
        Unverified,
        /// It waits for something outside it.
        WaitingExternal,
        /// Someone must decide something first.
        NeedsDecision,
        Failed,
    }

    /// A review's verdict.
    CrewVerdict {
        /// 可放行.
        Ready,
        /// 修了再放行.
        FixThenMerge,
    }
}

/// A task's latest structured report (`crew.taskDetail`): the conclusion and what it needs of
/// the person always show; the rest opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewReportCard {
    #[serde(default, deserialize_with = "or_unknown")]
    pub standing: CrewReportStanding,
    #[serde(default)]
    pub conclusion: String,
    /// Links, or paths relative to the repository, that show it; at most
    /// [`MAX_CREW_EVIDENCE`](crate::api::limits::MAX_CREW_EVIDENCE).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_step: Option<String>,
    /// What it needs 駕駛員 to do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub for_lead: Option<String>,
    /// What it needs the person to decide.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub for_boss: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<CrewVerdict>,
    /// How many comments it holds: `crew.reviewComments` has them.
    #[serde(default)]
    pub comments: u32,
    /// Files delivered with it, relative to the repository. The phone shows them; it cannot have
    /// the computer open one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    pub at: Timestamp,
}

/// A task that reviews another one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewReview {
    /// The task under review.
    pub of: String,
    /// 1 for the first look; one more each time the author's fix comes back to it.
    #[serde(default)]
    pub round: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<CrewVerdict>,
    /// Its comments went back to the author and the fix is awaited.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_sent_back: bool,
}

/// One comment of a review, where it is about.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewReviewComment {
    /// Its place among the report's comments, from 0: what `crew.sendBack` names.
    #[serde(default)]
    pub index: u32,
    /// Relative to the repository.
    #[serde(default)]
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// Its first [`CREW_COMMENT_BYTES`](crate::api::limits::CREW_COMMENT_BYTES).
    #[serde(default)]
    pub text: CrewText,
    /// A test that fails because of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test: Option<String>,
    /// `crew4`: the command its reviewer ran and what it printed, its first
    /// [`CREW_COMMENT_EVIDENCE_BYTES`](crate::api::limits::CREW_COMMENT_EVIDENCE_BYTES).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<CrewText>,
    /// `crew4`: shown without evidence, so `crew.sendBack` refuses it (`crew{unproven}`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_unproven: bool,
}

/// `crew.reviewComments`: a review task's comments, in pages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewReviewCommentsQuery {
    /// The review task.
    pub task: String,
    /// The `next` of the page before; without it, the first page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewReviewComments {
    pub task: String,
    #[serde(default)]
    pub comments: Vec<CrewReviewComment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

/// `crew.sendBack`: a review's comments go to the author of the task under review, as one
/// message. The answer is the review task. `Debug` leaves the note out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SendBackCrewReview {
    /// The review task.
    pub task: String,
    /// [`CrewReviewComment::index`]es; empty: all of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comments: Vec<u32>,
    /// Said along with them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl fmt::Debug for SendBackCrewReview {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SendBackCrewReview")
            .field("task", &self.task)
            .field("comments", &self.comments.len())
            .field("note", &self.note.as_ref().map(|note| Length(note.len())))
            .finish()
    }
}
