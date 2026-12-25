//! Who works on tasks, and what holds them back. See `docs/crew.md`.

use cm_model::InstanceId;
use serde::{Deserialize, Serialize};

use crate::teams::TeamMemberRef;

/// A kind of worker a task may go to. Which of an account's two it is, `worker` says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamWorkerKind {
    /// A Claude Manager account: Claude Code in its Linux, or OpenAI's Codex there.
    Account,
    /// This computer's own Codex.
    Codex,
    ClaudeCode,
    Gemini,
    Antigravity,
    Custom,
    /// Any agent CLI from the catalog (`HostAgentKind::Cli`).
    Cli,
}

/// Why an account has no room for one more session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeamRestReason {
    /// Its conversations hold so many MCP connections that one more Claude Code session might
    /// not get its tools.
    ConnectionsFull,
    /// Its Linux has too little memory available for one more Claude Code session.
    MemoryLow,
}

/// Parameters of `crew.endRest`: an account's Claude, an account's Codex or an agent on this
/// computer, one of the three.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EndTeamRest {
    /// The account whose Claude it is.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub helper: Option<InstanceId>,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub agent: Option<String>,
    /// The account whose Codex it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub codex: Option<InstanceId>,
}

impl EndTeamRest {
    /// The one it names; `None` for none, several, or one nobody knows.
    pub fn worker(&self) -> Option<TeamMemberRef> {
        match (self.helper, self.codex, &self.agent) {
            (Some(account), None, None) => Some(TeamMemberRef::Account(account)),
            (None, Some(account), None) => Some(TeamMemberRef::Codex(account)),
            (None, None, Some(agent)) => Some(TeamMemberRef::Agent(agent.clone())),
            _ => None,
        }
    }
}

impl From<TeamMemberRef> for EndTeamRest {
    fn from(worker: TeamMemberRef) -> Self {
        let mut named = Self {
            helper: None,
            agent: None,
            codex: None,
        };
        match worker {
            TeamMemberRef::Account(account) => named.helper = Some(account),
            TeamMemberRef::Codex(account) => named.codex = Some(account),
            TeamMemberRef::Agent(agent) => named.agent = Some(agent),
            TeamMemberRef::Unknown => {}
        }
        named
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rest_ends_for_one_worker() {
        let account = InstanceId::generate();
        for (worker, wire) in [
            (
                TeamMemberRef::Account(account),
                serde_json::json!({"helper": account, "agent": null}),
            ),
            (
                TeamMemberRef::Codex(account),
                serde_json::json!({"helper": null, "agent": null, "codex": account}),
            ),
            (
                TeamMemberRef::Agent("a0001".to_owned()),
                serde_json::json!({"helper": null, "agent": "a0001"}),
            ),
        ] {
            let named = EndTeamRest::from(worker.clone());
            assert_eq!(serde_json::to_value(&named).unwrap(), wire);
            let read: EndTeamRest = serde_json::from_value(wire).unwrap();
            assert_eq!(read.worker(), Some(worker));
        }
        for refused in [
            serde_json::json!({}),
            serde_json::json!({"helper": account, "codex": account}),
            serde_json::json!({"codex": account, "agent": "a0001"}),
        ] {
            let read: EndTeamRest = serde_json::from_value(refused).unwrap();
            assert_eq!(read.worker(), None);
        }
        let unknown = EndTeamRest::from(TeamMemberRef::Unknown);
        assert_eq!(unknown.worker(), None);
    }
}
