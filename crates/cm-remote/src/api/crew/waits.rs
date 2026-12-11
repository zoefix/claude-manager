//! Outside conditions: what 駕駛員 watches, or a member waits for. The computer checks them itself.

use cm_chat_proto::Timestamp;
use serde::{Deserialize, Serialize};

use super::words::words;
use crate::api::lenient::or_unknown;

words! {
    CrewWatchState {
        Pending,
        Met,
        /// Its deadline passed first.
        Expired,
        Cancelled,
    }
}

/// What is waited for. A path is relative to the project's folder it is in.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CrewCondition {
    /// This time has come.
    Time { at: Timestamp },
    /// The file appears or changes.
    File {
        #[serde(default)]
        path: String,
    },
    /// The file holds these words.
    Log {
        #[serde(default)]
        path: String,
        #[serde(default)]
        contains: String,
    },
    /// A process on the computer ends.
    Process {
        #[serde(default)]
        pid: u32,
    },
    /// A background job of 協作 ends (`crew.jobs`).
    Job {
        #[serde(default)]
        job: String,
    },
    /// `crew3`: any one of the files appears or changes; at most
    /// [`MAX_CREW_CONDITION_FILES`](crate::api::limits::MAX_CREW_CONDITION_FILES), each relative
    /// as `file`'s.
    Files {
        #[serde(default)]
        paths: Vec<String>,
    },
    /// `crew4`: the answer to the task's own question on the board.
    Answer {
        #[serde(default)]
        thread: String,
        /// The task asked; absent: 駕駛員.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<String>,
    },
    /// A kind a newer computer added.
    #[default]
    #[serde(other)]
    Unknown,
}

/// One condition and how it stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewWatch {
    pub id: String,
    pub project: String,
    pub goal: String,
    /// A member's wait; absent: 駕駛員's watch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    #[serde(default, deserialize_with = "or_unknown")]
    pub condition: CrewCondition,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub deadline: Timestamp,
    #[serde(default, deserialize_with = "or_unknown")]
    pub state: CrewWatchState,
    /// What was seen when it ended, in plain words, without paths or addresses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<Timestamp>,
}

/// `crew.watches`: a project's conditions, pending ones first, then the latest ended, at most
/// [`MAX_CREW_WATCHES`](crate::api::limits::MAX_CREW_WATCHES). `crew.watch` says `watch` when
/// they changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewWatchesQuery {
    pub project: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewWatches {
    pub project: String,
    #[serde(default)]
    pub watches: Vec<CrewWatch>,
}

/// `crew.cancelWatch`: whoever waits on it is told, and goes on. The answer is the condition as
/// it then stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CancelCrewWatch {
    pub watch: String,
}
