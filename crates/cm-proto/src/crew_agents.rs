//! The subagents a task's program started (Claude Code's Task tool and the like): the member's
//! own helpers in its current run, as the task list shows them. They are the member's, not
//! members of the crew: nobody sends them anything.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Subagents a task carries: every running one, then the newest ended ones.
pub const MAX_CREW_AGENT_ITEMS: usize = 12;
/// A subagent's title, in characters.
pub const MAX_CREW_AGENT_TITLE_CHARS: usize = 120;

/// The subagents the task's program started in its current run: counts, and the newest ones.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewAgents {
    pub running: u32,
    pub done: u32,
    /// Ended with an error, or cancelled.
    pub failed: u32,
    /// At most [`MAX_CREW_AGENT_ITEMS`]: every running one, then the newest ended ones. Oldest
    /// first.
    #[serde(default)]
    pub items: Vec<CrewAgent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewAgent {
    /// The tool call's id.
    pub id: String,
    /// Its description, or its type; at most [`MAX_CREW_AGENT_TITLE_CHARS`] characters.
    pub title: String,
    /// Its type (`Explore`, `general-purpose`, …), when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub kind: Option<String>,
    /// The model it was given, when not inherited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub model: Option<String>,
    pub state: CrewAgentState,
    pub started: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub ended: Option<Timestamp>,
    /// Tool calls it has made.
    #[serde(default)]
    pub steps: u32,
    /// What it is doing now: its latest step's short title; running ones only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub now: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_background: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewAgentState {
    Running,
    Done,
    /// Ended with an error, or cancelled.
    Failed,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_subagent_says_only_what_it_has() {
        let agents = CrewAgents {
            running: 1,
            done: 2,
            failed: 0,
            items: vec![CrewAgent {
                id: "toolu_01".into(),
                title: "Find the login handlers".into(),
                kind: Some("Explore".into()),
                model: None,
                state: CrewAgentState::Running,
                started: "2026-12-11T08:00:00Z".parse().unwrap(),
                ended: None,
                steps: 4,
                now: Some("Grep auth".into()),
                is_background: false,
            }],
        };
        let said = serde_json::to_value(&agents).unwrap();
        assert_eq!(
            said,
            json!({
                "running": 1, "done": 2, "failed": 0,
                "items": [{
                    "id": "toolu_01", "title": "Find the login handlers", "kind": "Explore",
                    "state": "running", "started": "2026-12-11T08:00:00Z", "steps": 4,
                    "now": "Grep auth",
                }],
            })
        );
        assert_eq!(serde_json::from_value::<CrewAgents>(said).unwrap(), agents);
    }
}
