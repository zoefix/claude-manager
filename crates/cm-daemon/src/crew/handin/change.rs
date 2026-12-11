//! What the person (`crew.handIn`) and the lead (`update`) do about a hand-in: take it back, say
//! how it went when no command does, let what depends on it start, or have the status command
//! asked now.

use std::sync::Arc;

use cm_proto::{
    ApiError, ChangeCrewHandIn, CrewEventKind, CrewHandIn, CrewHandInState, CrewHandInStep,
    CrewTask, CrewTaskState, MAX_CREW_HAND_IN_REASON_CHARS, TeamActor,
};
use tokio::time::Instant;

use super::back::Rejecter;
use super::is_pending;
use super::settle::Settled;
use crate::crew::Crew;
use crate::crew::actions::By;
use crate::crew::board::Task;
use crate::crew::directory::validate::invalid;
use crate::crew::git::is_object_id;

const WITHDRAWN: &str = "withdrawn from the project's queue";

fn no_hand_in() -> ApiError {
    ApiError::invalid_request("the task has no hand-in to change")
        .with_param("reason", "no_hand_in")
}

fn not_now(why: impl Into<String>) -> ApiError {
    ApiError::invalid_request(why).with_param("reason", "not_now")
}

fn too_soon() -> ApiError {
    ApiError::invalid_request("it was looked at a moment ago; try again in a few seconds")
        .with_param("reason", "too_soon")
}

fn checked_reason(reason: Option<String>) -> Result<Option<String>, ApiError> {
    let reason = reason.filter(|reason| !reason.trim().is_empty());
    if reason
        .as_ref()
        .is_some_and(|reason| reason.chars().count() > MAX_CREW_HAND_IN_REASON_CHARS)
    {
        return Err(invalid("reason", "too_long", "give a shorter reason"));
    }
    Ok(reason)
}

fn checked_commit(commit: Option<String>) -> Result<Option<String>, ApiError> {
    let commit = commit
        .map(|commit| commit.trim().to_owned())
        .filter(|commit| !commit.is_empty());
    if commit.as_ref().is_some_and(|commit| !is_object_id(commit)) {
        return Err(invalid(
            "commit",
            "invalid",
            "give the commit id, at least 7 hex digits",
        ));
    }
    Ok(commit)
}

impl Crew {
    pub(in crate::crew) async fn change_hand_in(
        self: &Arc<Self>,
        params: ChangeCrewHandIn,
        by: TeamActor,
    ) -> Result<CrewTask, ApiError> {
        let crew = Arc::clone(self);
        // A turn that is stopped, or a connection that closes, cuts no git short.
        self.finish(async move { crew.change_hand_in_now(params, by).await })
            .await
            .unwrap_or_else(|| {
                Err(ApiError::internal(
                    "it failed inside Claude Manager; look how the task stands before trying again",
                ))
            })
    }

    async fn change_hand_in_now(
        self: &Arc<Self>,
        params: ChangeCrewHandIn,
        by: TeamActor,
    ) -> Result<CrewTask, ApiError> {
        let ChangeCrewHandIn {
            task: id,
            step,
            reason,
            commit,
        } = params;
        let (reason, commit) = (checked_reason(reason)?, checked_commit(commit)?);
        // While it is taken in, say so at once rather than wait for that.
        self.not_closing(&id)?;
        let changing = self.hand_ins.changing(&id).await;
        let (task, hand_in) = self.handed_in_task(&id).await?;
        self.not_closing(&id)?;
        if step != CrewHandInStep::Withdraw && !is_pending(&task) {
            return Err(no_hand_in());
        }
        if step == CrewHandInStep::Check {
            self.may_check(&id, &hand_in)?;
            // The status command takes this turn itself once it answers.
            drop(changing);
            self.check_hand_in(&id).await;
            return self.task_view(&id).await;
        }
        let is_mark = matches!(
            step,
            CrewHandInStep::MarkMerged | CrewHandInStep::MarkRejected
        );
        if is_mark && by == TeamActor::Lead && !hand_in.by_hand {
            return Err(not_now(
                "the project's status command says how it stands; withdraw it to take it back",
            ));
        }
        let who = match by {
            TeamActor::Lead => By::Lead,
            TeamActor::User => By::You,
        };
        match step {
            CrewHandInStep::Withdraw => self.withdraw_hand_in(&id, who).await,
            CrewHandInStep::MarkMerged => self.mark_merged(&id, hand_in, commit, who).await?,
            CrewHandInStep::MarkRejected => {
                let by = match who {
                    By::Lead => Rejecter::Pilot,
                    By::You | By::YouQuietly => Rejecter::Person,
                };
                self.reject_hand_in(&id, hand_in.at, reason.as_deref(), by)
                    .await;
            }
            CrewHandInStep::DontWait => {
                self.change_pending(&id, hand_in.at, |found| found.is_released = true)
                    .await;
                self.kick();
            }
            // Looked at above.
            CrewHandInStep::Check => {}
        }
        self.task_view(&id).await
    }

    /// Whether the status command may be asked about the hand-in now; it is noted when it may.
    fn may_check(&self, id: &str, hand_in: &CrewHandIn) -> Result<(), ApiError> {
        match hand_in.state {
            CrewHandInState::Sending => {
                return Err(not_now(
                    "its hand-in command still runs; how it stands is looked at once that ends",
                ));
            }
            CrewHandInState::Queued | CrewHandInState::Verifying => {
                let has_status = self
                    .hand_in_commands(id)
                    .is_some_and(|commands| commands.status.is_some());
                if !has_status {
                    return Err(not_now(
                        "the project has no status command: once you know how it went, mark it merged or rejected",
                    ));
                }
            }
            // Taking the merge in is tried again.
            _ => {}
        }
        if !self.hand_ins.may_check(id, Instant::now()) {
            return Err(too_soon());
        }
        Ok(())
    }

    /// The task and its hand-in, when it has one that is not withdrawn.
    async fn handed_in_task(&self, id: &str) -> Result<(Task, CrewHandIn), ApiError> {
        let Some(task) = self.state().tasks.get(id).cloned() else {
            self.closed_task(id).await?;
            return Err(no_hand_in());
        };
        match task.hand_in.clone() {
            Some(hand_in)
                if hand_in.state != CrewHandInState::Withdrawn
                    && task.state != CrewTaskState::Closed =>
            {
                Ok((task, hand_in))
            }
            _ => Err(no_hand_in()),
        }
    }

    async fn withdraw_hand_in(&self, id: &str, by: By) {
        self.hand_ins.stop(id);
        self.edit(id, |task| {
            if let Some(hand_in) = &mut task.hand_in {
                hand_in.state = CrewHandInState::Withdrawn;
                hand_in.position = None;
                hand_in.reason = None;
                hand_in.is_released = false;
            }
        });
        self.keep(id).await;
        self.publish_dependents(id);
        self.note(
            id,
            CrewEventKind::Returned,
            Some(by.speaker()),
            Some(WITHDRAWN.to_owned()),
        )
        .await;
        if by != By::Lead {
            self.tell_hand_in_note(id, None).await;
        }
        self.kick();
    }

    /// Takes the merge in at once; when it cannot be, the hand-in stays as it was.
    async fn mark_merged(
        self: &Arc<Self>,
        id: &str,
        before: CrewHandIn,
        commit: Option<String>,
        by: By,
    ) -> Result<(), ApiError> {
        let at = before.at;
        let commit = commit
            .or_else(|| before.merged_commit.clone())
            .or_else(|| before.commit.clone());
        self.change_pending(id, at, |hand_in| {
            hand_in.state = CrewHandInState::Merged;
            hand_in.merged_commit = commit;
            hand_in.position = None;
            hand_in.reason = None;
        })
        .await;
        self.hand_ins.handed(id, by);
        let Settled::Waits(why) = self.settle_merged(id, by != By::Lead).await else {
            return Ok(());
        };
        self.edit(id, |task| {
            if task.hand_in.as_ref().is_some_and(|found| found.at == at) {
                task.hand_in = Some(before);
            }
        });
        self.keep(id).await;
        self.publish_dependents(id);
        Err(not_now(why))
    }
}
