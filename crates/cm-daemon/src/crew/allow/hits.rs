//! What a goal's rules approved: each command one approves is approved at once, kept with the
//! goal's decisions and counted on the rule, where 駕駛員 and the person both read it.

use cm_proto::{
    ApiError, CrewEventKind, CrewRule, CrewRuleHit, CrewRuleHitsQuery, CrewSpeaker,
    MAX_CREW_RULE_HITS,
};
use cm_store::CrewAskRecord;
use jiff::Timestamp;
use serde_json::json;

use super::written;
use crate::crew::Crew;
use crate::crew::asks::Kept;
use crate::crew::asks::notice;
use crate::crew::directory::validate::invalid;
use crate::crew::goals::goal_not_found;

fn hit_of(record: CrewAskRecord) -> Option<CrewRuleHit> {
    let body: serde_json::Value = serde_json::from_str(&record.body).ok()?;
    Some(CrewRuleHit {
        rule: body.get("rule")?.as_str()?.to_owned(),
        task: record.task?,
        command: body.get("command")?.as_str()?.to_owned(),
        at: record.created_at,
    })
}

impl Crew {
    /// `crew.ruleHits`: the commands the goal's rules approved, newest first.
    pub(in crate::crew) async fn rule_hits(
        &self,
        query: CrewRuleHitsQuery,
    ) -> Result<Vec<CrewRuleHit>, ApiError> {
        if !self.state().goals.contains_key(&query.goal) {
            return Err(goal_not_found(&query.goal));
        }
        let limit = query.limit.unwrap_or(50);
        if !(1..=MAX_CREW_RULE_HITS).contains(&limit) {
            return Err(invalid(
                "limit",
                "invalid",
                format!("limit is 1 to {MAX_CREW_RULE_HITS}"),
            ));
        }
        let kept = self
            .store
            .call(move |store| store.crew_rule_hits(&query.goal, query.rule.as_deref(), limit))
            .await?;
        Ok(kept.into_iter().filter_map(hit_of).collect())
    }

    /// A rule the person confirmed covers what task `id` asks to run: approved at once, as its
    /// history and the record of decisions say, and counted as one of the rule's.
    pub(in crate::crew) async fn approved_by_rule(
        &self,
        id: &str,
        command: &str,
        rule: &CrewRule,
    ) -> Result<String, ApiError> {
        let goal = self
            .edit(id, |task| task.goal.clone())
            .ok_or_else(|| crate::crew::persist::task_not_found(id))?;
        let shown = written(rule);
        let words = format!("{command}\n(approved by rule {}: {shown})", rule.id);
        self.note(
            id,
            CrewEventKind::Approved,
            Some(CrewSpeaker::You),
            Some(words),
        )
        .await;
        let now = Timestamp::now();
        let kept = Kept {
            goal: goal.clone(),
            task: id.to_owned(),
            asked_at: now,
            by: "user",
            is_approved: true,
        };
        self.keep_decision(kept, json!({"command": command, "rule": rule.id}))
            .await;
        let rule_id = rule.id.clone();
        let counted = self
            .store
            .call(move |store| store.count_crew_rule_hit(&rule_id, now))
            .await;
        match counted {
            Ok(true) => {
                if let Some(found) = self.state().goals.get_mut(&goal) {
                    for kept in found.rules.iter_mut().filter(|kept| kept.id == rule.id) {
                        kept.hits = kept.hits.saturating_add(1);
                        kept.hit_at = Some(now);
                    }
                }
                self.publish_goal(&goal);
            }
            Ok(false) => {}
            Err(error) => tracing::warn!(code = %error.code, "could not count a rule's approval"),
        }
        Ok(notice::approved_by_rule(command, &rule.id, &shown))
    }
}
