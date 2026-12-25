//! [`Lists`] over the daemon: the same index, labels, links and project order the app's sidebar
//! reads (`conversations.index`, `conversations.labels`), the conversations the chat service runs,
//! what they run on the side, and the accounts' own folders; changes through the same handlers
//! the app calls, so the app's sidebar follows at once through their events.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;

use async_trait::async_trait;
use cm_chat_proto::InstanceId;
use cm_proto::{
    ApiError, ArrangeProjects, ConversationDeleted, DeleteConversation, ErrorCode,
    IndexedConversation, InstanceState, InstanceTarget, PinConversation, RenameConversation,
};
use tokio::sync::broadcast;

use super::{ListParts, Lists, Running, TitleParts};
use crate::daemon::Daemon;

/// How long a list waits while the daemon starts and cannot yet tell 協作's conversations.
const STARTING_WAIT: Duration = Duration::from_secs(10);

pub(crate) struct DaemonLists {
    daemon: OnceLock<Weak<Daemon>>,
    home: PathBuf,
    changes: broadcast::Sender<InstanceId>,
    title_changes: broadcast::Sender<InstanceId>,
}

fn model(account: InstanceId) -> cm_model::InstanceId {
    cm_model::InstanceId::from(account.as_uuid())
}

fn chat_id(account: cm_model::InstanceId) -> InstanceId {
    InstanceId::from(account.as_uuid())
}

fn target(account: InstanceId) -> InstanceTarget {
    InstanceTarget {
        instance: account.to_string(),
    }
}

impl DaemonLists {
    pub(crate) fn new(home: PathBuf) -> Self {
        Self {
            daemon: OnceLock::new(),
            home,
            changes: broadcast::channel(256).0,
            title_changes: broadcast::channel(256).0,
        }
    }

    /// Called once the daemon exists; follows what the lists and the titles are made of.
    pub(crate) fn bind(self: &Arc<Self>, daemon: &Arc<Daemon>) {
        let _ = self.daemon.set(Arc::downgrade(daemon));
        super::follow::follow(daemon, self.changes.clone(), self.title_changes.clone());
    }

    fn daemon(&self) -> Result<Arc<Daemon>, ApiError> {
        self.daemon
            .get()
            .and_then(Weak::upgrade)
            .ok_or_else(|| ApiError::internal("the daemon is stopping"))
    }
}

/// The accounts' own folders.
async fn workspaces(daemon: &Daemon) -> Result<Vec<String>, ApiError> {
    Ok(crate::handlers::folders::list(daemon)
        .await?
        .into_iter()
        .filter(|folder| folder.workspace_of.is_some())
        .map(|folder| folder.path)
        .collect())
}

/// A conversation the daemon runs that the index has not read yet, placed as the index places
/// one.
fn fresh_entry(
    entry: &cm_chat_proto::ChatListEntry,
    rules: &cm_conversations::Rules,
) -> IndexedConversation {
    let place = rules.place(&entry.project);
    IndexedConversation {
        session: entry.chat.session.clone(),
        provider: cm_proto::provider::known(entry.provider).unwrap_or_default(),
        project: place.project,
        cwd: place.cwd,
        worktree: entry.worktree.clone().or(place.worktree),
        title: Some(entry.title.clone()),
        is_title_custom: false,
        prompt: None,
        is_paste_only: false,
        created_at: Some(entry.updated_at),
        updated_at: entry.updated_at,
        parent: entry.parent.clone(),
        given_title: None,
        origin: None,
        is_open: true,
        is_headless: entry.is_headless,
    }
}

#[async_trait]
impl Lists for DaemonLists {
    async fn read(&self, account: InstanceId) -> Result<ListParts, ApiError> {
        #[cfg(all(feature = "fake", unix))]
        crate::testing::note_read(crate::testing::ListRead::PhoneList);
        let daemon = self.daemon()?;
        if !daemon.chat.hidden.until_told(STARTING_WAIT).await {
            return Err(ApiError::new(ErrorCode::Busy, "Claude Manager is starting"));
        }
        let instance = crate::resolve::instance(&daemon, &account.to_string()).await?;
        // What the app's windows were told stays theirs, and the lists' is the lists' own: each
        // hears of what the other read first.
        let mut index = crate::conversations::index_for_lists(&daemon, target(account)).await?;
        let labels = crate::conversations::labels(&daemon, target(account))
            .await?
            .labels;
        let live = daemon.chat.live_list(account);
        let indexed: HashSet<&str> = index
            .conversations
            .iter()
            .map(|conversation| conversation.session.as_str())
            .collect();
        let unread: Vec<&cm_chat_proto::ChatListEntry> = live
            .iter()
            .filter(|entry| !indexed.contains(entry.chat.session.as_str()))
            .collect();
        let mut fresh = HashSet::new();
        if !unread.is_empty() {
            let rules = crate::sharing::conversation_rules(&daemon, &instance).await?;
            let added: Vec<IndexedConversation> = unread
                .iter()
                .map(|entry| fresh_entry(entry, &rules))
                .collect();
            fresh.extend(added.iter().map(|added| added.session.clone()));
            index.conversations.splice(0..0, added);
        }
        let hosts = daemon
            .chat_hosts
            .list(
                Some(instance.id),
                crate::chat_host::handlers::accounts(&daemon),
            )
            .await;
        // A phone's while the computer runs it for the phone, as the app's sidebar tells it.
        let from_phone = hosts
            .iter()
            .filter(|host| crate::chat::is_from_phone(&host.record))
            .filter_map(|host| {
                let chat = host.chat.as_ref()?;
                host.runs_conversation(&chat.session)
                    .then(|| chat.session.clone())
            })
            .collect();
        let tasks: HashMap<String, Vec<_>> = daemon
            .chat
            .running_tasks(account)
            .into_iter()
            .map(|running| (running.chat.session, running.tasks))
            .collect();
        let workspaces = workspaces(&daemon).await?;
        Ok(ListParts {
            index,
            labels,
            live,
            from_phone,
            tasks,
            workspaces,
            fresh,
        })
    }

    async fn titles(&self, account: InstanceId) -> Result<TitleParts, ApiError> {
        #[cfg(all(feature = "fake", unix))]
        crate::testing::note_read(crate::testing::ListRead::Titles);
        let daemon = self.daemon()?;
        let index = crate::conversations::index_for_titles(&daemon, target(account)).await?;
        let labels = crate::conversations::labels(&daemon, target(account))
            .await?
            .labels;
        Ok(TitleParts {
            conversations: index.conversations,
            labels,
            workspaces: workspaces(&daemon).await?,
        })
    }

    async fn rename(
        &self,
        account: InstanceId,
        session: &str,
        title: Option<String>,
    ) -> Result<(), ApiError> {
        let daemon = self.daemon()?;
        let rename = RenameConversation {
            instance: account.to_string(),
            session: session.to_owned(),
            title,
        };
        crate::conversations::rename(&daemon, rename).await?;
        Ok(())
    }

    async fn pin(&self, account: InstanceId, session: &str, pinned: bool) -> Result<(), ApiError> {
        let daemon = self.daemon()?;
        let pin = PinConversation {
            instance: account.to_string(),
            session: session.to_owned(),
            pinned,
        };
        crate::conversations::pin(&daemon, pin).await?;
        Ok(())
    }

    async fn arrange(&self, account: InstanceId, projects: Vec<String>) -> Result<(), ApiError> {
        let daemon = self.daemon()?;
        let arrange = ArrangeProjects {
            instance: account.to_string(),
            projects,
        };
        crate::conversations::arrange_projects(&daemon, arrange).await
    }

    async fn delete(
        &self,
        account: InstanceId,
        session: &str,
        stop: bool,
    ) -> Result<ConversationDeleted, ApiError> {
        let daemon = self.daemon()?;
        let delete = DeleteConversation {
            instance: account.to_string(),
            session: session.to_owned(),
            stop,
        };
        crate::conversations::delete(&daemon, delete).await
    }

    fn running(&self, account: InstanceId) -> Option<Running> {
        let daemon = self.daemon().ok()?;
        let handle = daemon.instances.get(model(account))?;
        Some(handle.with_status(|status| match status.state {
            InstanceState::Running => Running::Yes,
            InstanceState::Starting { .. } => Running::Starting,
            _ => Running::No,
        }))
    }

    async fn account_named(&self, name: &str) -> Option<InstanceId> {
        let daemon = self.daemon().ok()?;
        let instances = daemon
            .store
            .call(|store| store.list_instances())
            .await
            .ok()?;
        instances
            .into_iter()
            .find(|instance| instance.name.as_str() == name)
            .map(|instance| chat_id(instance.id))
    }

    fn home(&self) -> PathBuf {
        self.home.clone()
    }

    fn changes(&self) -> broadcast::Receiver<InstanceId> {
        self.changes.subscribe()
    }

    fn title_changes(&self) -> broadcast::Receiver<InstanceId> {
        self.title_changes.subscribe()
    }
}
