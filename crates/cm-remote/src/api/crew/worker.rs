//! The accounts and agents that do the work, as they are now, and what a card of one may choose.

use cm_chat_proto::{EngineId, InstanceId, Timestamp};
use serde::{Deserialize, Serialize};

use super::words::{
    CrewProblem, CrewQuotaSource, CrewQuotaWindow, CrewWorkerKind, CrewWorkerState,
};
use crate::api::lenient::or_unknown;

/// One worker: an account's Claude, an account's Codex, or an agent on the computer by its id
/// there. On the wire `{"account": "<uuid>"}`, `{"codex": "<uuid>"}` or `{"agent": "a7k2"}`. An
/// account with both is two workers, each with tasks and usage of its own.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CrewWorkerRef {
    /// The account's Claude.
    Account(InstanceId),
    /// `codex`: the account's Codex. Any other phone reads it as `Unknown`.
    Codex(InstanceId),
    Agent(String),
    /// A kind a newer computer added.
    #[default]
    Unknown,
}

/// A worker and its name as it is now.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewWorkerName {
    #[serde(default, deserialize_with = "or_unknown")]
    pub worker: CrewWorkerRef,
    #[serde(default)]
    pub name: String,
}

/// An account or agent as it is now, whatever cards it has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewWorker {
    #[serde(default, deserialize_with = "or_unknown")]
    pub worker: CrewWorkerRef,
    #[serde(default)]
    pub name: String,
    #[serde(default, deserialize_with = "or_unknown")]
    pub kind: CrewWorkerKind,
    #[serde(flatten)]
    pub standing: CrewStanding,
    /// Ids of its tasks running now, in every project.
    #[serde(default)]
    pub running: Vec<String>,
    /// Goals it leads now.
    #[serde(default)]
    pub leading: Vec<String>,
    /// It reads messages while it works; otherwise they wait for its turn to end.
    #[serde(default)]
    pub is_live: bool,
    /// An account whose 桌面版 engine is another sign-in than Claude Code's own: how that one
    /// stands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop: Option<CrewStanding>,
    /// An account: which sign-in it works with itself, as [`CrewChoices::engine`]: what a card
    /// that names none follows. `desktop` has how that one stands where it is another than
    /// Claude Code's own. Absent where the account was never read, and of an agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<EngineId>,
    /// `crew3`: an agent whose model families each have their own usage: the families at their
    /// limit while the agent as a whole works on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub family_rests: Vec<CrewFamilyRest>,
}

/// One model family of an agent at its limit.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewFamilyRest {
    /// As its usage names it (`Claude/GPT`): untrusted words, on one line.
    #[serde(default)]
    pub family: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Timestamp>,
}

/// How one sign-in of a worker stands.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewStanding {
    #[serde(default, deserialize_with = "or_unknown")]
    pub state: CrewWorkerState,
    /// When `resting` ends, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Timestamp>,
    /// With `unavailable`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<CrewProblem>,
    /// What the problem said, in plain words, without paths or addresses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub windows: Vec<CrewQuota>,
    /// `crew2`: nearly full, it starts nothing new until its window resets or the person says
    /// to start anyway (`crew.endRest`, 「仍要開始」).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub holds_new_starts: bool,
}

/// What a worker last said about one of its usage windows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewQuota {
    #[serde(default, deserialize_with = "or_unknown")]
    pub window: CrewQuotaWindow,
    /// The window's length, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minutes: Option<u32>,
    /// What it covers when it is not all of the usage: a model or model family.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<CrewQuotaSource>,
    /// Share used, 0–100; absent when only "reached" or "not reached" was said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_percent: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<Timestamp>,
    #[serde(default)]
    pub is_limited: bool,
    /// Read long ago, and its source failed to read again since.
    #[serde(default)]
    pub is_stale: bool,
    pub observed_at: Timestamp,
    /// `crew3`: when it runs out at the rate its recent readings rise, if before it resets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runs_out_at: Option<Timestamp>,
}

/// `crew.memberChoices`: what a card of `worker` may choose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewChoicesQuery {
    #[serde(deserialize_with = "super::strict::worker")]
    pub worker: CrewWorkerRef,
}

/// What a card may choose. Nothing chosen is always offered too: the worker's own default.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewChoices {
    #[serde(default)]
    pub models: Vec<CrewModelChoice>,
    /// The model used when a card names none, when known: one of `models`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
    /// The agent could not be asked what it offers just now.
    #[serde(default)]
    pub is_unreadable: bool,
    /// An account with two sign-ins: each, for a card that does not follow the account's own
    /// choice. Empty when there is nothing to choose.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub engines: Vec<CrewEngineChoice>,
    /// Which sign-in the account itself works with: what a card that names none follows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<EngineId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewModelChoice {
    pub id: String,
    #[serde(default)]
    pub label: String,
    /// Efforts it takes, lowest first; empty when it takes none.
    #[serde(default)]
    pub efforts: Vec<String>,
    /// Speeds it lists besides the standard one; only Codex's models list any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tiers: Vec<CrewTierChoice>,
}

/// The tier that asks for the standard speed whatever the agent is set to.
pub const CREW_STANDARD_TIER: &str = "default";

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewTierChoice {
    pub id: String,
    /// The agent's own name for it: `Fast`.
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewEngineChoice {
    #[serde(default, deserialize_with = "or_unknown")]
    pub engine: EngineId,
    /// It can be worked with now; otherwise `problem` says why, when known.
    #[serde(default)]
    pub is_ready: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<CrewProblem>,
}

/// `crew.endRest`: try a resting worker again now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EndCrewRest {
    #[serde(deserialize_with = "super::strict::worker")]
    pub worker: CrewWorkerRef,
}

/// `crew.hostUsage`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GetCrewHostUsage {}

/// What the computer has for agents' runs and accounts' Linux right now. Cheap enough to ask
/// every 2 seconds while it is on screen; nothing is sampled otherwise.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewHostUsage {
    /// The computer's memory, in bytes.
    pub memory_total: u64,
    /// What it can hand out now without compressing or paging anything out, in bytes.
    pub memory_available: u64,
    /// What the scheduler keeps for the computer and the person, in bytes.
    #[serde(default)]
    pub memory_reserve: u64,
    /// Share of all processors that were busy, 0–100; absent when it could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_percent: Option<u8>,
    /// Runs of agents on the computer going on now.
    #[serde(default)]
    pub agents_running: u32,
    #[serde(default)]
    pub tasks_waiting_for_memory: u32,
    pub observed_at: Timestamp,
}
