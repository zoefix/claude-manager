//! A goal's rules from proposal to end: 駕駛員 proposes one, only the person confirms or declines
//! it and may revoke it any time (what they approved: `hits`).

use std::path::PathBuf;

use cm_proto::{
    ApiError, CrewGoal, CrewRule, CrewRuleDecision, CrewRuleHit, CrewRuleHitsQuery, CrewRuleKind,
    CrewRuleState, DecideCrewRule, MAX_CREW_RULES,
};
use cm_store::CrewRuleRecord;
use jiff::Timestamp;

use super::{rules, written};
use crate::crew::Crew;
use crate::crew::board::record::word;
use crate::crew::directory::read_folders;
use crate::crew::directory::validate::{self, invalid};
use crate::crew::goals::goal_not_found;
use crate::crew::news::News;

/// Longest reason 駕駛員 gives for a rule, in characters.
const MAX_REASON_CHARS: usize = 400;
/// The commands a goal's rules approved that 駕駛員's list of them shows.
const LISTED_HITS: u32 = 10;

fn state_of(word: &str) -> Option<CrewRuleState> {
    match word {
        "proposed" => Some(CrewRuleState::Proposed),
        "active" => Some(CrewRuleState::Active),
        "declined" => Some(CrewRuleState::Declined),
        "revoked" => Some(CrewRuleState::Revoked),
        _ => None,
    }
}

fn rule_of(record: CrewRuleRecord) -> Option<CrewRule> {
    Some(CrewRule {
        kind: rules::kind_of(&record.kind)?,
        state: state_of(&record.state)?,
        id: record.id,
        goal: record.goal,
        value: record.value,
        reason: record.reason,
        proposed_at: record.proposed_at,
        decided_at: record.decided_at,
        hits: record.hits,
        hit_at: record.hit_at,
    })
}

fn record_of(rule: &CrewRule) -> CrewRuleRecord {
    CrewRuleRecord {
        id: rule.id.clone(),
        goal: rule.goal.clone(),
        kind: rules::word(rule.kind).to_owned(),
        value: rule.value.clone(),
        reason: rule.reason.clone(),
        state: word(&rule.state),
        proposed_at: rule.proposed_at,
        decided_at: rule.decided_at,
        hits: rule.hits,
        hit_at: rule.hit_at,
    }
}

/// Where a rule is in its life, and where a decision takes it.
fn moved(state: CrewRuleState, decision: CrewRuleDecision) -> Option<CrewRuleState> {
    match (state, decision) {
        (CrewRuleState::Proposed, CrewRuleDecision::Confirm) => Some(CrewRuleState::Active),
        (CrewRuleState::Proposed, CrewRuleDecision::Decline) => Some(CrewRuleState::Declined),
        (CrewRuleState::Active, CrewRuleDecision::Revoke) => Some(CrewRuleState::Revoked),
        _ => None,
    }
}

impl Crew {
    /// Puts back the goals' rules that are proposed or active.
    pub(in crate::crew) async fn recall_rules(&self) -> Result<(), ApiError> {
        let kept = self.store.call(|store| store.open_crew_rules()).await?;
        let mut state = self.state();
        for rule in kept.into_iter().filter_map(rule_of) {
            if let Some(goal) = state.goals.get_mut(&rule.goal) {
                goal.rules.push(rule);
            }
        }
        Ok(())
    }

    /// 駕駛員 proposes a rule for its goal: `exact:`, `prefix:`, `read:` or `tool:`, then its
    /// value, and why. It waits for the person, who alone makes it active.
    pub(in crate::crew) async fn propose_rule(
        &self,
        goal: &str,
        text: &str,
        reason: Option<&str>,
    ) -> Result<CrewRule, ApiError> {
        let (kind, value) = rules::parse(text)?;
        let reason = reason
            .map(|reason| validate::text("answer", reason, MAX_REASON_CHARS * 4))
            .transpose()?
            .filter(|reason| !reason.is_empty());
        if reason
            .as_ref()
            .is_some_and(|reason| reason.chars().count() > MAX_REASON_CHARS)
        {
            return Err(invalid(
                "answer",
                "too_long",
                format!("the reason is at most {MAX_REASON_CHARS} characters"),
            ));
        }
        let value = self.checked_value(goal, kind, value).await?;
        let rule = {
            let state = self.state();
            let found = state.goals.get(goal).ok_or_else(|| goal_not_found(goal))?;
            if let Some(same) = found
                .rules
                .iter()
                .find(|rule| rule.kind == kind && rule.value == value)
            {
                return Err(invalid(
                    "rule",
                    "exists",
                    format!("the goal has this rule already: {}", same.id),
                ));
            }
            if found.rules.len() >= MAX_CREW_RULES {
                return Err(invalid(
                    "rule",
                    "too_many",
                    format!(
                        "a goal has at most {MAX_CREW_RULES} rules proposed or active; the person \
                         may revoke some"
                    ),
                ));
            }
            CrewRule {
                id: crate::team::live::token("r"),
                goal: goal.to_owned(),
                kind,
                value,
                reason,
                state: CrewRuleState::Proposed,
                proposed_at: Timestamp::now(),
                decided_at: None,
                hits: 0,
                hit_at: None,
            }
        };
        let record = record_of(&rule);
        self.store
            .call(move |store| store.add_crew_rule(&record))
            .await?;
        if let Some(found) = self.state().goals.get_mut(goal) {
            found.rules.push(rule.clone());
        }
        self.publish_goal(goal);
        Ok(rule)
    }

    /// A rule's value as it is kept, checked for its kind.
    async fn checked_value(
        &self,
        goal: &str,
        kind: CrewRuleKind,
        value: &str,
    ) -> Result<String, ApiError> {
        match kind {
            CrewRuleKind::Exact | CrewRuleKind::Prefix => {
                let command = rules::checked_command(kind, value)?;
                validate::no_secret("rule", &command)?;
                Ok(command)
            }
            CrewRuleKind::Read => {
                let project = self.goal_folders(goal, false)?;
                let shared = self.store.call(|store| store.list_folders()).await?;
                let value = value.to_owned();
                let found = tokio::task::spawn_blocking(move || {
                    read_folders::resolved("rule", &value, &project, &shared)
                })
                .await
                .map_err(|_| ApiError::internal("could not check the folder"))??;
                Ok(found.display().to_string())
            }
            CrewRuleKind::Tool => {
                let own: Vec<PathBuf> = self
                    .goal_folders(goal, true)?
                    .into_iter()
                    .map(PathBuf::from)
                    .collect();
                let value = value.to_owned();
                tokio::task::spawn_blocking(move || rules::checked_tool(&value, &own))
                    .await
                    .map_err(|_| ApiError::internal("could not check the program"))?
            }
        }
    }

    /// The project's folders; with `own`, the goal's and its open tasks' worktrees too.
    fn goal_folders(&self, goal: &str, own: bool) -> Result<Vec<String>, ApiError> {
        let state = self.state();
        let found = state.goals.get(goal).ok_or_else(|| goal_not_found(goal))?;
        let mut folders: Vec<String> = state
            .project(&found.project)
            .map(|project| project.view.folders.clone())
            .unwrap_or_default();
        if own {
            folders.extend(found.worktree.clone());
            folders.push(found.folder.clone());
            folders.extend(
                state
                    .tasks
                    .values()
                    .filter(|task| task.goal == goal)
                    .filter_map(|task| task.worktree.clone()),
            );
        }
        Ok(folders)
    }

    /// The goal's rules that are proposed or active, and what they approved last.
    pub(in crate::crew) async fn listed_rules(
        &self,
        goal: &str,
    ) -> Result<(Vec<CrewRule>, Vec<CrewRuleHit>), ApiError> {
        let rules = {
            let state = self.state();
            let found = state.goals.get(goal).ok_or_else(|| goal_not_found(goal))?;
            found.rules.clone()
        };
        let hits = self
            .rule_hits(CrewRuleHitsQuery {
                goal: goal.to_owned(),
                rule: None,
                limit: Some(LISTED_HITS),
            })
            .await?;
        Ok((rules, hits))
    }

    /// `crew.decideRule`: the person confirms or declines a proposed rule, or revokes an
    /// active one. 駕駛員 is told.
    pub(in crate::crew) async fn decide_rule(
        &self,
        params: DecideCrewRule,
    ) -> Result<CrewGoal, ApiError> {
        let rule = {
            let state = self.state();
            let goal = state
                .goals
                .get(&params.goal)
                .ok_or_else(|| goal_not_found(&params.goal))?;
            goal.rules
                .iter()
                .find(|rule| rule.id == params.rule)
                .cloned()
                .ok_or_else(|| ApiError::not_found("rule", &params.rule))?
        };
        let to = moved(rule.state, params.decision).ok_or_else(|| {
            invalid(
                "decision",
                "not_now",
                "only a proposed rule is confirmed or declined, and only an active one revoked",
            )
        })?;
        let now = Timestamp::now();
        let (id, from, into) = (rule.id.clone(), word(&rule.state), word(&to));
        let moved = self
            .store
            .call(move |store| store.decide_crew_rule(&id, &from, &into, now))
            .await?;
        if !moved {
            return Err(invalid(
                "rule",
                "changed",
                "the rule changed meanwhile: look at it again",
            ));
        }
        if let Some(goal) = self.state().goals.get_mut(&params.goal) {
            match to {
                CrewRuleState::Active => {
                    for kept in goal.rules.iter_mut().filter(|kept| kept.id == rule.id) {
                        kept.state = to;
                        kept.decided_at = Some(now);
                    }
                }
                _ => goal.rules.retain(|kept| kept.id != rule.id),
            }
        }
        let news = News::RuleDecided {
            rule: rule.id.clone(),
            written: written(&rule),
            state: to,
        };
        self.tell(&params.goal, news, false).await;
        self.publish_goal(&params.goal);
        self.goal_view(&params.goal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_person_moves_a_rule_where_it_may_go() {
        use CrewRuleDecision::{Confirm, Decline, Revoke};
        use CrewRuleState::{Active, Declined, Proposed, Revoked};
        assert_eq!(moved(Proposed, Confirm), Some(Active));
        assert_eq!(moved(Proposed, Decline), Some(Declined));
        assert_eq!(moved(Active, Revoke), Some(Revoked));
        for (state, decision) in [
            (Proposed, Revoke),
            (Active, Confirm),
            (Active, Decline),
            (Declined, Confirm),
            (Revoked, Confirm),
        ] {
            assert_eq!(moved(state, decision), None, "{state:?} {decision:?}");
        }
    }
}
