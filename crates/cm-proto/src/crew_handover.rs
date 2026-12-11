//! A goal's handover page (`docs/crew.md`〈駕駛員對話〉): where the goal stands as Claude Manager
//! keeps it, which a new lead conversation of the goal starts from, and the notes its leads
//! wrote before a planned switch.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::{
    CrewAsk, CrewAskKind, CrewJob, CrewPost, CrewTask, CrewThread, CrewWatch, TeamHandoverCause,
};

/// Notes kept per goal.
pub const MAX_CREW_HANDOVER_NOTES: usize = 5;
/// Longest note kept, in bytes.
pub const MAX_CREW_HANDOVER_NOTE_BYTES: usize = 4 * 1024;

/// `crew.handover`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewHandover {
    pub goal: String,
    /// When it was put together.
    pub at: Timestamp,
    /// Its tasks that are not closed, newest first.
    pub tasks: Vec<CrewTask>,
    /// What its lead watches, timers too, the soonest due first.
    pub watches: Vec<CrewWatch>,
    /// Background jobs of its lead and members that run now, newest first.
    pub jobs: Vec<CrewJob>,
    /// What waits for the person, newest first.
    pub asks: Vec<CrewAsk>,
    /// Asks answered or dismissed today, newest first.
    pub answered: Vec<CrewHandoverAnswer>,
    /// Tasks merged today, newest first.
    pub merged: Vec<CrewHandoverMerge>,
    /// Notes its leads wrote before a planned switch, newest first.
    pub notes: Vec<CrewHandoverNote>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub planned: Option<CrewHandoverPlan>,
    /// Threads of the board passed up to 駕駛員, newest first (`docs/crew-board.md`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<CrewThread>>"))]
    pub threads: Vec<CrewThread>,
    /// The goal's pinned decisions, newest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<CrewPost>>"))]
    pub decisions: Vec<CrewPost>,
}

/// An ask settled today.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewHandoverAnswer {
    pub id: String,
    pub kind: CrewAskKind,
    /// The question, or the report's line.
    pub text: String,
    /// Absent: dismissed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub answer: Option<String>,
    pub at: Timestamp,
}

/// A task merged today.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewHandoverMerge {
    pub task: String,
    pub title: String,
    pub member_name: String,
    pub at: Timestamp,
}

/// What a lead wrote for the one after it, asked before a planned switch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewHandoverNote {
    pub text: String,
    /// The name of the lead card that wrote it.
    pub by: String,
    pub at: Timestamp,
    /// Why the switch was planned.
    pub cause: TeamHandoverCause,
}

/// A switch planned before its lead must stop: it waits for the lead's note, at most until
/// `until`, and never happens while a task of the goal is merged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewHandoverPlan {
    pub cause: TeamHandoverCause,
    pub since: Timestamp,
    /// The lead was asked for its note.
    pub is_asked: bool,
    pub until: Timestamp,
    /// The name of the lead card that takes over; absent: the same lead, in a new conversation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub to: Option<String>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_plan_says_where_it_goes_only_when_it_is_another_card() {
        let plan = CrewHandoverPlan {
            cause: TeamHandoverCause::RecordTooLarge,
            since: Timestamp::UNIX_EPOCH,
            is_asked: true,
            until: Timestamp::UNIX_EPOCH,
            to: None,
        };
        let value = serde_json::to_value(&plan).unwrap();
        assert_eq!(
            value,
            json!({
                "cause": "record_too_large",
                "since": "1970-01-01T00:00:00Z",
                "isAsked": true,
                "until": "1970-01-01T00:00:00Z",
            })
        );
    }
}
