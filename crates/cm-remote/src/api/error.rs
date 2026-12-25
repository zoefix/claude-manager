use cm_chat_proto::{CodexBlock, EngineBlock, InstanceId};
use serde::{Deserialize, Serialize};

use super::capability::PhoneCapability;
use super::crew::CrewRefusal;
use crate::channel::{ErrorCode, MAX_ERROR_MESSAGE_LEN, RemoteError};

/// Why the computer refused a request. It travels as a [`RemoteError`] whose code is the nearest
/// category and whose message is `{code, params}` as JSON: names and numbers, never a sentence,
/// a path or anything else from inside the computer. The phone words it itself.
///
/// Someone else answering a card first is not an error: `chat.command` returns
/// [`ChatCommandResult::AlreadyAnswered`](cm_chat_proto::ChatCommandResult::AlreadyAnswered).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(
    tag = "code",
    content = "params",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ApiError {
    /// The phone's switches at the computer leave this out.
    #[error("this phone is not allowed {capability:?}")]
    NotAllowed { capability: PhoneCapability },
    #[error("the computer is busy ({reason:?})")]
    Busy { reason: BusyReason },
    /// The account's Linux environment is not running, and this needs it.
    #[error("the account is stopped")]
    AccountStopped { account: InstanceId },
    #[error("the account is still starting")]
    AccountStarting { account: InstanceId },
    #[error("the {what:?} was not found")]
    NotFound { what: Missing },
    #[error("{field} is over its limit of {limit}")]
    TooLarge { field: String, limit: u64 },
    #[error("too many requests; try again in {retry_after_seconds} s")]
    RateLimited { retry_after_seconds: u32 },
    /// A kind or value this computer does not take, or one no phone may send.
    #[error("{what} is not supported")]
    Unsupported { what: String },
    #[error("{method} is not a method this computer serves")]
    UnknownMethod { method: String },
    #[error("{field} is not valid")]
    Invalid { field: String },
    /// A part did not start where the upload stands; send again from `expected`.
    #[error("the upload goes on at {expected}")]
    UploadOffset { expected: u32 },
    /// A part's running hash did not match: it was not taken.
    #[error("the uploaded bytes do not match their hash")]
    UploadHash,
    /// 協作 refuses it; `field` is what of the request, and `line` which line of it, when the
    /// reason is about one.
    #[error("the crew refuses it ({reason:?})")]
    Crew {
        #[serde(default)]
        reason: CrewRefusal,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        field: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line: Option<u32>,
    },
    /// The sign-in it would work with waits for the person at the computer. An older phone reads
    /// it as any other refusal of its category.
    #[error("a sign-in waits for the person at the computer")]
    EngineBlocked { block: EngineBlock },
    /// The account's Codex waits for the person at the computer, or is not there at all. An older
    /// phone reads it as any other refusal of its category.
    #[error("the account's Codex waits for the person at the computer")]
    CodexBlocked { block: CodexBlock },
    /// `list.delete` would cut the conversation off where it is open: `place` says where, and
    /// `account` which other account. Only where this account's Linux runs it may the phone ask
    /// again with `stop`. Older phones never delete.
    #[error("the conversation is open ({place:?})")]
    ChatOpen {
        #[serde(default)]
        place: OpenPlace,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<InstanceId>,
    },
    /// The conversation was put away and is in no list: it is taken out again at the computer
    /// alone. An older phone reads it as any other that was not found.
    #[error("the conversation was put away")]
    ChatArchived,
    #[error("the computer failed")]
    Internal,
    /// One this version cannot read, from a newer computer: only its category is known.
    #[serde(skip)]
    #[error("the computer refused the request ({category:?})")]
    Unrecognized { category: ErrorCode },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BusyReason {
    /// Too many of this phone's requests are in progress.
    Requests,
    /// The conversation's queue is full.
    QueueFull,
    /// The CLI waits on a dialog in the terminal.
    InTerminal,
    /// The conversation is open in this computer's own Claude Code or in another account.
    InUse,
    /// As many images as a session may upload at once are on their way.
    Uploads,
    /// As many conversations, or tasks, as a session may follow are open.
    Subscriptions,
    /// The card was not answered while Claude Code let it wait: it moved to the computer's
    /// terminal, where Claude Code asks it now. The answer was not taken; keep it, and say to
    /// answer at the computer. Older phones read it as `Unknown`.
    Expired,
    /// What the computer's third phone version added for a terminal; only a phone given
    /// `chatTerminal` calls what answers them. The keys or text name an earlier `claude` of the
    /// conversation than the one in the terminal now: nothing was pressed.
    TerminalChanged,
    /// The computer is reading the terminal itself (a mode switch, an image, a dialog) and did
    /// not finish within three seconds: nothing was pressed. Try again.
    ScreenBusy,
    /// The program in the terminal has bracketed paste off, so text would run line by line:
    /// nothing was pasted.
    NoPaste,
    /// As many terminals as a session, the phone or the computer may have are open.
    Terminals,
    #[serde(other)]
    Unknown,
}

/// Where a conversation is open, for [`ApiError::ChatOpen`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OpenPlace {
    /// This computer's own Claude Code: it is never ended from a phone.
    ThisComputer,
    /// Another account: never ended from here either.
    Account,
    /// This account's Linux: `stop` ends it there first.
    Linux,
    /// A program in a terminal of this account's Linux, such as `codex exec`, is at work in it.
    /// Nothing ends it from here, `stop` neither: it is over by itself. Older phones read it as
    /// `Unknown`.
    Terminal,
    /// A place could not say whether it has it open, so it counts as open.
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Missing {
    Account,
    Conversation,
    Item,
    Card,
    Image,
    Folder,
    Upload,
    /// An item's whole text, which the computer cannot read now: the item stays as it is.
    Text,
    /// Of 協作, or of an account's list. Older phones never ask for one.
    Project,
    Member,
    Worker,
    Goal,
    /// A task of 協作, or a background task of a conversation (`chat.stopTask`,
    /// `chat.taskOutput`).
    Task,
    Lineup,
    /// What the computer's second phone version added; older phones read each as `unknown`.
    /// A question 駕駛員 asked the person (`crew.answerAsk`).
    Ask,
    /// An outside condition a task waits on (`crew.cancelWatch`).
    Watch,
    /// A background job of 協作 (`crew.stopJob`).
    Job,
    /// A worktree, of a conversation or of 協作, by the id the computer gave it.
    Worktree,
    /// A local agent of a project (`crew.setAgentChoice`).
    Agent,
    /// A file a task changed, by the id `crew.taskDiff` lists it with.
    File,
    /// A terminal of this session's (`chatTerminal.*`); only a phone given `chatTerminal` is
    /// told of one.
    Terminal,
    #[serde(other)]
    Unknown,
}

impl ApiError {
    pub(crate) fn invalid(field: &str) -> Self {
        Self::Invalid {
            field: field.to_owned(),
        }
    }

    pub(crate) fn unsupported(what: &str) -> Self {
        Self::Unsupported {
            what: what.to_owned(),
        }
    }

    pub(crate) fn too_large(field: &str, limit: usize) -> Self {
        Self::TooLarge {
            field: field.to_owned(),
            limit: u64::try_from(limit).unwrap_or(u64::MAX),
        }
    }

    /// The channel's code for it.
    pub fn category(&self) -> ErrorCode {
        match self {
            Self::NotAllowed { .. } => ErrorCode::Forbidden,
            Self::Busy { .. } | Self::RateLimited { .. } | Self::ChatOpen { .. } => ErrorCode::Busy,
            Self::AccountStopped { .. }
            | Self::AccountStarting { .. }
            | Self::EngineBlocked { .. }
            | Self::CodexBlocked { .. } => ErrorCode::Unavailable,
            Self::NotFound { .. } | Self::ChatArchived => ErrorCode::NotFound,
            Self::TooLarge { .. }
            | Self::Unsupported { .. }
            | Self::Invalid { .. }
            | Self::UploadOffset { .. }
            | Self::UploadHash
            | Self::Crew { .. } => ErrorCode::BadRequest,
            Self::UnknownMethod { .. } => ErrorCode::UnknownMethod,
            Self::Internal => ErrorCode::Internal,
            Self::Unrecognized { category } => *category,
        }
    }

    pub fn to_remote(&self) -> RemoteError {
        let message = serde_json::to_string(self)
            .ok()
            .filter(|message| message.len() <= MAX_ERROR_MESSAGE_LEN)
            .unwrap_or_default();
        RemoteError {
            code: self.category(),
            message,
        }
    }

    /// What the phone makes of a refusal. A message this version cannot read keeps the code.
    pub fn from_remote(error: &RemoteError) -> Self {
        if let Ok(known) = serde_json::from_str::<Self>(&error.message) {
            return known;
        }
        match error.code {
            // What `Serving` answers when too many requests are in progress.
            ErrorCode::Busy if error.message.is_empty() => Self::Busy {
                reason: BusyReason::Requests,
            },
            category => Self::Unrecognized { category },
        }
    }
}

#[cfg(test)]
#[path = "error_tests.rs"]
mod tests;
