//! A keyed request sent again: an answer lost with the daemon that gave it is made again from
//! what was kept of it, and nothing is done or recorded twice. The answers of this daemon itself
//! are in `Answers`.

use std::sync::Arc;

use cm_remote::api::{
    ApiError, ApiRequest, ApiResponse, CrewBatchResult, CrewDelivery, CrewDeliveryState, CrewSent,
    Method, Missing,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::errors::to_phone;
use crate::remote::api::kept::{Of, another_request};
use crate::remote::crew::Crews;
use crate::remote::crew::view::{Sight, View};
use crate::remote::secrets::PhoneId;

/// A request with a key of its phone's.
#[derive(Debug, Clone)]
pub(super) struct Keyed {
    pub(super) key: String,
    /// All it says but its pictures, which go up anew with every try.
    pub(super) of: Of,
}

#[derive(Serialize, Deserialize)]
struct Kept {
    of: Of,
    came_to: CameTo,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum CameTo {
    Goal(String),
    Project(String),
    Message {
        id: String,
        task: String,
        when: CrewDelivery,
        state: CrewDeliveryState,
    },
    /// A task it made.
    Task(String),
    /// What became of each task: nothing in it changes.
    Batch(CrewBatchResult),
    /// The board thread it posted in.
    Thread(String),
}

/// What of `request` a repeat of it has too; `None` of one without a key.
pub(super) fn keyed(request: &ApiRequest) -> Option<Keyed> {
    let mut bare = request.clone();
    let key = match &mut bare {
        ApiRequest::StartCrewGoal(start) => {
            start.images.clear();
            &mut start.key
        }
        ApiRequest::SendCrewGoal(send) => {
            send.images.clear();
            &mut send.key
        }
        ApiRequest::SendCrewTask(send) => {
            send.images.clear();
            &mut send.key
        }
        ApiRequest::CreateCrewProject(create) => &mut create.key,
        ApiRequest::AddCrewMember(add) => &mut add.key,
        ApiRequest::ForkCrewTask(fork) => &mut fork.key,
        ApiRequest::CrewBatch(batch) => &mut batch.key,
        ApiRequest::PostCrewBoard(post) => &mut post.key,
        _ => return None,
    };
    let key = std::mem::take(key);
    let of = Sha256::digest(bare.encode().ok()?).into();
    Some(Keyed { key, of })
}

impl Keyed {
    /// Where it is kept: says neither the phone nor its key.
    fn place(&self, phone: PhoneId, method: Method) -> String {
        let mut hash = Sha256::new();
        hash.update(b"cm crew request\0");
        hash.update(phone.as_bytes());
        hash.update(method.name().as_bytes());
        hash.update([0]);
        hash.update(self.key.as_bytes());
        hash.finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// What this request came to before, however long ago within the hour.
    pub(super) async fn recall(
        &self,
        crews: &Arc<dyn Crews>,
        phone: PhoneId,
        method: Method,
        sight: Sight,
    ) -> Option<Result<ApiResponse, ApiError>> {
        let view = crews.view().ok()?.for_phone(sight);
        let kept = match view.crew.kept_answer(&self.place(phone, method)).await {
            Ok(kept) => serde_json::from_str::<Kept>(&kept?).ok()?,
            // Whether it was done is not known: it is not done on the chance.
            Err(error) => return Some(Err(to_phone(&error))),
        };
        if kept.of != self.of {
            return Some(Err(another_request()));
        }
        Some(answer(&view, method, kept.came_to).await)
    }

    pub(super) async fn keep(
        &self,
        crews: &Arc<dyn Crews>,
        phone: PhoneId,
        method: Method,
        response: &ApiResponse,
    ) {
        let Some(came_to) = came_to(response) else {
            return;
        };
        let kept = Kept {
            of: self.of,
            came_to,
        };
        let (Ok(view), Ok(kept)) = (crews.view(), serde_json::to_string(&kept)) else {
            return;
        };
        let place = self.place(phone, method);
        if let Err(error) = view.crew.keep_answer(&place, kept).await {
            tracing::warn!(code = %error.code, "could not keep what a phone's request came to");
        }
    }
}

fn came_to(response: &ApiResponse) -> Option<CameTo> {
    Some(match response {
        ApiResponse::StartCrewGoal(goal) | ApiResponse::SendCrewGoal(goal) => {
            CameTo::Goal(goal.id.clone())
        }
        ApiResponse::CreateCrewProject(project) | ApiResponse::AddCrewMember(project) => {
            CameTo::Project(project.id.clone())
        }
        ApiResponse::SendCrewTask(sent) => CameTo::Message {
            id: sent.id.clone(),
            task: sent.task.id.clone(),
            when: sent.when,
            state: sent.state,
        },
        ApiResponse::ForkCrewTask(task) => CameTo::Task(task.id.clone()),
        ApiResponse::CrewBatch(result) => CameTo::Batch(result.clone()),
        ApiResponse::PostCrewBoard(thread) => CameTo::Thread(thread.id.clone()),
        _ => return None,
    })
}

/// The answer, as what it names is now.
async fn answer(view: &View, method: Method, came_to: CameTo) -> Result<ApiResponse, ApiError> {
    match came_to {
        CameTo::Goal(id) => {
            let goal = view.crew.goal_view(&id).map_err(|error| to_phone(&error))?;
            let goal = view.goal(&goal);
            Ok(match method {
                Method::StartCrewGoal => ApiResponse::StartCrewGoal(goal),
                _ => ApiResponse::SendCrewGoal(goal),
            })
        }
        CameTo::Project(id) => {
            let projects = view.crew.projects();
            let project = projects.iter().find(|project| project.id == id);
            let project = view.project(project.ok_or(ApiError::NotFound {
                what: Missing::Project,
            })?);
            Ok(match method {
                Method::CreateCrewProject => ApiResponse::CreateCrewProject(project),
                _ => ApiResponse::AddCrewMember(project),
            })
        }
        CameTo::Message {
            id,
            task,
            when,
            state,
        } => {
            let task = view.crew.task_view(&task).await;
            let task = task.map_err(|error| to_phone(&error))?;
            Ok(ApiResponse::SendCrewTask(CrewSent {
                id,
                when,
                state,
                task: Box::new(view.task(&task)),
            }))
        }
        CameTo::Task(id) => {
            let task = view.crew.task_view(&id).await;
            let task = task.map_err(|error| to_phone(&error))?;
            Ok(ApiResponse::ForkCrewTask(view.task(&task)))
        }
        CameTo::Batch(result) => Ok(ApiResponse::CrewBatch(result)),
        CameTo::Thread(id) => {
            let thread = view.crew.board_thread(&id).await;
            let thread = thread.map_err(|error| to_phone(&error))?;
            let shown = super::fourth::shown_thread(view, &thread).await;
            Ok(ApiResponse::PostCrewBoard(shown))
        }
    }
}

#[cfg(all(test, unix))]
#[path = "again_tests.rs"]
mod tests;
