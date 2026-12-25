//! Accounts' lists a test sets out, changed as the daemon's handlers would change them.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use cm_chat_proto::InstanceId;
use cm_proto::{
    ApiError, ConversationDeleted, ConversationIndex, ConversationIndexSource, ConversationLabel,
    ErrorCode, IndexedConversation, IndexedProject,
};
use jiff::Timestamp;
use tokio::sync::{Notify, broadcast};

use crate::remote::list::feed::ListFeeds;
use crate::remote::list::{ListParts, Lists, Running, TitleParts};

pub(crate) const HOME: &str = "/Users/someone";

#[derive(Default)]
struct State {
    parts: HashMap<InstanceId, ListParts>,
    running: HashMap<InstanceId, Running>,
    names: HashMap<String, InstanceId>,
    /// What the test had it refuse a delete with.
    refusal: Option<ApiError>,
    /// Whatever is deleted has forks that need it.
    are_forked: bool,
    calls: Vec<String>,
    reads: usize,
    /// Holds the next read until the test lets it go.
    pause: Option<Arc<Pause>>,
}

/// A read held: `entered` once it started, and it goes on at `release`.
#[derive(Default)]
pub(crate) struct Pause {
    pub(crate) entered: Notify,
    pub(crate) release: Notify,
}

pub(crate) struct FakeLists {
    state: Mutex<State>,
    changes: broadcast::Sender<InstanceId>,
}

impl Default for FakeLists {
    fn default() -> Self {
        Self {
            state: Mutex::default(),
            changes: broadcast::channel(64).0,
        }
    }
}

/// An empty list of `account`, read just now.
pub(crate) fn parts(account: InstanceId) -> ListParts {
    ListParts {
        index: ConversationIndex {
            instance: cm_model::InstanceId::from(account.as_uuid()),
            source: ConversationIndexSource::Live,
            projects: Vec::new(),
            conversations: Vec::new(),
            is_arranged: false,
            is_partial: false,
            read_at: Timestamp::now(),
        },
        labels: Vec::new(),
        live: Vec::new(),
        from_phone: HashSet::new(),
        tasks: HashMap::new(),
        workspaces: Vec::new(),
        fresh: HashSet::new(),
    }
}

/// A conversation of `project`, updated `at` seconds into the test.
pub(crate) fn conversation(session: &str, project: &str, at: i64) -> IndexedConversation {
    let at = Timestamp::from_second(1_800_000_000 + at).expect("a time");
    IndexedConversation {
        session: session.to_owned(),
        provider: cm_model::Provider::Claude,
        project: project.to_owned(),
        cwd: project.to_owned(),
        worktree: None,
        title: None,
        is_title_custom: false,
        prompt: Some(format!("about {session}")),
        is_paste_only: false,
        created_at: Some(at),
        updated_at: at,
        parent: None,
        given_title: None,
        origin: None,
        is_open: false,
        is_headless: false,
    }
}

/// The projects of `conversations`, newest activity first, as the index lists them unarranged.
pub(crate) fn projects_of(conversations: &[IndexedConversation]) -> Vec<IndexedProject> {
    let mut projects: Vec<IndexedProject> = Vec::new();
    for conversation in conversations {
        match projects
            .iter_mut()
            .find(|project| project.path == conversation.project)
        {
            Some(project) => {
                project.updated_at = project.updated_at.max(conversation.updated_at);
                project.conversations += 1;
            }
            None => projects.push(IndexedProject {
                path: conversation.project.clone(),
                is_linux_only: false,
                updated_at: conversation.updated_at,
                conversations: 1,
            }),
        }
    }
    projects.sort_by_key(|project| std::cmp::Reverse(project.updated_at));
    projects
}

impl FakeLists {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sets `account`'s list out, its Linux running, and says it changed.
    pub(crate) fn set(&self, account: InstanceId, parts: ListParts) {
        {
            let mut state = self.state();
            state.parts.insert(account, parts);
            state.running.entry(account).or_insert(Running::Yes);
        }
        let _ = self.changes.send(account);
    }

    pub(crate) fn change(&self, account: InstanceId, change: impl FnOnce(&mut ListParts)) {
        {
            let mut state = self.state();
            if let Some(parts) = state.parts.get_mut(&account) {
                change(parts);
            }
        }
        let _ = self.changes.send(account);
    }

    /// As [`Self::change`], without saying so, as a change only a later read finds.
    pub(crate) fn change_quietly(&self, account: InstanceId, change: impl FnOnce(&mut ListParts)) {
        if let Some(parts) = self.state().parts.get_mut(&account) {
            change(parts);
        }
    }

    /// Holds the next read until the test releases it.
    pub(crate) fn pause_next_read(&self) -> Arc<Pause> {
        let pause = Arc::new(Pause::default());
        self.state().pause = Some(Arc::clone(&pause));
        pause
    }

    pub(crate) fn set_running(&self, account: InstanceId, running: Running) {
        self.state().running.insert(account, running);
    }

    pub(crate) fn name(&self, name: &str, account: InstanceId) {
        self.state().names.insert(name.to_owned(), account);
    }

    pub(crate) fn refuse_deletes(&self, refusal: Option<ApiError>) {
        self.state().refusal = refusal;
    }

    /// From now on whatever is deleted has forks that need it still.
    pub(crate) fn fork_all(&self) {
        self.state().are_forked = true;
    }

    pub(crate) fn calls(&self) -> Vec<String> {
        self.state().calls.clone()
    }

    pub(crate) fn reads(&self) -> usize {
        self.state().reads
    }

    pub(crate) fn feeds(self: &Arc<Self>) -> Arc<ListFeeds> {
        ListFeeds::new(Arc::clone(self) as Arc<dyn Lists>)
    }

    fn act(
        &self,
        account: InstanceId,
        call: String,
        change: impl FnOnce(&mut ListParts),
    ) -> Result<(), ApiError> {
        {
            let mut state = self.state();
            state.calls.push(call);
            let parts = state
                .parts
                .get_mut(&account)
                .ok_or_else(|| ApiError::not_found("instance", "?"))?;
            change(parts);
        }
        let _ = self.changes.send(account);
        Ok(())
    }
}

fn label<'a>(parts: &'a mut ListParts, session: &str) -> &'a mut ConversationLabel {
    let at = match parts
        .labels
        .iter()
        .position(|label| label.session == session)
    {
        Some(at) => at,
        None => {
            parts.labels.push(ConversationLabel {
                session: session.to_owned(),
                title: None,
                pinned: false,
            });
            parts.labels.len() - 1
        }
    };
    &mut parts.labels[at]
}

#[async_trait]
impl Lists for FakeLists {
    async fn read(&self, account: InstanceId) -> Result<ListParts, ApiError> {
        let pause = self.state().pause.take();
        if let Some(pause) = pause {
            pause.entered.notify_one();
            pause.release.notified().await;
        }
        let mut state = self.state();
        state.reads += 1;
        state
            .parts
            .get(&account)
            .cloned()
            .ok_or_else(|| ApiError::not_found("instance", "?"))
    }

    /// Not counted among the reads, nor held by a pause: those are the lists'.
    async fn titles(&self, account: InstanceId) -> Result<TitleParts, ApiError> {
        let state = self.state();
        let parts = state
            .parts
            .get(&account)
            .ok_or_else(|| ApiError::not_found("instance", "?"))?;
        Ok(TitleParts {
            conversations: parts.index.conversations.clone(),
            labels: parts.labels.clone(),
            workspaces: parts.workspaces.clone(),
        })
    }

    async fn rename(
        &self,
        account: InstanceId,
        session: &str,
        title: Option<String>,
    ) -> Result<(), ApiError> {
        let call = format!("rename {session} {title:?}");
        self.act(account, call, |parts| label(parts, session).title = title)
    }

    async fn pin(&self, account: InstanceId, session: &str, pinned: bool) -> Result<(), ApiError> {
        self.act(account, format!("pin {session} {pinned}"), |parts| {
            let mut kept = label(parts, session).clone();
            kept.pinned = pinned;
            parts.labels.retain(|label| label.session != session);
            // A new pin goes after those pinned before it.
            let at = parts.labels.iter().filter(|label| label.pinned).count();
            parts.labels.insert(at, kept);
        })
    }

    async fn arrange(&self, account: InstanceId, projects: Vec<String>) -> Result<(), ApiError> {
        self.act(account, format!("arrange {projects:?}"), |parts| {
            let index = &mut parts.index;
            index.is_arranged = !projects.is_empty();
            if projects.is_empty() {
                index
                    .projects
                    .sort_by_key(|project| std::cmp::Reverse(project.updated_at));
            } else {
                index.projects.sort_by_key(|project| {
                    projects
                        .iter()
                        .position(|path| *path == project.path)
                        .unwrap_or(usize::MAX)
                });
            }
        })
    }

    async fn delete(
        &self,
        account: InstanceId,
        session: &str,
        stop: bool,
    ) -> Result<ConversationDeleted, ApiError> {
        let refusal = self.state().refusal.clone();
        if let Some(refusal) = refusal {
            self.state().calls.push(format!("refused delete {session}"));
            return Err(refusal);
        }
        self.act(account, format!("delete {session} {stop}"), |parts| {
            parts
                .index
                .conversations
                .retain(|conversation| conversation.session != session);
            parts.labels.retain(|label| label.session != session);
        })?;
        let is_kept_for_forks = self.state().are_forked;
        Ok(ConversationDeleted {
            removed: if is_kept_for_forks { 0 } else { 2 },
            is_kept_for_forks,
        })
    }

    fn running(&self, account: InstanceId) -> Option<Running> {
        self.state().running.get(&account).copied()
    }

    async fn account_named(&self, name: &str) -> Option<InstanceId> {
        self.state().names.get(name).copied()
    }

    fn home(&self) -> PathBuf {
        PathBuf::from(HOME)
    }

    fn changes(&self) -> broadcast::Receiver<InstanceId> {
        self.changes.subscribe()
    }

    fn title_changes(&self) -> broadcast::Receiver<InstanceId> {
        self.changes.subscribe()
    }
}

/// The daemon's refusal of a delete of a conversation open at `place`.
pub(crate) fn in_use(place: &str) -> ApiError {
    ApiError::new(ErrorCode::ConversationInUse, "the conversation is open")
        .with_param("place", place)
}
