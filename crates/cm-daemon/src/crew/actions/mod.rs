//! What 駕駛員 and the person do with tasks: hand out, stop, move, merge, close.

mod add;
mod batch;
mod claim;
mod close;
mod fan_out;
mod fork;
mod hand_out;
mod links;
mod list;
mod sweep;
mod tier;
mod update;
mod variants;

use std::sync::Arc;

use cm_proto::{
    ApiError, CrewEventKind, CrewSpeaker, CrewStop, CrewStopReason, CrewTask, CrewTaskState,
    MoveCrewTask, TeamActor, TeamMemberRef,
};

pub(super) use self::batch::Besides;
pub(super) use self::claim::Claim;
pub(super) use self::close::Ended;
pub(super) use self::hand_out::{Draft, NewTask, rank_of};
pub(super) use self::list::Query;
pub(super) use self::sweep::Sweeps;
pub(super) use self::update::Change;
use super::Crew;
use super::board::state::{Event, Refused};
use super::directory::member_not_found;
use super::persist::refused;

/// Who does it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum By {
    Lead,
    You,
    /// The person, who stopped the whole goal: 駕駛員 hears of it when it next speaks.
    YouQuietly,
}

impl By {
    pub(super) fn speaker(self) -> CrewSpeaker {
        match self {
            Self::Lead => CrewSpeaker::Lead,
            Self::You | Self::YouQuietly => CrewSpeaker::You,
        }
    }

    pub(super) fn actor(self) -> TeamActor {
        match self {
            Self::Lead => TeamActor::Lead,
            Self::You | Self::YouQuietly => TeamActor::User,
        }
    }
}

impl Crew {
    pub(super) async fn stop_task_by(
        self: &Arc<Self>,
        id: &str,
        by: By,
    ) -> Result<CrewTask, ApiError> {
        self.must_be_open(id).await?;
        let reason = match by {
            By::Lead => CrewStopReason::ByLead,
            By::You | By::YouQuietly => CrewStopReason::ByYou,
        };
        let stop = CrewStop {
            reason,
            detail: None,
            cause: None,
        };
        self.apply_with(id, Event::Stop(stop), |task| task.live.reported = None)
            .await?;
        self.tell_to_end(id);
        self.board_withdraw(id).await;
        self.note(id, CrewEventKind::Stopped, Some(by.speaker()), None)
            .await;
        match by {
            By::Lead => {}
            By::You => self.tell_stopped(id).await,
            By::YouQuietly => self.tell_stopped_quietly(id).await,
        }
        self.kick();
        self.task_view(id).await
    }

    /// The task is one the state holds; a closed one says so.
    async fn must_be_open(&self, id: &str) -> Result<(), ApiError> {
        if self.state().tasks.contains_key(id) {
            return Ok(());
        }
        self.closed_task(id).await?;
        Err(refused(&Refused("the task is closed")))
    }

    /// Another member goes on with the task, from its branch, in a new conversation.
    pub(super) async fn move_task_by(
        self: &Arc<Self>,
        params: &MoveCrewTask,
        tier: Option<String>,
        by: By,
    ) -> Result<CrewTask, ApiError> {
        let tier = super::directory::validate::tier(tier)?;
        self.hold(&params.task).await?;
        let moved = self.give_to(params, tier, by).await;
        if moved.is_err() {
            self.drop_if_closed(&params.task);
        }
        moved
    }

    async fn give_to(
        self: &Arc<Self>,
        params: &MoveCrewTask,
        tier: Option<String>,
        by: By,
    ) -> Result<CrewTask, ApiError> {
        let id = params.task.as_str();
        let (card, was_closed) = {
            let state = self.state();
            let task = state
                .tasks
                .get(id)
                .ok_or_else(|| super::persist::task_not_found(id))?;
            let project = state
                .project(&task.project)
                .ok_or_else(|| super::directory::project_not_found(&task.project))?;
            let card = project
                .member_named(&params.member)
                .ok_or_else(|| member_not_found(&params.member))?;
            if card.is_lead {
                return Err(refused(&Refused(
                    "that member is a pilot; move the task to one that does tasks",
                )));
            }
            // A verification goes to another verifier, never to the author's own card.
            let verified = task.review.as_ref().and_then(|review| {
                let author = state.tasks.get(&review.of)?;
                let verify = author.verification.as_ref()?;
                (verify.review.as_deref() == Some(id)).then_some(author)
            });
            if let Some(author) = verified {
                if !card.is_verifier {
                    return Err(refused(&Refused(
                        "a verification moves only to a card marked as a verifier",
                    )));
                }
                if author.member.as_deref() == Some(card.id.as_str()) {
                    return Err(refused(&Refused(
                        "a verification moves to a verifier other than the author's own card",
                    )));
                }
            }
            (card.clone(), task.state == CrewTaskState::Closed)
        };
        let verified = self.verified_by(id);
        self.offered_tier(&card.worker, card.model.as_deref(), tier.as_deref())
            .await?;
        let name = card.name.clone();
        let card_id = card.id.clone();
        self.not_closing(id)?;
        self.check_not_pending(id)?;
        self.apply_with(id, Event::Wait, |task| {
            task.member = Some(card.id);
            task.member_name = card.name;
            task.worker_name = card.worker_name;
            task.model = card.model;
            task.effort = card.effort;
            task.tier = tier.or(card.tier);
            // The new member's own conversation; what was done is in the branch and the report.
            task.session = None;
            if let Some(run) = &mut task.live.run {
                run.is_replaced = true;
            }
            task.worker = card.worker;
            // Only the accounts' conversations are limited, so an agent has none to wait for.
            if matches!(task.worker, TeamMemberRef::Agent(_)) {
                task.live.is_chat_busy = false;
            }
            task.live.said = super::board::Said::default();
            task.live.reported = None;
            task.live.transients = 0;
            task.live.failed_starts = 0;
            task.live.not_ready = 0;
        })
        .await?;
        if was_closed {
            self.reopened(id);
        }
        if let Some(author) = verified {
            self.verifier_moved(&author, &card_id, &name).await;
        }
        self.tell_to_end(id);
        self.started_over(id);
        // Another member's conversation knows nothing of what it was asked.
        self.board_withdraw(id).await;
        self.note(id, CrewEventKind::Moved, Some(by.speaker()), Some(name))
            .await;
        self.pass().await;
        self.task_view(id).await
    }
}
