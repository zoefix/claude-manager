//! What a phone may have a conversation do beyond `chat.command`: the settings beside its model,
//! stopping a background task, finding a file to mention, going on from a copy of it, and ending
//! it. Each is done once per `key`, as a command is.

use std::fmt;

use cm_chat_proto::{ChatImage, ChatRef, ClaudeEngine, PermissionModeId};
use serde::{Deserialize, Serialize};

use crate::redact::Length;

/// `chat.setting`: one of the settings the computer's app offers beside the model. Answers
/// at once; what Claude Code makes of it comes as an outcome of the same key in the panel.
/// Needs full access.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChangeChatSetting {
    pub chat: ChatRef,
    pub key: String,
    pub action: ChatSettingAction,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum ChatSettingAction {
    Fast {
        is_on: bool,
    },
    /// One of the panel's `outputStyles`.
    OutputStyle {
        name: String,
    },
    Ultracode {
        is_on: bool,
    },
    /// Go on with another sign-in once the turn under way is over; without one, the account's
    /// setting again. Refused with `engineBlocked` when that sign-in waits for the person at the
    /// computer, changing nothing.
    Engine {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        engine: Option<ClaudeEngine>,
    },
    /// Claude Code's own `/mcp reconnect` for a server the panel lists, or `all`.
    ReconnectMcp {
        server: String,
    },
    /// One of the panel's `tiers` by its id; without one, the standard speed. Only to a computer
    /// that gave `codex`.
    Tier {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tier: Option<String>,
    },
}

/// `chat.stopTask`: stops a background task of the panel's. Answers at once; Claude Code's word
/// comes as an outcome of the same key in the panel. One it will not stop is stopped in the
/// computer's terminal. Needs to send.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StopChatTask {
    pub chat: ChatRef,
    /// A [`PanelTask::id`](super::PanelTask::id).
    pub task: String,
    pub key: String,
}

/// `chat.files`: the files of the conversation's folder whose path matches `query`, for an `@`
/// mention, as the computer's app lists them. The folder is always the conversation's own: a
/// phone names none. Needs to send.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChatFilesQuery {
    pub chat: ChatRef,
    /// What follows the `@`, at most
    /// [`MAX_FILES_QUERY_CHARS`](crate::api::limits::MAX_FILES_QUERY_CHARS); empty lists the
    /// folder's first files.
    #[serde(default)]
    pub query: String,
}

impl fmt::Debug for ChatFilesQuery {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ChatFilesQuery")
            .field("chat", &self.chat)
            .field("query", &Length(self.query.len()))
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatFiles {
    /// Paths relative to the conversation's folder, the best matches first, at most
    /// [`MAX_CHAT_FILES`](crate::api::limits::MAX_CHAT_FILES).
    #[serde(default)]
    pub files: Vec<String>,
}

impl fmt::Debug for ChatFiles {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ChatFiles")
            .field("files", &self.files.len())
            .finish()
    }
}

/// `chat.branch`: a new conversation from a copy of this one, as the computer's app makes one;
/// the copy is made from Claude Code's own record, which is only read. Needs full access, and
/// counts with `chat.start`.
///
/// `from` is a message of the person's, or one of Claude's replies. From a message, the copy
/// ends just before it, and the message comes back as the draft; from a reply, it ends before
/// the person's next message, or holds everything when there is none, and there is no draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BranchChat {
    pub chat: ChatRef,
    pub key: String,
    pub kind: BranchKind,
    /// An item's id; with `rewind` and `fork` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// The phone asked the person before the new conversation goes on in full access, as with
    /// `chat.resume`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confirm_dangerous: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BranchKind {
    /// The new conversation takes this one's place, and this one ends: going back, and editing
    /// a message to send it again. Refused with `chatOpen` where this one is open on the
    /// computer, its app's tab or its Linux's terminal, changing nothing.
    Rewind,
    /// The new conversation goes beside this one, which is not touched.
    Fork,
    /// A copy of all of it beside this one (`--fork-session`), which is not touched.
    Duplicate,
}

/// The answer to `chat.branch`: the new conversation, to open from now on, and the mode it runs
/// in, chosen as `chat.resume` chooses it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatBranched {
    pub chat: ChatRef,
    #[serde(
        default = "unknown_mode",
        deserialize_with = "crate::api::lenient::or_unknown_mode"
    )]
    pub mode: PermissionModeId,
    /// The mode the copied conversation ran in, when that is not the one this one runs in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_mode: Option<PermissionModeId>,
    /// The message to put back in the box.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<BranchDraft>,
}

fn unknown_mode() -> PermissionModeId {
    PermissionModeId::Unknown
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchDraft {
    #[serde(default)]
    pub text: String,
    /// The message was too long for an answer: `text` is its start.
    #[serde(default)]
    pub is_cut: bool,
    /// Its pictures; each id is good for one message of the new conversation, as an id
    /// `image.finish` gives. Previews are left out from the last when the answer would not fit.
    #[serde(default)]
    pub images: Vec<ChatImage>,
}

impl fmt::Debug for BranchDraft {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("BranchDraft")
            .field("text", &Length(self.text.len()))
            .field("is_cut", &self.is_cut)
            .field("images", &self.images.len())
            .finish()
    }
}

/// `chat.end`: ends a conversation the computer runs for phones (`madeFor: phone`); its record
/// stays, to take up again later. One open anywhere else is refused with `chatOpen`. Needs to
/// send.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EndChat {
    pub chat: ChatRef,
    pub key: String,
}
