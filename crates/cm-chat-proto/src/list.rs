use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::event::KeptCopy;
use crate::id::{ChatRef, InstanceId};
use crate::item::{ChatItem, ImageType};
use crate::provider::Provider;
use crate::status::{ChatNeed, ConversationState};

/// `chat.list`: every open conversation, and a page of the recent ones.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChatListQuery {
    /// One account's; every account's without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub instance: Option<InstanceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cursor: Option<String>,
    /// Recent conversations per page: [`crate::limits::LIST_PAGE`] by default, at most
    /// [`crate::limits::MAX_LIST_PAGE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatListPage {
    /// All open conversations, never paged: the only ones that can need the person.
    #[serde(default)]
    pub live: Vec<ChatListEntry>,
    /// By `updatedAt`, newest first.
    #[serde(default)]
    pub recent: Vec<ChatListEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatListEntry {
    pub chat: ChatRef,
    /// Whose agent it is with; absent for Claude.
    #[serde(default, skip_serializing_if = "Provider::is_claude")]
    #[cfg_attr(feature = "ts", ts(as = "Option<Provider>", optional))]
    pub provider: Provider,
    pub title: String,
    pub project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub worktree: Option<String>,
    pub updated_at: Timestamp,
    pub state: ConversationState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub need: Option<ChatNeed>,
    /// A turn ended that nobody has seen.
    #[serde(default)]
    pub is_unseen: bool,
    /// Its record is only in Linux: reading it needs the account running.
    #[serde(default)]
    pub is_linux_only: bool,
    /// The session it was started from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub parent: Option<String>,
    /// It only ever ran without a person at a terminal (`claude -p`, the Agent SDK): viewers
    /// hide it by default.
    #[serde(default)]
    pub is_headless: bool,
    /// The sessions the same `claude` went on from with `/clear`, oldest first, at most
    /// [`crate::limits::MAX_LIST_PREVIOUS`] (the newest): this conversation takes their place.
    /// Unlike `parent`, never a sub-session's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(as = "Option<Vec<String>>", optional))]
    pub previous: Vec<String>,
}

/// `chat.seen`: the person saw how the conversation stands, so its `isUnseen` goes, on every
/// viewer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MarkChatSeen {
    pub chat: ChatRef,
}

/// `chat.listChanged`: an open conversation's entry, whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatListChanged {
    pub entry: ChatListEntry,
}

/// `chat.items`: the page of items before `cursor` (a snapshot's or a page's `earlier`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChatItemsQuery {
    pub chat: ChatRef,
    pub cursor: String,
    /// At most [`crate::limits::MAX_PAGE_ITEMS`], which is also the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatItemsPage {
    /// Oldest first.
    #[serde(default)]
    pub items: Vec<ChatItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub earlier: Option<String>,
    /// It comes from what the computer kept, as a snapshot says of itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub kept: Option<KeptCopy>,
}

/// `chat.itemText`: more of an item's text than the item holds, from `offset` (a page's `next`,
/// or 0).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ItemTextQuery {
    pub chat: ChatRef,
    pub item: String,
    #[serde(default)]
    pub offset: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ItemTextPage {
    pub text: String,
    /// The offset of the next page; none at the end. Viewers pass it back as given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub next: Option<u32>,
}

/// `chat.image`: a piece of an image's original, from `offset` (a chunk's `next`, or 0).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChatImageQuery {
    pub chat: ChatRef,
    pub image: String,
    #[serde(default)]
    pub offset: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatImageChunk {
    pub media_type: ImageType,
    /// Base64 of at most [`crate::limits::IMAGE_CHUNK_BYTES`] bytes.
    pub data: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub next: Option<u32>,
}
