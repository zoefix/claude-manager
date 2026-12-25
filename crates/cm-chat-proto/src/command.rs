use serde::{Deserialize, Serialize};

use crate::card::CardAnswer;
use crate::desktop::DesktopWorktreeBase;
use crate::engine::ClaudeEngine;
use crate::id::{ChatRef, InstanceId};
use crate::item::{ChatImage, ChatItem};
use crate::provider::Provider;
use crate::status::PermissionModeId;

/// `chat.command`: one thing a viewer asks of a conversation. A `key` sent again within the hour
/// gets the first result back and does nothing a second time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChatCommand {
    pub chat: ChatRef,
    /// 1–64 of `[A-Za-z0-9_-]`, one per action of the person's.
    pub key: String,
    pub action: ChatAction,
    /// The window of the app it comes from, by the id the daemon gave that window, so that an
    /// answer to a card says whose it was: the desktop sends every command on one connection.
    /// Needs `terminal`; any other viewer is its connection and leaves this out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub viewer: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum ChatAction {
    /// While Claude works it waits in the queue; `now` stops the turn and sends at once, and
    /// `nextStep` tells it without stopping anything.
    Send {
        text: String,
        /// Ids from `chat.addImage`.
        #[serde(default)]
        images: Vec<String>,
        #[serde(default)]
        when: SendWhen,
    },
    Stop,
    /// The first answer to a card counts. `terminal` is the explicit hand-over: the card
    /// becomes `inTerminal` and the CLI asks in its own dialog (desktop).
    Answer {
        card: String,
        answer: CardAnswer,
    },
    /// Full access (`bypass`) needs `confirmDangerous`.
    SetMode {
        mode: PermissionModeId,
        #[serde(default)]
        confirm_dangerous: bool,
    },
    SetModel {
        model: String,
    },
    SetEffort {
        level: String,
    },
    /// Takes a message out of the queue (desktop). Back into the box when `isBackToBox`: the
    /// answer is `withdrawn`, with the message whole.
    Unqueue {
        entry: String,
        #[serde(default)]
        is_back_to_box: bool,
    },
    /// The queue's first message, which did not go in, goes again; nothing happens when it did
    /// not fail (desktop, needs `retry`).
    Retry,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SendWhen {
    #[default]
    Queue,
    Now,
    /// Into the turn that runs, which reads it at its next step and goes on (Codex). Where that
    /// takes nothing now, and in a conversation of Claude's, it is `queue`.
    NextStep,
}

/// `chat.start`: a new conversation in `folder`, its first message `text`. The key is the
/// account's, not a conversation's.
///
/// `host`, `resume`, `size`, `parent` and `worktreeStart` are the desktop's, for a tab (they
/// need `terminal`); with `host` the first message may be empty, and the tab waits for one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartChat {
    pub instance: InstanceId,
    pub folder: String,
    pub key: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub images: Vec<String>,
    /// Full access (`bypass`) needs `confirmDangerous`, as `setMode` does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub mode: Option<PermissionModeId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub confirm_dangerous: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub effort: Option<String>,
    /// A worktree's name to start in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub worktree: Option<String>,
    /// A worktree as a desktop tab starts in it, in place of `worktree`: one the CLI names, a
    /// base the person chose, or one that is there already.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub worktree_start: Option<WorktreeStart>,
    /// The chat host whose tab in the app this conversation runs in; the daemon records it
    /// there and marks the host as its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub host: Option<String>,
    /// Take up a saved conversation instead of starting one; a fork goes on as a new one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub resume: Option<ResumeChat>,
    /// The terminal's size to start `claude` at; the daemon's own choice without it. Sizes
    /// beyond [`crate::limits::MAX_TERMINAL_COLS`] by [`crate::limits::MAX_TERMINAL_ROWS`] are
    /// made those.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub size: Option<TerminalSize>,
    /// The session of the conversation that started this one as its sub-session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub parent: Option<String>,
    /// Whose sign-in it works with; the account's own choice without it. A conversation taken up
    /// in its tab again, and one Claude opens itself, keep what they had.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub engine: Option<ClaudeEngine>,
    /// Whom a new conversation is with; without it, Claude where the account has it, else Codex.
    /// One taken up stays with its own, and a tab's is with its host's: naming another refuses
    /// it. Anything but Claude needs `codex`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub provider: Option<Provider>,
}

/// The worktree a desktop tab's `claude` starts in (`--worktree`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorktreeStart {
    /// Left out, the CLI names a new one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub name: Option<String>,
    /// What a new worktree starts from, as the conversation says it started; the CLI's own
    /// default (`fresh`) when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub base: Option<DesktopWorktreeBase>,
    /// Hands `base` to the CLI (`worktree.baseRef`): the person chose it over the session's own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub sets_base: bool,
    /// `name` is a worktree that is there already: the conversation opened it, not made it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_existing: bool,
}

/// A saved conversation to go on with, by Claude Code's session id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResumeChat {
    pub session: String,
    /// Copy it into a new conversation (`--fork-session`) instead of continuing it.
    #[serde(default)]
    pub is_fork: bool,
    /// The person chose to take it up although a Claude Desktop has it open, which refuses the
    /// start without this. Needs `takeOver`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub take_over: bool,
    /// The person chose to have one back that was taken off the list (`cannotResume` says
    /// `archived`), which refuses the start without this. Needs `codex`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub unarchive: bool,
}

/// Columns and rows of a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TerminalSize {
    pub cols: u16,
    pub rows: u16,
}

/// The answer to `chat.start`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatStarted {
    pub chat: ChatRef,
    /// The chat host it runs in: the one `host` named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub host: Option<String>,
}

/// `chat.addImage`: an image for the next `send`, as base64. Its id is good for ten minutes and
/// one message.
///
/// With `imageParts` it may come in parts, each `data` at most
/// [`crate::limits::MAX_IMAGE_PART_BYTES`] decoded: every part names `offset` (the decoded
/// bytes before it) and `total` (the whole image's); every part after the first names the
/// `upload` the first one's answer gave as its `id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddChatImage {
    pub instance: InstanceId,
    pub data: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub upload: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub offset: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub total: Option<u32>,
}

impl AddChatImage {
    /// Whether it is a part of an image rather than a whole one.
    pub fn is_part(&self) -> bool {
        self.upload.is_some() || self.offset.is_some() || self.total.is_some()
    }
}

/// The answer to `chat.addImage`. While `next` is there the image is not whole: send its part
/// from that offset with `upload` set to `id`, which a `send` takes only once `next` is gone
/// and the image was checked. Until then `image` says only its size.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatImageAdded {
    pub id: String,
    pub image: ChatImage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub next: Option<u32>,
}

/// What became of a [`ChatCommand`]. A refusal is an error of the call instead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "outcome",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ChatCommandResult {
    Done,
    /// The message waits in the queue, at this place from 1.
    Queued {
        position: u8,
    },
    /// Someone answered the card first; `item` is the card as it now stands. Not an error.
    AlreadyAnswered {
        item: ChatItem,
    },
    /// An `unqueue` back into the box: the message whole, as it was sent, and its images with
    /// ids good again as if just added.
    Withdrawn {
        text: String,
        #[serde(default)]
        images: Vec<ChatImage>,
    },
    #[serde(other)]
    Unknown,
}
