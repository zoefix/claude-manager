//! [`Crews`] over the daemon.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock, Weak};

use async_trait::async_trait;
use cm_proto::{
    ApiError, ClaudeEngine, FolderState, GiveCrewFolder, HostAgent, HostUsage, TeamMemberRef,
    UpdateHostAgent,
};
use cm_remote::api::CrewChoices;
use tokio::sync::broadcast;

use super::view::AccountModels;
use super::{Crews, SharedFolder, choices};
use crate::codex::CodexAccounts;
use crate::crew::Crew;
use crate::daemon::Daemon;
use crate::events::EventBus;

pub(crate) struct DaemonCrews {
    daemon: OnceLock<Weak<Daemon>>,
    home: PathBuf,
    events: EventBus,
    answered: broadcast::Sender<String>,
}

impl DaemonCrews {
    pub(crate) fn new(
        home: PathBuf,
        events: EventBus,
        answered: broadcast::Sender<String>,
    ) -> Self {
        Self {
            daemon: OnceLock::new(),
            home,
            events,
            answered,
        }
    }

    /// Called once the daemon exists.
    pub(crate) fn bind(&self, daemon: &Arc<Daemon>) {
        let _ = self.daemon.set(Arc::downgrade(daemon));
    }

    fn daemon(&self) -> Result<Arc<Daemon>, ApiError> {
        self.daemon
            .get()
            .and_then(Weak::upgrade)
            .ok_or_else(|| ApiError::internal("the daemon is stopping"))
    }
}

#[async_trait]
impl Crews for DaemonCrews {
    fn crew(&self) -> Result<Arc<Crew>, ApiError> {
        let daemon = self.daemon()?;
        daemon.crew.check()?;
        // Before it was read, it would look empty.
        if !daemon.crew.was_loaded() {
            return Err(ApiError::new(
                cm_proto::ErrorCode::Busy,
                "協作 is being read; try again shortly",
            ));
        }
        Ok(Arc::clone(&daemon.crew))
    }

    fn home(&self) -> PathBuf {
        self.home.clone()
    }

    fn account_models(&self) -> AccountModels {
        AccountModels::new(self.daemon.get().cloned().unwrap_or_default())
    }

    async fn shared_folders(&self) -> Result<Vec<SharedFolder>, ApiError> {
        let daemon = self.daemon()?;
        let mut views = crate::handlers::folders::list(&daemon).await?;
        views.retain(|view| view.state == FolderState::Ok && !view.instances.is_empty());
        views.sort_by_key(|view| std::cmp::Reverse(view.created_at));
        Ok(views
            .into_iter()
            .map(|view| SharedFolder {
                id: view.id,
                path: view.path,
            })
            .collect())
    }

    async fn give_folder(&self, give: GiveCrewFolder) -> Result<(), ApiError> {
        let daemon = self.daemon()?;
        crate::crew::handlers::give_folder(&daemon, give)
            .await
            .map(drop)
    }

    async fn host_usage(&self) -> Result<HostUsage, ApiError> {
        let daemon = self.daemon()?;
        crate::crew::handlers::host_usage(&daemon).await
    }

    async fn choices(&self, worker: &TeamMemberRef) -> Result<CrewChoices, ApiError> {
        let daemon = self.daemon()?;
        match worker {
            TeamMemberRef::Account(id) => {
                let views = crate::views::instance_views(&daemon).await?;
                let view = views
                    .iter()
                    .find(|view| view.instance.id == *id)
                    .ok_or_else(|| ApiError::not_found("instance", id))?;
                let of = |engine| crate::claude_models::of(&daemon, *id, engine).models;
                let engines = std::iter::once(None).chain(ClaudeEngine::ALL.map(Some));
                Ok(choices::of_account(view, engines.flat_map(of).collect()))
            }
            TeamMemberRef::Codex(id) => Ok(choices::of_codex(daemon.codex.models(*id))),
            TeamMemberRef::Unknown => Err(ApiError::invalid_request("no such worker")),
            TeamMemberRef::Agent(id) => {
                let agents = daemon.team.agents().await?;
                let agent = agents
                    .into_iter()
                    .find(|agent| agent.id == *id)
                    .ok_or_else(|| ApiError::not_found("worker", id))?;
                let options = daemon
                    .team
                    .agent_options(cm_proto::AgentOptionsQuery {
                        kind: agent.kind,
                        cli: agent.cli.as_ref().map(|cli| cli.id.clone()),
                        program: agent.program.clone(),
                        refresh: false,
                        codex_home: agent.codex_home.clone(),
                    })
                    .await;
                Ok(choices::of_agent(&agent, options.ok()))
            }
        }
    }

    fn events(&self) -> broadcast::Receiver<cm_proto::Event> {
        self.events.subscribe()
    }

    fn answered(&self) -> broadcast::Receiver<String> {
        self.answered.subscribe()
    }

    fn recovered_from_crash(&self) -> bool {
        self.daemon()
            .is_ok_and(|daemon| daemon.recovered_from_crash)
    }

    async fn agents(&self) -> Result<Vec<HostAgent>, ApiError> {
        let daemon = self.daemon()?;
        crate::team::agents(&daemon).await
    }

    async fn update_agent(&self, update: UpdateHostAgent) -> Result<HostAgent, ApiError> {
        let daemon = self.daemon()?;
        crate::team::update_agent(&daemon, update).await
    }
}
