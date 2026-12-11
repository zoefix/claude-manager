//! What Claude Manager says on a goal's board by itself (`docs/crew-board.md`〈系統主動提醒〉):
//! a merge or a landing that changed files other open tasks change too, tasks that change the
//! same files, a finished predecessor, a review's rounds. Facts only, each said once; none
//! wakes a task, it joins the reader's board digest. Lock and generated files never count.
//!
//! Each kind is worked out first, from the state, the store and git (`plan_…`), then posted
//! through the board ([`Crew::post_system`]).

mod behind;
mod files;
mod handoff;
mod ignored;
mod merged;
mod overlaps;
mod review;
#[cfg(test)]
mod samples;
mod stalls;
#[cfg(test)]
mod tests;
mod words;

use std::sync::Arc;

use cm_proto::{CrewBoardFact, CrewBoardMode, CrewPostFact};

pub(in crate::crew) use self::ignored::Ignored;
pub(in crate::crew) use self::review::ReviewStep;
pub(in crate::crew) use self::stalls::{Stalls, Turned};

use super::Crew;
use super::threads::{Posted, SystemPost};

/// One notice at a time looks at what its readers have not read yet and posts, so that two
/// merges in a row never tell one reader of the same files twice.
static POSTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

impl Crew {
    /// Whether the project's board is off: nothing is said on it.
    fn is_board_off(&self, project: &str) -> bool {
        self.state()
            .project(project)
            .is_none_or(|found| found.view.board == CrewBoardMode::Off)
    }

    /// What never counts as a change in the project.
    pub(in crate::crew) fn ignored_in(&self, project: &str) -> Ignored {
        let state = self.state();
        let own = state
            .project(project)
            .map(|found| found.view.board_ignored.as_slice())
            .unwrap_or_default();
        Ignored::new(own)
    }

    /// Posts what was worked out, in order; what was said once already is not said again.
    async fn post_notices(&self, posts: Vec<SystemPost>) -> Vec<Posted> {
        let Some(crew) = self.arc() else {
            return Vec::new();
        };
        let mut posted = Vec::new();
        for post in posts {
            let goal = post.goal.clone();
            match crew.post_system(post).await {
                Ok(Some(done)) => posted.push(done),
                Ok(None) => {}
                Err(error) => {
                    tracing::info!(goal, code = %error.code, "a board notice was not posted");
                }
            }
        }
        posted
    }

    /// Works in the background, while the crew runs.
    fn in_background<F>(&self, work: impl FnOnce(Arc<Self>) -> F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        if let Some(crew) = self.arc() {
            let future = work(Arc::clone(&crew));
            crew.spawn(future);
        }
    }
}

fn fact(kind: CrewBoardFact, task: Option<&str>, title: &str) -> Option<CrewPostFact> {
    Some(CrewPostFact {
        kind,
        task: task.map(str::to_owned),
        title: Some(title.to_owned()),
    })
}
