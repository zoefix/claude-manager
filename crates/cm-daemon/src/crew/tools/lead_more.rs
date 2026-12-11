//! A lead's tools over several tasks at once, and those that watch, ask the person, fork and
//! send a review's comments back.

use cm_proto::{
    ApiError, ChangeCrewHandIn, CrewBatch, CrewBatchAction, CrewBatchOutcome, CrewHandInStep,
    CrewSpeaker, CrewTaskState, ForkCrewTask, MAX_CREW_BATCH, MAX_CREW_HAND_IN_RETURNS,
    SendBackCrewReview, TeamActor,
};
use serde_json::{Value, json};

use super::lead::Lead;
use super::lead_answers as answers;
use super::lead_args::{Fork, HandInStep, Targets, Update};
use crate::crew::actions::{Besides, By};
use crate::crew::asks::AskUserArgs;
use crate::crew::directory::validate::invalid;
use crate::crew::waits::WatchArgs;

/// One task, or several.
pub(super) enum Target {
    One(String),
    Many(Vec<String>),
}

pub(super) fn target(task: Option<String>, tasks: Option<Vec<String>>) -> Result<Target, ApiError> {
    match (task, tasks) {
        (Some(task), None) => Ok(Target::One(task)),
        (None, Some(tasks)) if !tasks.is_empty() && tasks.len() <= MAX_CREW_BATCH => {
            Ok(Target::Many(tasks))
        }
        _ => Err(invalid(
            "task",
            "one_of",
            format!("give task, or tasks with 1 to {MAX_CREW_BATCH} ids"),
        )),
    }
}

impl Lead<'_> {
    /// One action over several of the goal's tasks, each with its own answer.
    pub(super) async fn many(
        &self,
        tasks: Vec<String>,
        params: CrewBatch,
        besides: Besides,
    ) -> Result<Value, ApiError> {
        let mut rows = Vec::with_capacity(tasks.len());
        let mut own = Vec::with_capacity(tasks.len());
        for id in tasks {
            match self.own(&id).await {
                Ok(task) => own.push(task.id),
                Err(error) => rows.push(json!({
                    "id": crate::team::stream::clean(&id, 20),
                    "error": error.message,
                })),
            }
        }
        if !own.is_empty() {
            let _begun = self.call.begin().await?;
            let outcomes = self
                .crew
                .batch_with(
                    CrewBatch {
                        tasks: own,
                        ..params
                    },
                    besides,
                    By::Lead,
                )
                .await?;
            rows.extend(outcomes.into_iter().map(row_of));
        }
        Ok(json!({"results": rows, "next": answers::WAIT}))
    }

    pub(super) async fn stop(&self, targets: Targets) -> Result<Value, ApiError> {
        match target(targets.task, targets.tasks)? {
            Target::Many(tasks) => {
                let besides = Besides::default();
                self.many(tasks, of(CrewBatchAction::Stop), besides).await
            }
            Target::One(task) => {
                self.own(&task).await?;
                let task = self.crew.stop_task_by(&task, By::Lead).await?;
                Ok(json!({
                    "task": answers::row(&task),
                    "next": "Send it a message to go on, move it, merge what it has, or close it.",
                }))
            }
        }
    }

    /// `send` with `from_review`: the review's comments go to the task it reviewed.
    pub(super) async fn send_back(
        &self,
        review: String,
        task: Option<String>,
        note: &str,
    ) -> Result<Value, ApiError> {
        let view = self.own(&review).await?;
        let of = view.review.as_ref().map(|found| found.of.clone());
        if task.is_some() && task != of {
            return Err(invalid(
                "task",
                "not_the_author",
                "that review looked at another task: leave task out",
            ));
        }
        let _begun = self.call.begin().await?;
        let note = note.trim();
        let task = self
            .crew
            .send_back(
                SendBackCrewReview {
                    task: review,
                    comments: Vec::new(),
                    note: (!note.is_empty()).then(|| note.to_owned()),
                },
                CrewSpeaker::Lead,
            )
            .await?;
        let next = if view.state == CrewTaskState::Closed {
            answers::WAIT
        } else {
            "Keep the review open: the author's fix goes back to it by itself. Wait for both."
        };
        Ok(json!({"task": answers::row(&task), "next": next}))
    }

    /// `update` with `hand_in`.
    pub(super) async fn hand_in_step(
        &self,
        update: Update,
        step: HandInStep,
    ) -> Result<Value, ApiError> {
        if update.depends_on.is_some() || update.uses.is_some() || update.first {
            return Err(invalid(
                "hand_in",
                "alone",
                "change the hand-in on its own, without depends_on, uses or first",
            ));
        }
        let _begun = self.call.begin().await?;
        let step = match step {
            HandInStep::Merged => CrewHandInStep::MarkMerged,
            HandInStep::Rejected => CrewHandInStep::MarkRejected,
            HandInStep::Withdraw => CrewHandInStep::Withdraw,
            HandInStep::Release => CrewHandInStep::DontWait,
            HandInStep::Check => CrewHandInStep::Check,
        };
        let task = self
            .crew
            .change_hand_in(
                ChangeCrewHandIn {
                    task: update.task,
                    step,
                    reason: update.reason,
                    commit: update.commit,
                },
                TeamActor::Lead,
            )
            .await?;
        let went_back = matches!(task.state, CrewTaskState::Waiting | CrewTaskState::Working);
        let next = match &task.hand_in {
            Some(hand_in) if step == CrewHandInStep::MarkRejected && !went_back => {
                let why = if hand_in.returned >= MAX_CREW_HAND_IN_RETURNS {
                    "it went back to its member as often as it may"
                } else {
                    "its member cannot take it now"
                };
                format!("It did not go back: {why}. Send it what to fix, move it, or close it.")
            }
            Some(_) if step == CrewHandInStep::MarkRejected => {
                "It went back to its member with your reason: merge it again once it reports."
                    .to_owned()
            }
            _ => answers::WAIT.to_owned(),
        };
        Ok(json!({"task": answers::row(&task), "next": next}))
    }

    pub(super) async fn fork(&self, fork: Fork) -> Result<Value, ApiError> {
        self.own(&fork.task).await?;
        let _begun = self.call.begin().await?;
        let task = self
            .crew
            .fork_task(
                ForkCrewTask {
                    task: fork.task,
                    direction: fork.direction,
                    member: fork.member,
                },
                By::Lead,
            )
            .await?;
        Ok(json!({"task": answers::row(&task), "next": answers::WAIT}))
    }

    pub(super) async fn watch(&self, args: WatchArgs) -> Result<Value, ApiError> {
        let _begun = match args.op.as_deref() {
            Some("list") => None,
            _ => Some(self.call.begin().await?),
        };
        self.crew.watch_tool(self.goal, args).await
    }

    pub(super) async fn ask_user(&self, mut args: AskUserArgs) -> Result<Value, ApiError> {
        if let Some(text) = args.past.take() {
            if !args.is_only_past() {
                return Err(invalid(
                    "past",
                    "alone",
                    "past lists what the person decided before: give it alone",
                ));
            }
            let (decisions, more) = self.crew.past_decisions(self.goal, &text).await?;
            return Ok(answers::decisions(&decisions, more));
        }
        let _begun = self.call.begin().await?;
        self.crew.ask_user(self.goal, args).await
    }

    pub(super) async fn machines(&self) -> Result<Value, ApiError> {
        let project = self.project()?;
        let mut answer = self.crew.machines_tool(&project).await?;
        // The dashboard is the lead's, not the members'.
        if let Some(dashboard) = self.crew.dashboard_tool(&project).await {
            answer["dashboard"] = dashboard;
        }
        Ok(answer)
    }
}

/// A batch of `action`, its tasks and the rest still to fill in.
pub(super) fn of(action: CrewBatchAction) -> CrewBatch {
    CrewBatch {
        tasks: Vec::new(),
        action,
        text: None,
        how: None,
        member: None,
    }
}

fn row_of(outcome: CrewBatchOutcome) -> Value {
    match (outcome.task, outcome.error) {
        (_, Some(error)) => json!({"id": outcome.id, "error": error}),
        (Some(task), None) => answers::row(&task),
        (None, None) => json!({"id": outcome.id, "ok": true}),
    }
}
