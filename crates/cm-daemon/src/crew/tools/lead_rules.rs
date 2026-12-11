//! The lead's `answer` with `rule` (`docs/crew.md`〈指令核准〉): it proposes a rule for its goal,
//! which only the person makes active, or lists the goal's rules and what they approved last.

use cm_proto::{ApiError, CrewRule};
use serde_json::{Value, json};

use super::lead::Lead;
use super::lead_args::Answer;
use crate::crew::directory::validate::invalid;

fn listed(rule: &CrewRule) -> Value {
    json!({
        "id": rule.id,
        "kind": rule.kind,
        "value": rule.value,
        "state": rule.state,
        "hits": rule.hits,
        "hitAt": rule.hit_at,
        "reason": rule.reason,
    })
}

impl Lead<'_> {
    pub(super) async fn answer_rule(&self, answer: &Answer, rule: &str) -> Result<Value, ApiError> {
        let is_alone = answer.task.is_none()
            && answer.approve.is_none()
            && answer.question.is_none()
            && !answer.always
            && !answer.to_person
            && answer.decisions.is_none();
        if !is_alone {
            return Err(invalid(
                "rule",
                "alone",
                "rule goes alone, with answer saying why",
            ));
        }
        if rule.trim().is_empty() {
            let (rules, hits) = self.crew.listed_rules(self.goal).await?;
            return Ok(json!({
                "rules": rules.iter().map(listed).collect::<Vec<_>>(),
                "hits": hits,
            }));
        }
        let _begun = self.call.begin().await?;
        let proposed = self
            .crew
            .propose_rule(self.goal, rule, answer.answer.as_deref())
            .await?;
        Ok(json!({
            "proposed": {
                "id": proposed.id,
                "kind": proposed.kind,
                "value": proposed.value,
                "state": proposed.state,
            },
            "next": "It waits for the person, who alone makes it active; you are told when they \
                decide. Go on meanwhile.",
        }))
    }
}
