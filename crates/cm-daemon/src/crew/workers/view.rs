//! `crew.workers` and its event.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{
    ApiError, ClaudeEngine, ClaudeEngineStanding, CrewProblem, CrewTaskState, CrewWorker,
    CrewWorkerSignIn, CrewWorkerState, Event, HostAgentKind, TeamMemberRef, TeamQuotaReading,
    TeamWorkerKind,
};
use jiff::Timestamp;
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;

use super::sign_in::is_checked;
use super::{Kind, SignIn, account_workers};
use crate::crew::{Crew, State};

/// The workers' view is told at most this often.
const TELL_EVERY: Duration = Duration::from_secs(1);

impl Crew {
    /// `crew.workers`: every account, once for each provider it has, and every agent on this
    /// computer, accounts first.
    pub(crate) async fn workers(&self) -> Result<Vec<CrewWorker>, ApiError> {
        let (instances, agents) = self
            .store
            .call(|store| Ok((store.list_instances()?, store.list_host_agents()?)))
            .await?;
        let mut workers = Vec::with_capacity(instances.len() + agents.len());
        for (worker, name) in instances.iter().flat_map(account_workers) {
            workers.push((worker, name, TeamWorkerKind::Account));
        }
        for agent in agents {
            let Some(agent) = crate::team::agents::Agent::from_record(agent) else {
                continue;
            };
            let kind = match agent.kind {
                HostAgentKind::Codex => TeamWorkerKind::Codex,
                HostAgentKind::ClaudeCode => TeamWorkerKind::ClaudeCode,
                HostAgentKind::Gemini => TeamWorkerKind::Gemini,
                HostAgentKind::Antigravity => TeamWorkerKind::Antigravity,
                HostAgentKind::Custom => TeamWorkerKind::Custom,
                HostAgentKind::Cli => TeamWorkerKind::Cli,
            };
            workers.push((TeamMemberRef::Agent(agent.id), agent.name, kind));
        }
        let now = Timestamp::now();
        Ok(workers
            .into_iter()
            .map(|(worker, name, kind)| self.worker_view(worker, name, kind, now))
            .collect())
    }

    /// What keeps the worker from working at all, as `crew.workers` says it.
    pub(crate) fn problem_of(&self, worker: &TeamMemberRef) -> Option<CrewProblem> {
        let name = self.name_of(worker)?;
        let view = self.worker_view(
            worker.clone(),
            name,
            TeamWorkerKind::Account,
            Timestamp::now(),
        );
        view.problem
            .filter(|_| view.state == CrewWorkerState::Unavailable)
    }

    /// The workers that cannot work, and those whose tasks only try again after a check that
    /// passed: of most troubles a check sees nothing, and `crew.workers` has them work by then.
    pub(crate) fn workers_down(&self) -> HashSet<TeamMemberRef> {
        let state = self.state();
        state
            .workers
            .iter()
            .filter(|(sign_in, found)| {
                let is_down = match found.kind {
                    Kind::Unavailable {
                        problem, is_trying, ..
                    } => !is_trying || !is_checked(problem),
                    Kind::Resting { .. } | Kind::Trying => false,
                };
                is_down && self.shown_as(&sign_in.worker) == **sign_in
            })
            .map(|(sign_in, _)| sign_in.worker.clone())
            .collect()
    }

    /// The sign-in a worker is shown as: an account's second where Claude Code itself has none.
    fn shown_as(&self, worker: &TeamMemberRef) -> SignIn {
        let TeamMemberRef::Account(account) = worker else {
            return SignIn::from(worker);
        };
        let of = |engine| self.linux.engine(*account, Some(engine));
        let is_alone = of(ClaudeEngine::Cli)
            .is_some_and(|own| own.state == Some(ClaudeEngineStanding::SignedOut))
            && of(ClaudeEngine::Desktop).is_some_and(|second| {
                second.is_second && second.state != Some(ClaudeEngineStanding::SignedOut)
            });
        SignIn {
            worker: worker.clone(),
            is_second: is_alone,
            family: None,
        }
    }

    /// The account's second sign-in, beside Claude Code's own.
    fn desktop_view(
        &self,
        state: &State,
        worker: &TeamMemberRef,
        now: Timestamp,
    ) -> Option<CrewWorkerSignIn> {
        let TeamMemberRef::Account(account) = worker else {
            return None;
        };
        let standing = self.linux.engine(*account, Some(ClaudeEngine::Desktop))?;
        // Claude Desktop signed in to nothing, or never read, is no second sign-in.
        if !standing.is_second || standing.state? == ClaudeEngineStanding::SignedOut {
            return None;
        }
        let sign_in = SignIn::second_of(*account);
        let found = state.workers.get(&sign_in);
        let problem = match found.map(|found| found.kind) {
            Some(Kind::Unavailable {
                problem,
                is_trying: false,
                ..
            }) => Some(problem),
            _ => standing.problem,
        };
        let rest = self.rest_of(state, &sign_in, now);
        let view = match (problem, rest) {
            (Some(_), _) => CrewWorkerState::Unavailable,
            (None, Some(_)) => CrewWorkerState::Resting,
            (None, None) => CrewWorkerState::Ready,
        };
        Some(CrewWorkerSignIn {
            state: view,
            until: rest.flatten().filter(|_| problem.is_none()),
            problem,
            detail: found
                .filter(|_| view != CrewWorkerState::Ready)
                .map(|found| found.detail.clone())
                .filter(|detail| !detail.is_empty()),
            windows: self.second_windows(state, *account),
            holds_new_starts: state.capacity.quota.of(&sign_in).is_some(),
        })
    }

    /// What keeps a sign-in from working as Linux was last read; nothing where it was not.
    pub(super) fn sign_in_problem(&self, sign_in: &SignIn) -> Option<CrewProblem> {
        let account = match &sign_in.worker {
            TeamMemberRef::Account(account) => account,
            TeamMemberRef::Codex(account) => return self.codex.problem(*account),
            TeamMemberRef::Agent(_) | TeamMemberRef::Unknown => return None,
        };
        let engine = if sign_in.is_second {
            ClaudeEngine::Desktop
        } else {
            ClaudeEngine::Cli
        };
        self.linux.engine(*account, Some(engine))?.problem
    }

    fn second_windows(&self, state: &State, account: InstanceId) -> Vec<TeamQuotaReading> {
        state
            .second_windows
            .get(&account)
            .cloned()
            .unwrap_or_default()
    }

    fn worker_view(
        &self,
        worker: TeamMemberRef,
        name: String,
        kind: TeamWorkerKind,
        now: Timestamp,
    ) -> CrewWorker {
        let own = self.shown_as(&worker);
        let windows = match &worker {
            TeamMemberRef::Account(account) if own.is_second => {
                self.second_windows(&self.state(), *account)
            }
            TeamMemberRef::Account(account) => self.team.standing(*account).windows,
            TeamMemberRef::Codex(account) => self.codex_stood(*account, now).windows,
            TeamMemberRef::Agent(agent) => self.team.agent_standing(agent, now).windows,
            TeamMemberRef::Unknown => Vec::new(),
        };
        let leading = self.lead().map(|lead| lead.leading(&worker));
        let leading = leading.unwrap_or_default();
        let is_live = self.is_live(&worker);
        let state = self.state();
        let running: Vec<String> = state
            .tasks
            .values()
            .filter(|task| task.worker == worker && task.state == CrewTaskState::Working)
            .map(|task| task.id.clone())
            .collect();
        let found = state.workers.get(&own);
        let rest = self.rest_of(&state, &own, now);
        let problem = match found.map(|found| found.kind) {
            Some(Kind::Unavailable {
                problem,
                is_trying: false,
                ..
            }) => Some(problem),
            _ => self.sign_in_problem(&own),
        };
        let (is_resting, until) = match rest {
            Some(until) => (true, until),
            None => (false, None),
        };
        let view = match (problem, is_resting) {
            (Some(_), _) => CrewWorkerState::Unavailable,
            (None, true) => CrewWorkerState::Resting,
            _ if running.is_empty() && leading.is_empty() => CrewWorkerState::Ready,
            _ => CrewWorkerState::Working,
        };
        let desktop = (!own.is_second)
            .then(|| self.desktop_view(&state, &worker, now))
            .flatten();
        let holds_new_starts = state.capacity.quota.holds_any(&own);
        let family_rests = if matches!(view, CrewWorkerState::Ready | CrewWorkerState::Working) {
            self.family_rests(&state, &worker, &windows, now)
        } else {
            Vec::new()
        };
        CrewWorker {
            worker,
            name,
            kind,
            state: view,
            until,
            problem,
            detail: found
                .filter(|_| {
                    matches!(
                        view,
                        CrewWorkerState::Resting | CrewWorkerState::Unavailable
                    )
                })
                .map(|found| found.detail.clone())
                .filter(|detail| !detail.is_empty()),
            windows,
            running,
            leading,
            is_live,
            desktop,
            family_rests,
            holds_new_starts,
        }
    }

    /// Tells the workers' view when it changed, at most once a second.
    pub(in crate::crew) fn start_telling(self: &Arc<Self>, shutdown: CancellationToken) {
        let crew = Arc::clone(self);
        let ends = shutdown.clone();
        tokio::spawn(async move {
            let mut last: Option<Vec<CrewWorker>> = None;
            loop {
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    () = crew.workers_wake.notified() => {}
                }
                if let Ok(workers) = crew.workers().await
                    && last.as_ref() != Some(&workers)
                {
                    last = Some(workers.clone());
                    crew.events.publish(Event::CrewWorkers(workers));
                }
                tokio::time::sleep(TELL_EVERY).await;
            }
        });
        // Usage readings come from elsewhere, which says when they changed.
        let crew = Arc::clone(self);
        let mut events = self.events.subscribe();
        let mut accounts = self.team.accounts_usage();
        let mut agents = self.team.agents_usage();
        let mut codex = self.codex.changes();
        tokio::spawn(async move {
            loop {
                // The readings' book outlives this.
                let event = tokio::select! {
                    () = ends.cancelled() => return,
                    event = events.recv() => Some(event),
                    Ok(()) = accounts.changed() => None,
                    Ok(()) = agents.changed() => None,
                    changed = codex.recv() => match changed {
                        Ok(_) | Err(RecvError::Lagged(_)) => None,
                        Err(RecvError::Closed) => return,
                    },
                };
                let Some(event) = event else {
                    // A reading may have begun or ended a limit, or come close to one.
                    crew.watch_quota().await;
                    crew.tell_workers();
                    crew.kick();
                    if let Some(lead) = crew.lead() {
                        lead.recheck();
                    }
                    continue;
                };
                match event {
                    Ok(Event::CrewTask(_)) => crew.tell_workers(),
                    Ok(_) | Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return,
                }
            }
        });
    }
}
