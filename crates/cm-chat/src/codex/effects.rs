//! What a Codex conversation answers with.

use std::time::Duration;

use cm_chat_proto::{ChatEvent, ChatImage, ChatRef};
use serde_json::Value;

use super::ending::refusal_of;
use crate::conversation::{CommandOutcome, TimerId};

#[derive(Debug, Default)]
pub struct CodexEffects {
    pub events: Vec<ChatEvent>,
    pub requests: Vec<CodexRequest>,
    pub reply: Option<CommandOutcome>,
    /// The server named the conversation: it is this one from now on.
    pub named: Option<ChatRef>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CodexRequest {
    /// One line for the relay: an official message, or one of ours (it has a top-level `type`).
    Send(Value),
    /// Put an image of a message into Linux; `ImageStored` or `ImageFailed` says what came of it.
    StoreImage {
        image: ChatImage,
    },
    StartTimer {
        id: TimerId,
        after: Duration,
    },
    Close,
}

/// Why the official server did not open the conversation, for the caller to word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodexRefusal {
    /// `failed to load configuration`, with the server's own sentence.
    SettingsBroken(String),
    SignedOut,
    /// It has the conversation in its archive, and opens none of those.
    Archived,
    /// It does not have the conversation, or not any more.
    Missing,
    /// Another program is at work in it, such as `codex exec` in a terminal, with the server's own
    /// sentence. Nothing here can end that.
    BusyElsewhere(String),
    /// The worktree it is to begin in could not be made or opened: `why` in one of the relay's
    /// words, `said` what git had to say.
    Worktree {
        why: String,
        said: Option<String>,
    },
    ServerFailed(String),
}

impl CodexRefusal {
    /// Why the server did not do what was asked of a conversation, by the `error` it answered.
    pub fn of(error: &Value) -> Self {
        refusal_of(error)
    }
}
