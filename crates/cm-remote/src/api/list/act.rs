//! What a phone may change in an account's list, as the computer's own menus do. Each goes
//! through the same store and rules as the computer's, so its list follows at once; what it
//! changed comes back on `list.watch`.

use std::fmt;

use cm_chat_proto::{ChatRef, InstanceId, PermissionModeId, Provider, StartChat};
use serde::{Deserialize, Serialize};

use crate::api::chat::NewWorktree;
use crate::redact::Length;

/// `list.rename`: the person's own title for a conversation; an empty one, or only blanks, goes
/// back to the automatic one. Claude Code's files are not touched. `Debug` leaves the title out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RenameChat {
    pub chat: ChatRef,
    /// At most [`MAX_CONVERSATION_TITLE_CHARS`](crate::api::limits::MAX_CONVERSATION_TITLE_CHARS)
    /// characters, no control characters.
    pub title: String,
}

impl fmt::Debug for RenameChat {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RenameChat")
            .field("chat", &self.chat)
            .field("title", &Length(self.title.len()))
            .finish()
    }
}

/// `list.pin`: to the top of the account's list, after those pinned before it, or back to its
/// project. A sub-session keeps its place under its conversation: pinning one is refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PinChat {
    pub chat: ChatRef,
    pub pinned: bool,
}

/// `list.moveProject`: one place up or down among the projects the phone shows (those of
/// `background`'s list); the order becomes the person's own, as dragging one at the computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MoveProject {
    pub account: InstanceId,
    /// A [`ListProject::id`](super::ListProject::id).
    pub project: String,
    pub direction: ProjectMove,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub background: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProjectMove {
    Up,
    Down,
}

/// `list.resetOrder`: the projects go back to the order of their latest activity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResetProjectOrder {
    pub account: InstanceId,
}

/// `list.delete`: a conversation goes for good, as the computer's 「刪除對話…」: its record and
/// what belongs to it alone, in this computer's copy and in the account's Linux, with its title,
/// pin and sub-session links. Its sub-sessions stay, as conversations of their own; a worktree
/// it worked in stays. It needs the account's Linux running (`accountStopped` otherwise, as the
/// computer's menu is off then) and refuses with `chatOpen` where it is open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeleteChat {
    pub chat: ChatRef,
    /// The person confirmed, told that it cannot be undone. Without it the request is refused
    /// with `invalid{confirm}`.
    pub confirm: bool,
    /// The person agreed to end it where this account's Linux runs it (`chatOpen{linux}`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stop: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatDeleted {
    /// Its record and the files that belonged to it alone.
    #[serde(default)]
    pub removed: u32,
    /// Conversations forked from it still need it: it is off the list for now, and goes for good
    /// once they are gone too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_kept_for_forks: bool,
}

/// `list.start`: a new conversation in a project, as the computer's 「在這裡開始新對話」, its first
/// message `text`; otherwise as `chat.start`, which names a folder of `folder.list` instead. The
/// project's folder must still be one the account may start in; never one only in Linux.
/// `Debug` leaves the text out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartInProject {
    pub account: InstanceId,
    /// A [`ListProject::id`](super::ListProject::id).
    pub project: String,
    pub key: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<PermissionModeId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confirm_dangerous: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Start in a worktree of the project, as `chat.start`'s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<NewWorktree>,
    /// Whom it is with, as `chat.start`'s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<Provider>,
}

impl StartInProject {
    /// The chat contract's request, once the computer has found the folder the id names.
    /// `worktree` is not in it: the computer starts that itself.
    pub fn into_start_chat(self, folder: String) -> StartChat {
        StartChat {
            engine: None,
            provider: self.provider,
            instance: self.account,
            folder,
            key: self.key,
            text: self.text,
            images: self.images,
            mode: self.mode,
            confirm_dangerous: self.confirm_dangerous,
            model: self.model,
            effort: None,
            worktree: None,
            worktree_start: None,
            host: None,
            resume: None,
            size: None,
            parent: None,
        }
    }
}

impl fmt::Debug for StartInProject {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StartInProject")
            .field("account", &self.account)
            .field("project", &self.project)
            .field("key", &self.key)
            .field("text", &Length(self.text.len()))
            .field("images", &self.images.len())
            .field("mode", &self.mode)
            .field("confirm_dangerous", &self.confirm_dangerous)
            .field("model", &self.model)
            .field("worktree", &self.worktree)
            .field("provider", &self.provider)
            .finish()
    }
}
