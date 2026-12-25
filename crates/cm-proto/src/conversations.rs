//! Conversation sync (`docs/conversation-sync.md`): where a conversation is open and where it
//! started.

use cm_model::InstanceId;
use serde::{Deserialize, Serialize};

/// Most sessions one `conversations.origins` asks about.
pub const MAX_ORIGIN_QUERY: usize = 1000;

/// One conversation, by its Claude Code session id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConversationTarget {
    pub session: String,
}

/// A place a conversation is open right now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct OpenConversation {
    /// The account; absent for this computer's own Claude Code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub instance: Option<InstanceId>,
    /// Answering right now rather than waiting for the person.
    pub busy: bool,
    /// Held by the Claude Code of the account's Claude Desktop (桌面版).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub desktop: bool,
}

/// Asks where these conversations started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConversationOriginsQuery {
    pub sessions: Vec<String>,
}

/// A conversation an account started; one this computer started is not listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ConversationOrigin {
    pub session: String,
    pub instance: InstanceId,
}

/// Whether an account's Linux sees the shared conversations right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ConversationSyncState {
    /// Turned off, for this account or for every account.
    Off,
    Syncing,
    /// Linux does not run; the conversations are synced again when it starts.
    Stopped,
    /// Linux runs without the shared conversations and uses only its own for now.
    Failed,
}

/// What went wrong, for clients to explain in their own words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ConversationSyncProblem {
    /// This computer's conversation folder, or the account's own, cannot be used.
    FolderUnavailable,
    /// Linux could not mount the shared conversations.
    NotMounted,
    /// Some conversations Linux kept on its own disk were not moved in yet; it tries again
    /// at the next start. Sync itself works.
    MigrationIncomplete,
}

/// One account's conversation sync, as `conversations.status` answers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ConversationSyncStatus {
    pub instance: InstanceId,
    pub state: ConversationSyncState,
    /// Project folders the account's Linux shows: those from this computer's conversations it
    /// may use, and its own. `null` while it cannot be counted.
    pub projects: Option<u32>,
    /// What went wrong, in plain words with the detail; `null` when nothing did.
    pub error: Option<String>,
    /// The kind of problem `error` describes.
    pub problem: Option<ConversationSyncProblem>,
}

/// Most characters in a title the person gives a conversation.
pub const MAX_CONVERSATION_TITLE: usize = 200;

/// What the app keeps about one conversation beside Claude Code's own files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ConversationLabel {
    pub session: String,
    /// The person's own title; absent while the automatic one applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub title: Option<String>,
    pub pinned: bool,
}

/// An account's conversation titles and pins; the `conversations.labels` event carries the
/// whole list after every change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ConversationLabels {
    pub instance: InstanceId,
    /// Pinned ones first, in the order they were pinned; then the others.
    pub labels: Vec<ConversationLabel>,
}

/// Gives a conversation the person's own title; none, or only blanks, goes back to the
/// automatic one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RenameConversation {
    pub instance: String,
    pub session: String,
    #[serde(default)]
    pub title: Option<String>,
}

/// Pins a conversation to the top of the account's list, or unpins it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PinConversation {
    pub instance: String,
    pub session: String,
    pub pinned: bool,
}

/// Deletes a conversation for good.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeleteConversation {
    pub instance: String,
    pub session: String,
    /// The person agreed to end the conversation where this account's Linux still runs it.
    #[serde(default)]
    pub stop: bool,
}

/// What deleting a conversation removed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ConversationDeleted {
    /// Its record and the files that belong to it alone, on this computer and in Linux.
    pub removed: u32,
    /// Conversations forked from it still need it: it is off the list for now, and goes for good
    /// once they are gone too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_kept_for_forks: bool,
}

/// Goes on with a conversation in the account's Claude Desktop (桌面版), which is open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContinueInDesktop {
    pub instance: String,
    pub session: String,
    /// The person agreed to stop what the conversation still does in the account.
    #[serde(default)]
    pub stop: bool,
}

/// How handing a conversation to Claude Desktop went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ContinuedInDesktop {
    pub answer: DesktopAnswer,
}

/// What Claude Desktop made of a conversation it was handed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DesktopAnswer {
    /// It has the conversation open.
    Opened,
    /// Nobody is signed in to it, or it could not ask who is.
    NotSignedIn,
    /// Its sign-in has expired.
    SignInExpired,
    /// The way it is signed in may not take this conversation up.
    Refused,
    /// It found no record of the conversation.
    NoRecord,
    /// It found the conversation at work elsewhere in the account.
    AtWork,
    /// It asked the person whether to go on there, and they said no.
    Declined,
    /// It could not for some other reason.
    Failed,
    /// It quit before it said anything.
    Closed,
    /// It said nothing in time.
    Silent,
}
