//! The `crew.*` methods of fewer approvals (`docs/crew.md`〈指令核准〉): several commands decided
//! at once, the script a command runs, and the goals' rules.

use std::sync::Arc;

use cm_proto::{
    ApiError, ApproveCrewCommands, CrewBatchOutcome, CrewCommandScript, CrewCommandScriptQuery,
    CrewGoal, CrewRuleHit, CrewRuleHitsQuery, DecideCrewRule,
};

use super::super::person;
use super::crew;
use crate::daemon::Daemon;

pub(crate) async fn approve_many(
    daemon: &Arc<Daemon>,
    params: ApproveCrewCommands,
) -> Result<Vec<CrewBatchOutcome>, ApiError> {
    person::approve_many(crew(daemon)?, params).await
}

pub(crate) async fn command_script(
    daemon: &Arc<Daemon>,
    params: CrewCommandScriptQuery,
) -> Result<CrewCommandScript, ApiError> {
    crew(daemon)?.command_script(params).await
}

pub(crate) async fn decide_rule(
    daemon: &Arc<Daemon>,
    params: DecideCrewRule,
) -> Result<CrewGoal, ApiError> {
    crew(daemon)?.decide_rule(params).await
}

pub(crate) async fn rule_hits(
    daemon: &Arc<Daemon>,
    params: CrewRuleHitsQuery,
) -> Result<Vec<CrewRuleHit>, ApiError> {
    crew(daemon)?.rule_hits(params).await
}
