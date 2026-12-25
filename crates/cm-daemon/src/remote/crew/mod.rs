//! 協作 for the phones (remote.md, 協作): what the remote methods need of it beside the crew
//! itself ([`Crews`], the daemon's in [`daemon`]), and what a phone reads of it ([`view`]). The
//! methods are in `remote/api/crew/`, the notifications in `remote/push/crew.rs`.

pub(crate) mod choices;
pub(crate) mod daemon;
pub(crate) mod view;

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use cm_proto::{ApiError, GiveCrewFolder, HostAgent, HostUsage, TeamMemberRef, UpdateHostAgent};
use cm_remote::api::CrewChoices;
use tokio::sync::broadcast;

use self::view::{AccountModels, View};
use crate::crew::Crew;

/// A folder shared with an account on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SharedFolder {
    pub(crate) id: cm_model::FolderId,
    pub(crate) path: String,
}

#[async_trait]
pub(crate) trait Crews: Send + Sync {
    /// The crew, unless what the store keeps of it could not be read.
    fn crew(&self) -> Result<Arc<Crew>, ApiError>;
    fn home(&self) -> PathBuf;
    /// The folders shared with an account, in good order, the newest first.
    async fn shared_folders(&self) -> Result<Vec<SharedFolder>, ApiError>;
    /// The person lets a member's account use a shared folder around the project's.
    async fn give_folder(&self, give: GiveCrewFolder) -> Result<(), ApiError>;
    async fn host_usage(&self) -> Result<HostUsage, ApiError>;
    /// What a card of `worker` may choose.
    async fn choices(&self, worker: &TeamMemberRef) -> Result<CrewChoices, ApiError>;
    /// The daemon's events, the crew's among them.
    fn events(&self) -> broadcast::Receiver<cm_proto::Event>;
    /// Goals whose 駕駛員 just finished a turn that read the person's words.
    fn answered(&self) -> broadcast::Receiver<String>;

    /// What each account's Claude Code offers, which names the models its tasks run on.
    fn account_models(&self) -> AccountModels {
        AccountModels::default()
    }

    /// Whether the daemon is back after it stopped unexpectedly.
    fn recovered_from_crash(&self) -> bool {
        false
    }

    /// The agents on this computer that 協作 hands tasks to.
    async fn agents(&self) -> Result<Vec<HostAgent>, ApiError> {
        Ok(Vec::new())
    }

    /// Changes an agent as the app's settings do.
    async fn update_agent(&self, update: UpdateHostAgent) -> Result<HostAgent, ApiError> {
        Err(ApiError::not_found("worker", update.agent))
    }

    fn view(&self) -> Result<View, ApiError> {
        Ok(View {
            crew: self.crew()?,
            home: self.home(),
            claude: self.account_models(),
            crew2: false,
            crew3: false,
            crew4: false,
            codex: false,
        })
    }
}

/// No crew to show: for tests of what does not read it.
#[cfg(test)]
pub(crate) struct NoCrews {
    events: broadcast::Sender<cm_proto::Event>,
    answered: broadcast::Sender<String>,
}

#[cfg(test)]
impl Default for NoCrews {
    fn default() -> Self {
        Self {
            events: broadcast::channel(1).0,
            answered: broadcast::channel(1).0,
        }
    }
}

#[cfg(test)]
#[async_trait]
impl Crews for NoCrews {
    fn crew(&self) -> Result<Arc<Crew>, ApiError> {
        Err(ApiError::internal("no crew").with_param("reason", "crew_unreadable"))
    }

    fn home(&self) -> PathBuf {
        PathBuf::from("/Users/nobody")
    }

    async fn shared_folders(&self) -> Result<Vec<SharedFolder>, ApiError> {
        Ok(Vec::new())
    }

    async fn give_folder(&self, _give: GiveCrewFolder) -> Result<(), ApiError> {
        Err(ApiError::not_found("folder", "?"))
    }

    async fn host_usage(&self) -> Result<HostUsage, ApiError> {
        Err(ApiError::internal("no computer"))
    }

    async fn choices(&self, _worker: &TeamMemberRef) -> Result<CrewChoices, ApiError> {
        Ok(CrewChoices::default())
    }

    fn events(&self) -> broadcast::Receiver<cm_proto::Event> {
        self.events.subscribe()
    }

    fn answered(&self) -> broadcast::Receiver<String> {
        self.answered.subscribe()
    }
}
