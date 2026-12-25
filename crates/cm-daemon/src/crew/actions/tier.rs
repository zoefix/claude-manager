//! The speed a task runs at, among those its member's model lists.

use cm_proto::{ApiError, STANDARD_TIER, TeamMemberRef};

use crate::crew::Crew;
use crate::crew::board::Task;
use crate::crew::directory::validate::invalid;

impl Crew {
    /// Refuses a speed the member's model does not list, when its list is known.
    pub(super) async fn offered_tier(
        &self,
        worker: &TeamMemberRef,
        model: Option<&str>,
        tier: Option<&str>,
    ) -> Result<(), ApiError> {
        let Some(tier) = tier.filter(|tier| *tier != STANDARD_TIER) else {
            return Ok(());
        };
        let listed = match worker {
            TeamMemberRef::Account(_) | TeamMemberRef::Codex(_) | TeamMemberRef::Unknown => {
                Some(Vec::new())
            }
            TeamMemberRef::Agent(agent) => self.team.agent_tiers(agent, model).await,
        };
        let Some(listed) = listed else { return Ok(()) };
        if listed.iter().any(|found| found.id == tier) {
            return Ok(());
        }
        let known: Vec<&str> = listed.iter().map(|found| found.id.as_str()).collect();
        Err(invalid(
            "tier",
            "not_listed",
            if known.is_empty() {
                "that member's model has no speeds to choose; leave tier out".to_owned()
            } else {
                format!("that member's model lists: {}, default", known.join(", "))
            },
        ))
    }

    /// The speed a run is given: one the model no longer lists is left to Codex itself.
    pub(in crate::crew) async fn tier_for(&self, task: &Task) -> Option<String> {
        let tier = task.tier.as_deref()?;
        let TeamMemberRef::Agent(agent) = &task.worker else {
            return None;
        };
        let listed = self.team.agent_tiers(agent, task.model.as_deref()).await;
        let is_offered = tier == STANDARD_TIER
            || listed.is_none_or(|listed| listed.iter().any(|found| found.id == tier));
        is_offered.then(|| tier.to_owned())
    }
}
