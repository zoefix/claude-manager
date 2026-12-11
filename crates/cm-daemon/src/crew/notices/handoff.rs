//! A task that waited for others starts (〈成員知道的事〉 前置做完): what each finished
//! predecessor left is in its first message (the prompts' part); the board shows the link, once.

use cm_proto::CrewBoardFact;

use super::{fact, words};
use crate::crew::Crew;
use crate::crew::threads::SystemPost;

impl Crew {
    /// Before a task's first message is made: one post for each finished predecessor, to it.
    /// Said again never, even when another member begins the task anew.
    pub(in crate::crew) async fn notice_handoffs(&self, id: &str) {
        let posts = self.plan_handoffs(id).await;
        self.post_notices(posts).await;
    }

    pub(super) async fn plan_handoffs(&self, id: &str) -> Vec<SystemPost> {
        let found = {
            let state = self.state();
            state
                .tasks
                .get(id)
                .filter(|task| task.session.is_none() && !task.depends_on.is_empty())
                .map(|task| (task.goal.clone(), task.project.clone(), task.worker.clone()))
        };
        let Some((goal, project, worker)) = found else {
            return Vec::new();
        };
        // Its first message has it; the board brings others' words to it by itself only when
        // no organization monitors its account.
        if self.is_board_off(&project) || self.is_monitored(&worker) {
            return Vec::new();
        }
        self.handoffs(id)
            .await
            .into_iter()
            .map(|handoff| SystemPost {
                goal: goal.clone(),
                to: vec![id.to_owned()],
                paths: handoff.files,
                text: words::handoff(&words::task(&handoff.task, &handoff.title)),
                fact: fact(
                    CrewBoardFact::Handoff,
                    Some(handoff.task.as_str()),
                    &handoff.title,
                ),
                once: Some(format!("handoff:{}:{id}", handoff.task)),
                thread: None,
                for_lead: None,
            })
            .collect()
    }
}
