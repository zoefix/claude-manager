//! A member's structured report, and the review loop between a task and its reviewer
//! (`docs/crew.md`).

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Longest conclusion line of a report, in characters.
pub const MAX_CREW_CONCLUSION_CHARS: usize = 200;
/// Longest of its other fields, in characters.
pub const MAX_CREW_REPORT_LINE_CHARS: usize = 500;
/// Most evidence links of one report.
pub const MAX_CREW_EVIDENCE: usize = 10;
/// Most comments of one review.
pub const MAX_CREW_REVIEW_COMMENTS: usize = 50;
/// Longest text of a review comment (and of its failing test), in characters.
pub const MAX_CREW_COMMENT_CHARS: usize = 2000;
/// Most times a review goes back to the same reviewer.
pub const MAX_CREW_REVIEW_ROUNDS: u32 = 3;

/// Where the work stands, in the member's own judgement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewStanding {
    Done,
    /// Done, and not verified yet.
    Unverified,
    /// It waits for something outside it.
    WaitingExternal,
    /// Someone must decide something first.
    NeedsDecision,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewVerdict {
    /// 可放行.
    Ready,
    /// 修了再放行.
    FixThenMerge,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewReviewComment {
    /// Relative to the repository.
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub line: Option<u32>,
    pub text: String,
    /// A test that fails because of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub test: Option<String>,
    /// A verifier's evidence: the command it ran and what that printed, at most
    /// [`MAX_CREW_EVIDENCE_CHARS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub evidence: Option<String>,
    /// 未證實: a verifier found no evidence for it, so it does not go back to the author.
    /// `unproven` reads as it too: the member tools' word.
    #[serde(
        default,
        alias = "unproven",
        skip_serializing_if = "std::ops::Not::not"
    )]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_unproven: bool,
}

/// Longest evidence of one review comment, in characters.
pub const MAX_CREW_EVIDENCE_CHARS: usize = 2_000;

/// The latest structured report of a task (`crew.taskDetail`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewReportCard {
    pub standing: CrewStanding,
    pub conclusion: String,
    /// Links or paths that show it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub evidence: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub next_step: Option<String>,
    /// What it needs the lead to do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub for_lead: Option<String>,
    /// What it needs the person to decide.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub for_boss: Option<String>,
    /// A review's verdict.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub verdict: Option<CrewVerdict>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<CrewReviewComment>>"))]
    pub comments: Vec<CrewReviewComment>,
    /// Files delivered with it, as paths on this computer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub files: Vec<String>,
    pub at: Timestamp,
}

/// A task that reviews another one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewReview {
    /// The task under review.
    pub of: String,
    /// 1 for the first look; rises each time the author's fix comes back to it.
    pub round: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub verdict: Option<CrewVerdict>,
    /// Its comments went back to the author and the fix is awaited.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_sent_back: bool,
}

/// `crew.sendBack`: a review's comments go to the author of the task under review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SendBackCrewReview {
    /// The review task.
    pub task: String,
    /// Positions in its comments; empty: all of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<u32>>"))]
    pub comments: Vec<u32>,
    /// Said along with them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub note: Option<String>,
}
