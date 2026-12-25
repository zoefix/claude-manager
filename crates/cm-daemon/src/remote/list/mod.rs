//! An account's list for the phones (remote.md, 對話列表): what it is made of ([`Lists`], the
//! daemon's in [`daemon`]), how the computer's sidebar rules turn that into what a phone reads
//! ([`build`]), the pages it comes in ([`pages`]), and the revisions and changes that keep a
//! phone's copy current ([`feed`]), and the same titles wherever else a phone sees a conversation
//! ([`names`]). The methods are in `remote/api/list/`.

pub(crate) mod build;
pub(crate) mod daemon;
pub(crate) mod diff;
pub(crate) mod feed;
mod follow;
pub(crate) mod names;
pub(crate) mod pages;
mod projects;
mod tasks;
pub(crate) mod words;

#[cfg(test)]
mod parity_tests;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use async_trait::async_trait;
use cm_chat_proto::desktop::DesktopRunningTask;
use cm_chat_proto::{ChatListEntry, InstanceId};
use cm_proto::{
    ApiError, ConversationDeleted, ConversationIndex, ConversationLabel, IndexedConversation,
};
use tokio::sync::broadcast;

/// What an account's list is made of, read at one time.
#[derive(Debug, Clone)]
pub(crate) struct ListParts {
    /// The account's conversations, its projects in the person's order, sub-session links.
    pub(crate) index: ConversationIndex,
    /// Titles and pins, the pinned first in the order they were pinned.
    pub(crate) labels: Vec<ConversationLabel>,
    /// The account's conversations the daemon runs now, as `chat.list` gives them.
    pub(crate) live: Vec<ChatListEntry>,
    /// Sessions a phone started that the daemon runs.
    pub(crate) from_phone: HashSet<String>,
    /// What each running conversation runs on the side, oldest first.
    pub(crate) tasks: HashMap<String, Vec<DesktopRunningTask>>,
    /// The accounts' own folders (「這臺電腦」).
    pub(crate) workspaces: Vec<String>,
    /// Conversations the daemon runs that the index has not read yet, added to it: they go
    /// first, as a new tab does at the computer.
    pub(crate) fresh: HashSet<String>,
}

/// What an account's conversations are called by, read at one time.
#[derive(Debug, Clone)]
pub(crate) struct TitleParts {
    pub(crate) conversations: Vec<IndexedConversation>,
    pub(crate) labels: Vec<ConversationLabel>,
    /// The accounts' own folders (「這臺電腦」).
    pub(crate) workspaces: Vec<String>,
}

/// Whether the account's Linux runs, for what needs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Running {
    Yes,
    Starting,
    No,
}

/// What the list needs of the computer; the daemon's is [`daemon::DaemonLists`].
#[async_trait]
pub(crate) trait Lists: Send + Sync {
    async fn read(&self, account: InstanceId) -> Result<ListParts, ApiError>;
    /// What its conversations are called by; not a read of the lists', whose notices of what
    /// changed stay theirs.
    async fn titles(&self, account: InstanceId) -> Result<TitleParts, ApiError>;
    /// The person's own title, or none for the automatic one.
    async fn rename(
        &self,
        account: InstanceId,
        session: &str,
        title: Option<String>,
    ) -> Result<(), ApiError>;
    async fn pin(&self, account: InstanceId, session: &str, pinned: bool) -> Result<(), ApiError>;
    /// The projects' paths in the person's order; none goes back to the order of activity.
    async fn arrange(&self, account: InstanceId, projects: Vec<String>) -> Result<(), ApiError>;
    /// As `conversations.delete`.
    async fn delete(
        &self,
        account: InstanceId,
        session: &str,
        stop: bool,
    ) -> Result<ConversationDeleted, ApiError>;
    fn running(&self, account: InstanceId) -> Option<Running>;
    /// The account another account's name stands for, as the daemon names its accounts.
    async fn account_named(&self, name: &str) -> Option<InstanceId>;
    /// This computer's user's home folder, written as `~` in what a phone is shown.
    fn home(&self) -> PathBuf;
    /// Accounts whose list may have changed.
    fn changes(&self) -> broadcast::Receiver<InstanceId>;
    /// Accounts whose titles may have changed: which conversations there are and how they read,
    /// the person's names, the accounts' own folders. Not what the conversations are doing.
    fn title_changes(&self) -> broadcast::Receiver<InstanceId>;
}
