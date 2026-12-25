use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::id::ChatRef;
use crate::item::ChatItem;
use crate::provider::Provider;
use crate::status::{ChatControls, ChatStatus, QueuedMessage};

/// One change to a conversation, numbered from 1 for each `epoch` of its log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatEvent {
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub seq: u64,
    pub at: Timestamp,
    #[serde(deserialize_with = "crate::lenient::or_unknown")]
    pub body: ChatEventBody,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ChatEventBody {
    ItemAdded {
        item: ChatItem,
    },
    /// The whole item, replacing the one with its id.
    ItemChanged {
        item: ChatItem,
    },
    /// A streamed piece of an assistant or thinking item; apply only a `seq` newer than the item.
    TextAppended {
        id: String,
        text: String,
    },
    StatusChanged {
        status: ChatStatus,
    },
    ControlsChanged {
        controls: ChatControls,
    },
    QueueChanged {
        #[serde(default)]
        queue: Vec<QueuedMessage>,
    },
    /// `/clear`: the same `claude` goes on as the conversation `next`, and this log ends.
    Cleared {
        next: ChatRef,
    },
    Ended {
        reason: ChatEndReason,
    },
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ChatEndReason {
    /// Its `claude` ended.
    Exited,
    /// The bridge or `claude` failed to start, or ended abnormally.
    Failed,
    /// The CLI or its plugin is a version the chat cannot follow.
    Unsupported,
    #[serde(other)]
    Unknown,
}

/// `chat.events`: what an open conversation added, about every 100 ms. Empty `events` with a
/// later `next` means the batch was too large: fetch it with `chat.open` and `after`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatEventBatch {
    pub chat: ChatRef,
    pub epoch: String,
    #[serde(default)]
    pub events: Vec<ChatEvent>,
    /// The `seq` the next event will get.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub next: u64,
}

/// A conversation as it stands, built from the daemon's state rather than replayed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatSnapshot {
    pub chat: ChatRef,
    /// Whose agent it is with; absent for Claude.
    #[serde(default, skip_serializing_if = "Provider::is_claude")]
    #[cfg_attr(feature = "ts", ts(as = "Option<Provider>", optional))]
    pub provider: Provider,
    pub epoch: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub next: u64,
    pub title: String,
    pub cwd: String,
    pub status: ChatStatus,
    #[serde(default)]
    pub controls: ChatControls,
    #[serde(default)]
    pub queue: Vec<QueuedMessage>,
    /// The newest items, and every card still waiting for an answer.
    #[serde(default)]
    pub items: Vec<ChatItem>,
    /// Cursor for `chat.items`: older items exist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub earlier: Option<String>,
    /// Its own record is out of reach, and this comes from what the computer kept of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub kept: Option<KeptCopy>,
}

/// What a computer kept of a conversation, to be read while its own record is out of reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct KeptCopy {
    /// What was said later is not in it.
    pub until: Timestamp,
    /// Nor is how the conversation began, for which there was no room.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_cut: bool,
}

/// `chat.open`: the events after `after` when the daemon still has them in `epoch`, else a
/// snapshot. Also registers this connection as one of the conversation's viewers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenChat {
    pub chat: ChatRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub epoch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional, type = "number"))]
    pub after: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ChatOpened {
    Events {
        #[serde(default)]
        events: Vec<ChatEvent>,
        #[cfg_attr(feature = "ts", ts(type = "number"))]
        next: u64,
        /// More events follow than one page holds: open again with `after`.
        #[serde(default)]
        has_later: bool,
    },
    Snapshot(Box<ChatSnapshot>),
    #[serde(other)]
    Unknown,
}

/// `chat.close`: this connection stops following the conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloseChat {
    pub chat: ChatRef,
}
