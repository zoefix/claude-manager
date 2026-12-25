//! Which connections may use a run's tools: `builtin:task/<task>/<token>` for a member's run,
//! `builtin:crew/lead/<goal>/<token>` for a lead's. Every token is random, belongs to one run
//! and one account, and is checked again at every call.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::TeamMemberRef;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::ids::{is_same_secret, token};
use super::lead_port::LeadGrant;
use super::tools::{LEAD_SERVER_PREFIX, TASK_SERVER_PREFIX};

const CLOSED: &str = "these tools are not open to this connection";
/// Tool calls one task may make in [`WINDOW`], whatever runs it.
const CALLS: usize = 120;
/// Tasks whose calls are counted before those nobody made lately are forgotten.
const MAX_COUNTED: usize = 1000;
const WINDOW: Duration = Duration::from_secs(10 * 60);

#[derive(Debug)]
struct TaskGrant {
    token: String,
    worker: TeamMemberRef,
}

#[derive(Debug)]
struct LeadRun {
    goal: String,
    account: InstanceId,
    session: String,
    revoked: CancellationToken,
}

#[derive(Debug, Default)]
struct Table {
    tasks: HashMap<String, TaskGrant>,
    /// When each task's recent calls were made: running it again does not reset them.
    calls: HashMap<String, VecDeque<Instant>>,
    /// By token.
    leads: HashMap<String, LeadRun>,
}

#[derive(Default)]
pub(super) struct Grants(Arc<Mutex<Table>>);

/// A lead's connection that was let in.
#[derive(Debug, Clone)]
pub(crate) struct LeadAdmission {
    pub(crate) goal: String,
    pub(super) token: String,
    pub(super) revoked: CancellationToken,
}

fn lock(table: &Mutex<Table>) -> MutexGuard<'_, Table> {
    table.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Grants {
    /// A token for the run starting now; the run before's goes. `None` without randomness.
    pub(super) fn grant_task(&self, task: &str, worker: &TeamMemberRef) -> Option<String> {
        let token = token()?;
        lock(&self.0).tasks.insert(
            task.to_owned(),
            TaskGrant {
                token: token.clone(),
                worker: worker.clone(),
            },
        );
        Some(token)
    }

    pub(super) fn revoke_task(&self, task: &str) {
        lock(&self.0).tasks.remove(task);
    }

    /// Whether `token` is the task's run's now, for `account` when the connection is from its
    /// Linux; an agent on this computer has none.
    pub(super) fn admits_task(
        &self,
        task: &str,
        token: &str,
        account: Option<InstanceId>,
    ) -> Result<(), String> {
        let table = lock(&self.0);
        let is_granted = table.tasks.get(task).is_some_and(|grant| {
            let is_worker = grant.worker.account() == account;
            is_worker && !token.is_empty() && is_same_secret(&grant.token, token)
        });
        if is_granted {
            Ok(())
        } else {
            Err(CLOSED.to_owned())
        }
    }

    /// Counts a call of the task's tools; refused past the limit.
    pub(super) fn allow_call(&self, task: &str) -> Result<(), String> {
        let mut table = lock(&self.0);
        let now = Instant::now();
        if table.calls.len() >= MAX_COUNTED {
            table.calls.retain(|_, calls| {
                calls
                    .back()
                    .is_some_and(|made| now.duration_since(*made) <= WINDOW)
            });
        }
        let calls = table.calls.entry(task.to_owned()).or_default();
        while calls
            .front()
            .is_some_and(|made| now.duration_since(*made) > WINDOW)
        {
            calls.pop_front();
        }
        if calls.len() >= CALLS {
            return Err(format!(
                "at most {CALLS} calls in {} minutes; wait, and put the rest in your report",
                WINDOW.as_secs() / 60
            ));
        }
        calls.push_back(now);
        Ok(())
    }

    /// The task and token a `builtin:task/…` server names.
    pub(super) fn task_server(server: &str) -> Option<(&str, &str)> {
        server.strip_prefix(TASK_SERVER_PREFIX)?.split_once('/')
    }

    /// A lead run's hold on its goal's tools, until it is dropped.
    pub(super) fn grant_lead(&self, goal: &str, account: InstanceId, session: &str) -> LeadGrant {
        let Some(token) = token() else {
            tracing::error!(goal, "the system gave no randomness for a lead's tools");
            return LeadGrant {
                // Names no grant: nothing is ever let in with it.
                server: format!("{LEAD_SERVER_PREFIX}{goal}/none"),
                _keep: Box::new(()),
            };
        };
        lock(&self.0).leads.insert(
            token.clone(),
            LeadRun {
                goal: goal.to_owned(),
                account,
                session: session.to_owned(),
                revoked: CancellationToken::new(),
            },
        );
        LeadGrant {
            server: format!("{LEAD_SERVER_PREFIX}{goal}/{token}"),
            _keep: Box::new(Hold {
                table: Arc::clone(&self.0),
                token,
            }),
        }
    }

    /// Checks a connection from `account`'s Linux by its token: the conversation's id changes
    /// under a run (`/clear`), the run does not.
    pub(super) fn admits_lead(
        &self,
        account: InstanceId,
        server: &str,
    ) -> Result<LeadAdmission, String> {
        let closed = || CLOSED.to_owned();
        let (goal, token) = server
            .strip_prefix(LEAD_SERVER_PREFIX)
            .and_then(|rest| rest.split_once('/'))
            .ok_or_else(closed)?;
        let table = lock(&self.0);
        let (kept, run) = table
            .leads
            .iter()
            .find(|(kept, _)| is_same_secret(kept, token))
            .ok_or_else(closed)?;
        if run.goal != goal || run.account != account {
            return Err(closed());
        }
        Ok(LeadAdmission {
            goal: run.goal.clone(),
            token: kept.clone(),
            revoked: run.revoked.clone(),
        })
    }

    pub(super) fn is_lead(&self, token: &str) -> bool {
        lock(&self.0).leads.contains_key(token)
    }

    /// The conversation a lead run started with.
    pub(super) fn lead_session(&self, token: &str) -> Option<String> {
        lock(&self.0)
            .leads
            .get(token)
            .map(|run| run.session.clone())
    }

    pub(super) fn revoke_all(&self) {
        let mut table = lock(&self.0);
        table.tasks.clear();
        for (_, run) in table.leads.drain() {
            run.revoked.cancel();
        }
    }

    /// Every hold on `goal` goes, as the goal does.
    pub(super) fn revoke_goal(&self, goal: &str) {
        lock(&self.0).leads.retain(|_, run| {
            let is_kept = run.goal != goal;
            if !is_kept {
                run.revoked.cancel();
            }
            is_kept
        });
    }
}

struct Hold {
    table: Arc<Mutex<Table>>,
    token: String,
}

impl Drop for Hold {
    fn drop(&mut self) {
        if let Some(run) = lock(&self.table).leads.remove(&self.token) {
            run.revoked.cancel();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tasks_tools_are_its_runs_and_its_workers_only() {
        let grants = Grants::default();
        let account = InstanceId::generate();
        for own in cm_model::Provider::ALL {
            let worker = TeamMemberRef::of(account, own);
            tools_are_of(&grants, account, &worker);
        }

        let agent = TeamMemberRef::Agent("a0001".into());
        let token = grants.grant_task("tccccc", &agent).unwrap();
        assert!(grants.admits_task("tccccc", &token, None).is_ok());
        assert!(grants.admits_task("tccccc", &token, Some(account)).is_err());
        assert!(grants.admits_task("tccccc", "", None).is_err());
    }

    fn tools_are_of(grants: &Grants, account: InstanceId, worker: &TeamMemberRef) {
        let first = grants.grant_task("taaaaa", worker).unwrap();
        assert!(grants.admits_task("taaaaa", &first, Some(account)).is_ok());
        let other = InstanceId::generate();
        assert!(grants.admits_task("taaaaa", &first, Some(other)).is_err());
        assert!(grants.admits_task("taaaaa", &first, None).is_err());
        assert!(grants.admits_task("tbbbbb", &first, Some(account)).is_err());
        let second = grants.grant_task("taaaaa", worker).unwrap();
        assert!(grants.admits_task("taaaaa", &first, Some(account)).is_err());
        grants.revoke_task("taaaaa");
        assert!(
            grants
                .admits_task("taaaaa", &second, Some(account))
                .is_err()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_task_that_calls_without_end_is_held_up() {
        let grants = Grants::default();
        for _ in 0..CALLS {
            assert!(grants.allow_call("taaaaa").is_ok());
        }
        assert!(grants.allow_call("taaaaa").is_err());
        assert!(grants.allow_call("tbbbbb").is_ok());
        tokio::time::sleep(WINDOW + Duration::from_secs(1)).await;
        assert!(grants.allow_call("taaaaa").is_ok());
    }

    #[test]
    fn a_leads_tools_go_with_its_run() {
        let grants = Grants::default();
        let account = InstanceId::generate();
        let session = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
        let grant = grants.grant_lead("oaaaaa", account, session);
        let admits = |account, server: &str| grants.admits_lead(account, server);
        let admitted = admits(account, &grant.server).unwrap();
        assert_eq!(admitted.goal, "oaaaaa");
        assert!(admits(InstanceId::generate(), &grant.server).is_err());
        let forged = grant.server.replace("oaaaaa", "obbbbb");
        assert!(admits(account, &forged).is_err());
        let guessed = format!("{LEAD_SERVER_PREFIX}oaaaaa/none");
        assert!(admits(account, &guessed).is_err());
        let server = grant.server.clone();
        drop(grant);
        assert!(admitted.revoked.is_cancelled());
        assert!(admits(account, &server).is_err());
        assert!(!grants.is_lead(&admitted.token));

        let kept = grants.grant_lead("oaaaaa", account, session);
        grants.revoke_goal("oaaaaa");
        assert!(admits(account, &kept.server).is_err());
    }
}
