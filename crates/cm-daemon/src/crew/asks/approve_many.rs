//! `crew.approveMany`: the person decides several commands the same way at once. Each is
//! decided as `crew.approve` would decide it alone, so one that cannot be stops no other.

use std::sync::Arc;

use cm_proto::{
    ApiError, ApproveCrewCommand, ApproveCrewCommands, CrewBatchOutcome, CrewSpeaker,
    MAX_CREW_APPROVALS,
};

use crate::crew::Crew;
use crate::crew::directory::validate::invalid;

/// The refusal reason the app has words for; the nearest one where the refusal names none.
fn reason_of(error: &ApiError) -> String {
    error.param("reason").unwrap_or("not_now").to_owned()
}

impl Crew {
    pub(in crate::crew) async fn approve_many(
        self: &Arc<Self>,
        params: ApproveCrewCommands,
    ) -> Result<Vec<CrewBatchOutcome>, ApiError> {
        let count = params.items.len();
        if count == 0 || count > MAX_CREW_APPROVALS {
            return Err(invalid(
                "items",
                "count",
                format!("1 to {MAX_CREW_APPROVALS} commands at once"),
            )
            .with_param("limit", MAX_CREW_APPROVALS));
        }
        if params.always && !params.approve {
            return Err(invalid(
                "always",
                "needs_approval",
                "always goes with an approval: it approves the same command again",
            ));
        }
        let mut outcomes = Vec::with_capacity(count);
        for item in params.items {
            let one = ApproveCrewCommand {
                task: item.task.clone(),
                question: item.question,
                approve: params.approve,
                note: params.note.clone(),
                always: params.always,
            };
            let decided = self.approve(one, CrewSpeaker::You).await;
            outcomes.push(match decided {
                Ok(task) => CrewBatchOutcome {
                    id: item.task,
                    task: Some(task),
                    error: None,
                    reason: None,
                },
                Err(error) => CrewBatchOutcome {
                    id: item.task,
                    task: None,
                    reason: Some(reason_of(&error)),
                    error: Some(error.message),
                },
            });
        }
        Ok(outcomes)
    }
}
