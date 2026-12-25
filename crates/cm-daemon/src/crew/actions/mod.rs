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
mod scratch;
mod sweep;
mod tier;
mod update;
mod vanished;
mod variants;

use std::sync::Arc;

use cm_proto::{
    ApiError, CrewEventKind, CrewSpeaker, CrewStop, CrewStopReason, CrewTask, CrewTaskState,
    MoveCrewTask, PluginActor, TeamActor,
};

pub(super) use self::batch::Besides;
pub(super) use self::claim::Claim;
pub(super) use self::close::Ended;
pub(super) use self::hand_out::{Draft, NewTask, rank_of};
pub(super) use self::list::Query;
pub(super) use self::scratch::Scratch;
pub(super) use self::sweep::{Sweeps, is_kept, is_merged};
pub(super) use self::update::Change;
use super::Crew;
use super::board::state::{Event, Refused};
use super::directory::member_not_found;
use super::persist::refused;
use super::workers::Given;

/// Who does it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum By {
    Lead,
    You,
    /// The person, who stopped the whole goal: 駕駛員 hears of it when it next speaks.
    YouQuietly,
    /// A plugin, by its own calls: neither the person nor 駕駛員 (`crew::asker`).
    Plugin(Arc<PluginActor>),
    /// A plugin that stopped the whole goal, as [`Self::YouQuietly`].
    PluginQuietly(Arc<PluginActor>),
}

impl By {
    /// Who asked for what is under way: the person, or a plugin; refused when nobody said.
    pub(super) fn asking() -> Result<Self, ApiError> {
        Ok(match super::asker::asker()? {
            super::asker::Asker::Person => Self::You,
            super::asker::Asker::Plugin(plugin) => Self::Plugin(plugin),
        })
    }

    pub(super) fn speaker(&self) -> CrewSpeaker {
        match self {
            Self::Lead => CrewSpeaker::Lead,
            Self::You | Self::YouQuietly => CrewSpeaker::You,
            Self::Plugin(_) | Self::PluginQuietly(_) => CrewSpeaker::Plugin,
        }
    }

    pub(super) fn actor(&self) -> TeamActor {
        match self {
            Self::Lead => TeamActor::Lead,
            Self::You | Self::YouQuietly => TeamActor::User,
            Self::Plugin(_) | Self::PluginQuietly(_) => TeamActor::Plugin,
        }
    }

    /// The plugin that does it.
    pub(super) fn plugin(&self) -> Option<&PluginActor> {
        match self {
            Self::Plugin(plugin) | Self::PluginQuietly(plugin) => Some(plugin),
            Self::Lead | Self::You | Self::YouQuietly => None,
        }
    }

    /// The same, for each task of a goal stopped whole: 駕駛員 hears of them when it next speaks.
    pub(super) fn quietly(&self) -> Self {
        match self {
            Self::You => Self::YouQuietly,
            Self::Plugin(plugin) => Self::PluginQuietly(Arc::clone(plugin)),
            by => by.clone(),
        }
    }

    /// The person, either way.
    pub(super) fn is_person(&self) -> bool {
        matches!(self, Self::You | Self::YouQuietly)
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
            By::Plugin(_) | By::PluginQuietly(_) => CrewStopReason::ByPlugin,
        };
        let stop = CrewStop {
            reason,
            detail: None,
            cause: None,
            plugin: by.plugin().cloned(),
        };
        self.apply_with(id, Event::Stop(stop), |task| task.live.reported = None)
            .await?;
        self.tell_to_end(id);
        self.board_withdraw(id).await;
        self.note_by(id, CrewEventKind::Stopped, &by, None).await;
        match by {
            By::Lead => {}
            By::You | By::Plugin(_) => self.tell_stopped(id).await,
            By::YouQuietly | By::PluginQuietly(_) => self.tell_stopped_quietly(id).await,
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
        let (card, given, was_closed) = {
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
            // Moved, a task goes on: a plugin neither opens what was closed nor goes against
            // the person's stop.
            let is_persons_stop = task
                .stop
                .as_ref()
                .is_some_and(|stop| stop.reason == CrewStopReason::ByYou);
            if by.plugin().is_some() && (task.state == CrewTaskState::Closed || is_persons_stop) {
                return Err(super::asker::only_the_persons(
                    "has a task they stopped or closed go on",
                ));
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
            let given = state.choice_for(card, None, None)?;
            (card.clone(), given, task.state == CrewTaskState::Closed)
        };
        let Given {
            model,
            effort,
            left_out,
        } = given;
        let verified = self.verified_by(id);
        self.offered_tier(&card.worker, model.as_deref(), tier.as_deref())
            .await?;
        let name = card.name.clone();
        let card_id = card.id.clone();
        self.not_closing(id)?;
        self.check_not_pending(id)?;
        self.apply_with(id, Event::Wait, |task| {
            task.hand_to(card, model, effort, tier);
        })
        .await?;
        // Only the lead's own call tells of them.
        if by == By::Lead {
            self.note_warnings(id, left_out);
        }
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
        self.note_by(id, CrewEventKind::Moved, &by, Some(name))
            .await;
        self.pass().await;
        self.task_view(id).await
    }
}
