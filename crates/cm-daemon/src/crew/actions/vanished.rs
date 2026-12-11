//! Git's record of the crew's worktrees whose folders are gone (2147D2GJ), forgotten in the
//! background clean-up's rounds: each repository of a goal's in turn, while an account of its
//! project runs.

use std::collections::HashSet;
use std::sync::Arc;

use crate::crew::Crew;

impl Crew {
    pub(in crate::crew) async fn forget_vanished(self: &Arc<Self>) {
        let goals: Vec<String> = {
            let state = self.state();
            let mut folders = HashSet::new();
            state
                .goals
                .values()
                .filter(|goal| folders.insert(goal.folder.clone()))
                .map(|goal| goal.id.clone())
                .collect()
        };
        for id in goals {
            if self.may_not_sweep() {
                return;
            }
            let Ok(goal) = self.goal_git(&id) else {
                continue;
            };
            let crew = Arc::clone(self);
            let forgotten = self
                .finish(async move { crew.repos.forget_vanished(goal).await })
                .await;
            if let Some(Ok(count)) = forgotten
                && count > 0
            {
                tracing::info!(
                    goal = id,
                    count,
                    "git forgot worktrees whose folders are gone"
                );
            }
        }
    }
}
