//! External conditions (`docs/crew.md`): what a lead watches or a member waits for. The daemon
//! checks them itself, without any model.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// A watch's deadline when none is given.
pub const DEFAULT_CREW_WATCH_HOURS: u32 = 24;
/// The longest deadline of a watch.
pub const MAX_CREW_WATCH_HOURS: u32 = 7 * 24;
/// Longest note of a watch, in characters.
pub const MAX_CREW_WATCH_NOTE_CHARS: usize = 200;
/// Longest string a log is searched for, in characters.
pub const MAX_CREW_WATCH_TEXT_CHARS: usize = 200;
/// Watches of one goal's lead pending at once unless the project sets another number, from
/// [`MIN_CREW_WATCHES`] to [`MAX_CREW_WATCHES`]; each member's task has one wait of its own.
pub const DEFAULT_CREW_WATCHES: u32 = 32;
pub const MIN_CREW_WATCHES: u32 = 8;
pub const MAX_CREW_WATCHES: u32 = 128;
/// Least minutes between two tellings of a watch that repeats, unless it asks for more.
pub const DEFAULT_CREW_WATCH_EVERY_MINUTES: u32 = 5;
/// Most files one condition waits for.
pub const MAX_CREW_WATCH_FILES: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CrewCondition {
    /// This time has come.
    Time { at: Timestamp },
    /// The file appears or changes. A path inside the goal's project folders.
    File { path: String },
    /// Any of the files appears or changes.
    Files { paths: Vec<String> },
    /// The file contains the string.
    Log { path: String, contains: String },
    /// A process on this computer ends.
    Process { pid: u32 },
    /// A host job ends.
    Job { job: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewWatchState {
    Pending,
    Met,
    /// Its deadline passed first.
    Expired,
    Cancelled,
}

/// One registered condition (the `crew.watch` event).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewWatch {
    pub id: String,
    pub project: String,
    pub goal: String,
    /// A member's wait; absent: the lead's watch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub task: Option<String>,
    pub condition: CrewCondition,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub note: Option<String>,
    pub deadline: Timestamp,
    pub state: CrewWatchState,
    /// What was seen when it ended, in plain words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub detail: Option<String>,
    pub at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub ended_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewWatchTarget {
    pub watch: String,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_condition_says_its_kind() {
        let log = CrewCondition::Log {
            path: "/repo/build.log".into(),
            contains: "done".into(),
        };
        assert_eq!(
            serde_json::to_value(log).unwrap(),
            json!({"kind": "log", "path": "/repo/build.log", "contains": "done"})
        );
    }
}
