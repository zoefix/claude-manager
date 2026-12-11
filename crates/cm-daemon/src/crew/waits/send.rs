//! What a watch of the lead's sends a task of its goal as it holds (`then_send`): the lead's
//! own words, held to what its `send` holds them to.

use std::sync::Arc;

use cm_proto::{ApiError, CrewSpeaker, CrewTask, MAX_CREW_MESSAGE_BYTES};
use serde::{Deserialize, Serialize};

use crate::crew::Crew;
use crate::crew::directory::validate::{self, invalid};
use crate::crew::news::Sent;

/// What a watch sends, as it is kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct ThenSend {
    pub(super) task: String,
    pub(super) text: String,
}

/// `then_send` as the lead gives it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::crew) struct ThenSendArgs {
    task: String,
    text: String,
}

impl Crew {
    /// What `then_send` asks: a task of the goal, and words `send` would take.
    pub(super) async fn then_send(
        &self,
        goal: &str,
        args: &ThenSendArgs,
    ) -> Result<ThenSend, ApiError> {
        let text = validate::text("then_send", &args.text, MAX_CREW_MESSAGE_BYTES)?;
        if text.is_empty() {
            return Err(invalid("then_send", "empty", "then_send's text is empty"));
        }
        let task = self.goal_task(goal, &args.task).await?.id;
        Ok(ThenSend { task, text })
    }

    /// Sends what the watch was to send, as the lead's words; what became of it.
    pub(super) async fn send_on(self: &Arc<Self>, goal: &str, send: &ThenSend) -> Sent {
        // A task moves to another goal, or ends, while it is watched.
        let sent = match self.goal_task(goal, &send.task).await {
            Ok(view) => self
                .send(&view.id, CrewSpeaker::Lead, &send.text, &[], false)
                .await
                .map(|_| view.title),
            Err(error) => Err(error),
        };
        let task = send.task.clone();
        match sent {
            Ok(title) => Sent::To { task, title },
            Err(error) => Sent::Not {
                task,
                why: error.message,
            },
        }
    }

    async fn goal_task(&self, goal: &str, task: &str) -> Result<CrewTask, ApiError> {
        let view = self.task_view(task).await.map_err(|_| {
            invalid(
                "then_send",
                "unknown",
                format!(
                    "the goal has no task {}; tasks lists them",
                    crate::team::stream::clean(task, 20)
                ),
            )
        })?;
        if view.goal == goal {
            Ok(view)
        } else {
            Err(invalid(
                "then_send",
                "other_goal",
                format!("{} is a task of another goal", view.id),
            ))
        }
    }
}
