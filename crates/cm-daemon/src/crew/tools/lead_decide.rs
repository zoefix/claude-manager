//! The lead's `answer` beyond one question: several commands decided at once, and a command
//! left to the person with the lead's advice (`docs/crew.md`〈指令核准〉).

use cm_proto::{ApiError, CrewAdvice, CrewQuestion, CrewQuestionKind};
use serde_json::{Value, json};

use super::lead::Lead;
use super::lead_answers as answers;
use super::lead_args::{Answer, Decision};
use crate::crew::directory::validate::{self, invalid};

/// Commands one call decides at most.
const MAX_DECISIONS: usize = 20;
/// The most of the lead's note to the person on a command it passes on.
const MAX_ADVICE_BYTES: usize = 4 * 1024;

impl Lead<'_> {
    pub(super) async fn answer_any(&self, mut answer: Answer) -> Result<Value, ApiError> {
        if let Some(rule) = answer.rule.take() {
            return self.answer_rule(&answer, &rule).await;
        }
        match answer.decisions.take() {
            Some(decisions) => self.decide_many(&answer, decisions).await,
            None => self.answer(answer).await,
        }
    }

    /// Each decision as it would be alone; one that fails stops no other.
    async fn decide_many(
        &self,
        answer: &Answer,
        decisions: Vec<Decision>,
    ) -> Result<Value, ApiError> {
        let is_alone = answer.task.is_none()
            && answer.answer.is_none()
            && answer.approve.is_none()
            && answer.question.is_none()
            && !answer.always
            && !answer.to_person;
        if !is_alone {
            return Err(invalid(
                "decisions",
                "alone",
                "decisions goes alone: each one names its task and question",
            ));
        }
        if decisions.is_empty() || decisions.len() > MAX_DECISIONS {
            return Err(invalid(
                "decisions",
                "count",
                format!("1 to {MAX_DECISIONS} decisions"),
            ));
        }
        let mut results = Vec::with_capacity(decisions.len());
        for decision in decisions {
            let task = crate::team::stream::clean(&decision.task, 20);
            let question = crate::team::stream::clean(&decision.question, 20);
            let row = match self.decide(decision).await {
                Ok((title, result)) => json!({
                    "task": {"id": task, "title": title},
                    "question": question,
                    "result": result,
                }),
                Err(error) => json!({
                    "task": {"id": task},
                    "question": question,
                    "result": "refused",
                    "reason": error.message,
                }),
            };
            results.push(row);
        }
        Ok(json!({"results": results, "next": answers::WAIT}))
    }

    /// The task's title and what became of the command.
    async fn decide(&self, decision: Decision) -> Result<(Value, &'static str), ApiError> {
        let view = self.own(&decision.task).await?;
        let is_command = view
            .question
            .as_ref()
            .is_none_or(|open| open.kind == Some(CrewQuestionKind::Command));
        if !is_command {
            return Err(invalid(
                "question",
                "not_a_command",
                "it asks a question, not to run a command: answer it alone",
            ));
        }
        let result = match (decision.to_person, decision.approve) {
            (true, _) => "passed_on",
            (false, true) => "approved",
            (false, false) => "denied",
        };
        let answer = Answer {
            task: Some(decision.task),
            answer: decision.answer,
            approve: Some(decision.approve),
            question: Some(decision.question),
            always: decision.always,
            to_person: decision.to_person,
            decisions: None,
            rule: None,
        };
        let said = self.answer(answer).await?;
        if said["answered"] == json!(false) {
            let why = said["why"].as_str().unwrap_or("nothing was decided");
            return Err(ApiError::invalid_request(why.to_owned()));
        }
        Ok((said["task"]["title"].clone(), result))
    }

    /// The person decides the command too, with the lead's advice; the lead may still deny it.
    pub(super) async fn pass_to_person(
        &self,
        task: &str,
        answer: &Answer,
        question: &CrewQuestion,
    ) -> Result<Value, ApiError> {
        if question.kind != Some(CrewQuestionKind::Command) {
            return Err(invalid(
                "to_person",
                "not_a_command",
                "only a command goes to the person this way: answer the question, or ask them \
                 with ask_user",
            ));
        }
        let approve = answer.approve.ok_or_else(|| {
            invalid(
                "approve",
                "empty",
                "with to_person, approve is your advice: true or false",
            )
        })?;
        if answer.always {
            return Err(invalid(
                "always",
                "to_person",
                "always goes with your own approval, not with to_person",
            ));
        }
        // Advising approval is as good as approving: the command read is the one asked now.
        let is_other = match &answer.question {
            Some(read) => !self.crew.counts_for(task, read, &question.id),
            None => approve,
        };
        if is_other {
            return Err(invalid(
                "question",
                "unread",
                answers::unread_command(question),
            ));
        }
        let note = answer
            .answer
            .as_deref()
            .map(|note| validate::text("answer", note, MAX_ADVICE_BYTES))
            .transpose()?
            .filter(|note| !note.is_empty());
        let _begun = self.call.begin().await?;
        let advice = CrewAdvice { approve, note };
        if !self.crew.pass_on(task, &question.id, Some(advice)).await {
            let view = self.own(task).await?;
            return Ok(json!({
                "task": answers::row(&view),
                "answered": false,
                "why": "it asks nothing now (answered, or it went on): nothing was passed on",
                "next": "Read the task's state.",
            }));
        }
        let view = self.crew.task_view(task).await?;
        Ok(json!({
            "task": answers::row(&view),
            "passed_on": true,
            "next": "The person decides it now and sees your advice; you may still deny it. Go on, or end your turn.",
        }))
    }
}
