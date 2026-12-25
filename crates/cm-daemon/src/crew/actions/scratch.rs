//! Clearing in the background clean-up's rounds what closed tasks' conversations left in `/tmp`,
//! which is memory in an account's Linux (`docs/crew.md`〈git〉): an hour after the task was
//! closed, only while the account runs already, and only what nothing touched or used since.
//! A task that goes on meanwhile waits for it: Claude Code makes the folder anew as it starts.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{CrewTaskState, TeamMemberRef};
use cm_store::ClosedCrewSession;
use jiff::Timestamp;
use tokio::sync::watch;

use crate::crew::Crew;

/// After a task was closed, and after its files were last touched.
const QUIET: Duration = Duration::from_secs(60 * 60);
/// Conversations looked at in one round, the latest closed.
const MOST: u32 = 2000;

#[derive(Default)]
pub(in crate::crew) struct Scratch {
    /// Tasks whose files may be going right now.
    clearing: watch::Sender<HashSet<String>>,
    /// By account: when its Linux became ready, and what has no files left there since.
    done: Mutex<HashMap<InstanceId, (Timestamp, HashSet<ClosedCrewSession>)>>,
}

/// Lets the tasks go on when it is dropped.
struct Clearing<'a>(&'a Scratch);

impl Drop for Clearing<'_> {
    fn drop(&mut self) {
        self.0.clearing.send_replace(HashSet::new());
    }
}

impl Scratch {
    /// Waits while files of the task may be going.
    pub(in crate::crew) async fn until_cleared(&self, task: &str) {
        let mut clearing = self.clearing.subscribe();
        let _ = clearing.wait_for(|tasks| !tasks.contains(task)).await;
    }

    fn begin(&self, closed: &[ClosedCrewSession]) -> Clearing<'_> {
        let tasks = closed.iter().map(|found| found.task.clone()).collect();
        self.clearing.send_replace(tasks);
        Clearing(self)
    }

    /// Those of `closed` that may have files in the account's Linux, ready since `ready`.
    fn left(
        &self,
        account: InstanceId,
        ready: Timestamp,
        mut closed: Vec<ClosedCrewSession>,
    ) -> Vec<ClosedCrewSession> {
        let done = self.done.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, done)) = done.get(&account).filter(|(since, _)| *since == ready) {
            closed.retain(|found| !done.contains(found));
        }
        closed
    }

    fn keep_done(
        &self,
        account: InstanceId,
        ready: Timestamp,
        gone: impl Iterator<Item = ClosedCrewSession>,
    ) {
        let mut done = self.done.lock().unwrap_or_else(PoisonError::into_inner);
        let (since, done) = done
            .entry(account)
            .or_insert_with(|| (ready, HashSet::new()));
        if *since != ready {
            *since = ready;
            done.clear();
        }
        done.extend(gone);
    }
}

impl Crew {
    /// One round, at `now`, over the accounts whose Linux runs.
    pub(in crate::crew) async fn clear_scratch(self: &Arc<Self>, now: Timestamp) {
        let accounts: HashSet<InstanceId> = {
            let state = self.state();
            let accounts = state.names.keys().filter_map(TeamMemberRef::account);
            accounts.collect()
        };
        for account in accounts {
            if self.may_not_sweep() {
                return;
            }
            let Some(ready) = self.linux.running_since(account) else {
                continue;
            };
            let crew = Arc::clone(self);
            self.finish(async move { crew.clear_scratch_in(account, ready, now).await })
                .await;
        }
    }

    async fn clear_scratch_in(&self, account: InstanceId, ready: Timestamp, now: Timestamp) {
        // What was closed before its Linux started left nothing: its `/tmp` began empty.
        let closed = self
            .store
            .call(move |store| store.closed_crew_sessions(ready, now - QUIET, MOST))
            .await;
        let Ok(closed) = closed else { return };
        let mut closed = self.scratch.left(account, ready, closed);
        // A task that goes on from here on waits; one that went on before is open by now.
        let _clearing = self.scratch.begin(&closed);
        closed.retain(|found| self.is_closed_for_good(&found.task));
        if closed.is_empty() {
            return;
        }
        let sessions = closed.iter().map(|found| found.session.clone()).collect();
        match self.linux.clear_scratch(account, sessions, QUIET).await {
            Ok(answer) => {
                if !answer.cleared.is_empty() {
                    tracing::info!(
                        instance = %account,
                        conversations = answer.cleared.len(),
                        bytes = answer.cleared.values().sum::<u64>(),
                        "cleared closed tasks' temporary files"
                    );
                }
                // What stays is looked at again in the next round.
                let gone = closed
                    .into_iter()
                    .filter(|found| !answer.kept.contains_key(&found.session));
                self.scratch.keep_done(account, ready, gone);
            }
            Err(error) => {
                tracing::info!(instance = %account, %error, "closed tasks' temporary files stay");
            }
        }
    }

    /// Nothing of the task runs or waits to.
    fn is_closed_for_good(&self, id: &str) -> bool {
        self.state()
            .tasks
            .get(id)
            .is_none_or(|task| task.state == CrewTaskState::Closed && task.live.run.is_none())
    }
}
