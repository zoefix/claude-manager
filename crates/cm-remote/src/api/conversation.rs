use std::fmt;

use cm_chat_proto::{
    ChatAction, ChatCommand, ChatCommandResult, ChatOpened, ChatRef, InstanceId, PermissionModeId,
    Provider, SendWhen, StartChat,
};
use serde::{Deserialize, Serialize};

use super::chat::NewWorktree;
use super::error::ApiError;
use crate::channel::SubscriptionId;

/// The answer to `chat.open`, also when it is sent again after a gap: what the chat contract
/// answers, and the subscription whose events (`chat.events` batches) follow from `sequence`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatWatch {
    pub subscription: u64,
    pub sequence: u64,
    pub opened: ChatOpened,
}

impl ChatWatch {
    pub fn subscription_id(&self) -> SubscriptionId {
        SubscriptionId(self.subscription)
    }
}

/// An answer that holds nothing: `{}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Done {}

/// `folder.list`: where a new conversation of `account` may start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ListFolders {
    pub account: InstanceId,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderList {
    /// Most recently used first, at most [`MAX_FOLDERS`](super::limits::MAX_FOLDERS).
    #[serde(default)]
    pub folders: Vec<Folder>,
}

/// A folder to offer. The phone names it back by `id` alone: never by a path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    /// 1–64 of `[A-Za-z0-9_-]`, the computer's own name for it.
    pub id: String,
    pub name: String,
    /// Where it is, to show: `~/Developer`.
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub is_read_only: bool,
}

/// `chat.start`: a new conversation of `account` in the folder `folder` names, its first
/// message `text`. Images are ids from `image.finish`. `auto` and full access (`bypass`) need
/// this phone's full-access switch, and `bypass` needs `confirmDangerous` as well. The key is
/// the account's, as in the chat contract. `worktree` only to a computer that gave
/// `worktreeStart`, `provider` to one that gave `codex`; an older one refuses the request.
/// `Debug` leaves the text out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartConversation {
    pub account: InstanceId,
    /// A [`Folder::id`] from `folder.list`.
    pub folder: String,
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
    /// Start in a worktree of the folder's project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<NewWorktree>,
    /// Whom it is with, one the account has; absent: Claude, or Codex where it has no Claude.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<Provider>,
}

impl StartConversation {
    /// The chat contract's request, once the computer has found the folder that the id names
    /// among those it offered. `worktree` is not in it: the computer starts that itself.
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

impl fmt::Debug for StartConversation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StartConversation")
            .field("account", &self.account)
            .field("folder", &self.folder)
            .field("key", &self.key)
            .field("text", &crate::redact::Length(self.text.len()))
            .field("images", &self.images.len())
            .field("mode", &self.mode)
            .field("confirm_dangerous", &self.confirm_dangerous)
            .field("model", &self.model)
            .field("worktree", &self.worktree)
            .field("provider", &self.provider)
            .finish()
    }
}

/// `chat.resume`: take up again a conversation that runs nowhere (`cannotSend: notRunning`),
/// with `text` its first message. The computer starts it under the account it belongs to, in the
/// folder it ran in, in the mode and with the model it last ran in; full access (`bypass`) only
/// with `confirmDangerous`, and any mode this phone may not start in gives way to `default`.
/// One already running on the computer's own engine is not started again: the message goes to
/// it. Images are ids from `image.finish` under `chat.instance`. The key is the account's, as
/// in `chat.start`. `Debug` leaves the text out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResumeConversation {
    pub chat: ChatRef,
    pub key: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
    /// The phone asked the person before it went on in full access.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confirm_dangerous: bool,
}

impl ResumeConversation {
    /// The message as the chat contract sends it to a live conversation.
    pub fn into_command(self, chat: ChatRef) -> ChatCommand {
        ChatCommand {
            chat,
            key: self.key,
            action: ChatAction::Send {
                text: self.text,
                images: self.images,
                when: SendWhen::Queue,
            },
            viewer: None,
        }
    }
}

impl fmt::Debug for ResumeConversation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ResumeConversation")
            .field("chat", &self.chat)
            .field("key", &self.key)
            .field("text", &crate::redact::Length(self.text.len()))
            .field("images", &self.images.len())
            .field("confirm_dangerous", &self.confirm_dangerous)
            .finish()
    }
}

/// The answer to `chat.resume`: the live conversation to open from now on (its account may not
/// be the one asked for), the mode it runs in, and what became of the message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatResumed {
    pub chat: ChatRef,
    #[serde(
        default = "unknown_mode",
        deserialize_with = "super::lenient::or_unknown_mode"
    )]
    pub mode: PermissionModeId,
    /// The mode it last ran in, when that is not the one it runs in now: this phone may not
    /// start in it, or full access was not confirmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_mode: Option<PermissionModeId>,
    /// It already ran on the computer: nothing was started, the message went to it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_joined: bool,
    /// The conversation took the message: `queued` until Claude can take it, or `done`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent: Option<ChatCommandResult>,
    /// The conversation goes on but did not take the message, and why: the phone keeps it.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::lenient::error_or_internal"
    )]
    pub unsent: Option<ApiError>,
}

fn unknown_mode() -> PermissionModeId {
    PermissionModeId::Unknown
}

/// `viewer.visible`: what the phone shows in the foreground, or nothing. The computer sends no
/// notification about it while it is shown. `goal` and `task` (of 協作) go only to a computer
/// whose methods include `crew.overview`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Visible {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<ChatRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
}

impl Visible {
    pub(crate) fn is_nothing(&self) -> bool {
        self.chat.is_none() && self.goal.is_none() && self.task.is_none()
    }
}

/// `phone.forget`: this phone asks the computer to forget it. The computer answers, sends
/// [`PartingReason::Removed`](super::PartingReason::Removed) and ends the session.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Forget {}
