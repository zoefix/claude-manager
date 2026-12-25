//! What the crew (`crate::crew`) uses of the usage books and agent checks kept here.

use cm_model::InstanceId;
use cm_proto::{
    AgentModel, AgentTier, ApiError, HostAgentKind, TeamMemberRef, TeamQuotaReading,
    TeamQuotaSource, TeamQuotaWindow,
};
use jiff::Timestamp;

use super::Team;
use super::agent_quota::window::{Snapshot, Window};
use super::agents::Agent;
use super::agents::options::{Offered, offered_to};
use super::quota::Reading;
use super::quota::scoped::kind_of_scope;

impl Team {
    /// Keeps the windows a run of the crew reported.
    pub(crate) async fn observe_readings(
        &self,
        worker: &TeamMemberRef,
        readings: Vec<TeamQuotaReading>,
    ) {
        match worker {
            TeamMemberRef::Account(account) => {
                let readings = readings.into_iter().map(claude_reading).collect();
                self.observe_quota(*account, readings).await;
            }
            TeamMemberRef::Agent(agent) => self.observe_agent_readings(agent, readings).await,
            // Read by the account's own Codex (`crate::codex`).
            TeamMemberRef::Codex(_) | TeamMemberRef::Unknown => {}
        }
    }

    async fn observe_agent_readings(&self, agent: &str, readings: Vec<TeamQuotaReading>) {
        let is_claude = readings
            .iter()
            .any(|reading| reading.source == Some(TeamQuotaSource::ClaudeCode));
        if is_claude {
            let readings = readings
                .into_iter()
                .map(|reading| {
                    let name = reading.name.clone();
                    let (kind, reading) = claude_reading(reading);
                    (kind, reading, name)
                })
                .collect();
            self.observe_agent_claude(agent, readings).await;
            return;
        }
        let Some(observed_at) = readings.iter().map(|reading| reading.observed_at).max() else {
            return;
        };
        let source = readings
            .iter()
            .find_map(|reading| reading.source)
            .unwrap_or(TeamQuotaSource::AgentCommand);
        let windows = readings
            .into_iter()
            .map(|reading| {
                let used = if reading.is_limited {
                    100.0
                } else {
                    f64::from(reading.used_percent.unwrap_or(0))
                };
                let minutes = reading.minutes.or(match reading.window {
                    TeamQuotaWindow::FiveHour => Some(300),
                    TeamQuotaWindow::Weekly => Some(10_080),
                });
                Window::new(minutes, reading.name.as_deref(), used, reading.resets_at)
            })
            .collect();
        let snapshot = Snapshot::new(source, observed_at, windows);
        self.observe_snapshot(agent, &snapshot).await;
    }

    /// Puts back, or deletes, what an earlier clean-up in `repository` set aside and did not
    /// finish with. The caller holds the repository's clean-up turn.
    pub(crate) async fn put_asides_back(
        &self,
        git: &super::git::Git<'_>,
        repository: &std::path::Path,
    ) {
        if let Err(problem) = self.recover_asides(git, repository, None).await {
            tracing::warn!(%problem, "could not ask git which worktrees files set aside belong to");
        }
    }

    /// Whether git, as an agent on this computer runs it, knows who commits in `worktree`: the
    /// repository's own setting (asked through `git`) or the user's on this computer.
    pub(crate) async fn agent_has_identity(
        &self,
        git: &super::git::Git<'_>,
        worktree: &std::path::Path,
    ) -> bool {
        let env = self.computer.environment().await;
        let has_variable = env.iter().any(|(name, value)| {
            matches!(name.as_str(), "GIT_AUTHOR_EMAIL" | "EMAIL") && !value.is_empty()
        });
        if has_variable || git.has_local_identity(worktree).await {
            return true;
        }
        let home = self.computer.home().to_owned();
        let xdg = env
            .into_iter()
            .find(|(name, _)| name == "XDG_CONFIG_HOME")
            .map(|(_, value)| value);
        tokio::task::spawn_blocking(move || {
            super::agents::identity::has_global_email(&home, xdg.as_deref())
        })
        .await
        .unwrap_or(false)
    }

    /// Readings at a limit, or close to one, read as not yet read: a person has it try now.
    pub(crate) async fn lift_readings(&self, worker: &TeamMemberRef) {
        match worker {
            TeamMemberRef::Account(account) => self.lift_limit(*account).await,
            TeamMemberRef::Agent(agent) => self.lift_agent_limit(agent),
            TeamMemberRef::Codex(_) | TeamMemberRef::Unknown => {}
        }
    }

    /// Notes `windows` of `worker`, whose readings are kept elsewhere, and says of each when it
    /// runs out at the rate it is used.
    pub(crate) fn forecast_windows(
        &self,
        worker: &TeamMemberRef,
        windows: &mut [TeamQuotaReading],
        now: Timestamp,
    ) {
        self.note_trends(worker, windows);
        self.forecast(worker, windows, now);
    }

    /// The speeds `model` (the agent's own when none) may run at, as the agent last listed
    /// them; `None` while it has not. Nothing is asked of it here.
    pub(crate) async fn agent_tiers(
        &self,
        agent: &str,
        model: Option<&str>,
    ) -> Option<Vec<AgentTier>> {
        let agent = self.known_agent(agent).await?;
        if agent.kind != HostAgentKind::Codex {
            return Some(Vec::new());
        }
        let options = self
            .agent_options
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let offered = offered_to(&options, &agent)?;
        let listed = offered.listed(model.or(agent.model.as_deref()));
        Some(listed.map(|model| model.tiers.clone()).unwrap_or_default())
    }

    /// Every registered agent with the models it listed when last asked, which nothing here does.
    pub(crate) async fn agents_and_models(
        &self,
    ) -> Result<Vec<(Agent, Vec<AgentModel>)>, ApiError> {
        let records = self.store.call(|store| store.list_host_agents()).await?;
        let options = self
            .agent_options
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let agents = records.into_iter().filter_map(Agent::from_record);
        Ok(agents
            .map(|agent| {
                let offered = offered_to(&options, &agent);
                let models = offered.map(Offered::models).unwrap_or_default();
                (agent, models)
            })
            .collect())
    }

    /// Changes whenever an agent lists other models than before.
    pub(crate) fn model_lists(&self) -> tokio::sync::watch::Receiver<()> {
        self.model_lists.subscribe()
    }

    async fn known_agent(&self, agent: &str) -> Option<Agent> {
        let wanted = agent.to_owned();
        self.store
            .call(move |store| store.host_agent(&wanted))
            .await
            .ok()
            .flatten()
            .and_then(Agent::from_record)
    }

    /// The accounts and agents on the crew's cards, whose usage is read.
    pub(in crate::team) async fn crew_members(&self) -> (Vec<InstanceId>, Vec<String>) {
        let projects = self
            .store
            .call(|store| store.crew_projects())
            .await
            .unwrap_or_default();
        let (mut accounts, mut agents) = (Vec::new(), Vec::new());
        for member in projects.into_iter().flat_map(|project| project.members) {
            match member.worker {
                cm_store::TeamWorkerRecord::Account(account) => accounts.push(account),
                cm_store::TeamWorkerRecord::Agent(agent) => agents.push(agent),
                // What it has left is not Claude's, which is all that is asked for here.
                cm_store::TeamWorkerRecord::Codex(_) => {}
            }
        }
        (accounts, agents)
    }
}

/// A window of Claude's under the kind Claude Code names it by.
fn claude_reading(reading: TeamQuotaReading) -> (String, Reading) {
    let kind = match (&reading.name, reading.window) {
        (Some(name), _) => kind_of_scope(name),
        (None, TeamQuotaWindow::FiveHour) => "five_hour".to_owned(),
        (None, TeamQuotaWindow::Weekly) => "seven_day".to_owned(),
    };
    (
        kind,
        Reading {
            used_percent: reading.used_percent,
            resets_at: reading.resets_at,
            is_limited: reading.is_limited,
            observed_at: reading.observed_at,
        },
    )
}

#[cfg(test)]
#[cfg(unix)]
impl Team {
    /// What every Codex at `/usr/bin/true` lists from now on. Tests only.
    pub(crate) fn list_codex_models(&self, answer: &serde_json::Value) {
        let models = super::models::codex(answer);
        self.agent_options
            .lock()
            .unwrap()
            .entry(("codex".to_owned(), "/usr/bin/true".into()))
            .or_default()
            .set_read(models);
        self.model_lists.send_replace(());
    }
}
