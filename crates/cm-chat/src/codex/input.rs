//! What a Codex conversation is made of and fed with.

use cm_chat_proto::{ChatRef, ModelChoice, PermissionModeId};
use serde_json::{Map, Value};

use crate::conversation::{
    OwnCard, PersonMessages, TimerId, ViewerCommand, ViewerDesktopCommand, WaitingMessage,
    WantedSwitch,
};

#[derive(Debug, Clone)]
pub struct CodexConfig {
    /// For a new or forked one, the stand-in the daemon made.
    pub chat: ChatRef,
    pub epoch: String,
    /// The tab's folder, as Linux names it.
    pub cwd: String,
    pub title: String,
    pub start: CodexStart,
    pub mode: Option<PermissionModeId>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// One of the model's speeds, or [`cm_chat_proto::STANDARD_TIER`]; none leaves it as the
    /// server has it.
    pub tier: Option<String>,
    /// Starts every id this conversation gives an official request.
    pub request_prefix: String,
    pub person: PersonMessages,
    pub models: Vec<ModelChoice>,
    /// Goes into `config` of every `thread/start`, `thread/resume` and `thread/fork` as it is:
    /// the conversation's own MCP servers and environment. The server forgets it when it
    /// unloads the conversation, and ignores it for one it still has loaded.
    pub settings: Map<String, Value>,
    /// `developerInstructions`: read when the conversation begins, and again only after it was
    /// compacted.
    pub instructions: Option<String>,
}

/// A message that waits, whole, as the daemon keeps it for the next engine of its conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodexWaiting {
    pub message: WaitingMessage,
    /// The server was given it, and nobody heard yet that it stands in the conversation. The
    /// server does not mind being given it twice: the model would read it twice.
    pub is_handed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodexStart {
    New,
    Resume {
        thread: String,
    },
    /// The server named it, and nobody heard a turn of it begin: taken up like any other, and
    /// begun anew where the server kept nothing of it.
    Unheard {
        thread: String,
    },
    /// Up to, and without, `before_turn`; the whole of it without one.
    Fork {
        thread: String,
        before_turn: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub enum CodexInput {
    /// One line of the relay's log: its number there, from 1, and what it says.
    Line {
        line: u64,
        value: Value,
    },
    Command(ViewerCommand),
    /// A `send` that goes into the turn that runs, for Codex's next step.
    NextStep(ViewerCommand),
    Desktop(ViewerDesktopCommand),
    SwitchWhenIdle(WantedSwitch),
    Models(Vec<ModelChoice>),
    Timer(TimerId),
    Fact(CodexFact),
    /// The daemon asks the person something itself, or says how that card stands now.
    OwnCard(OwnCard),
}

#[derive(Debug, Clone)]
pub enum CodexFact {
    RelayOpened,
    RelayExited,
    AccountStopping,
    /// The conversation is being ended: the engine stops everything it runs, then asks `Close`.
    Closing,
    Title(String),
    /// An image of a message is in Linux, or could not be put there.
    ImageStored {
        image: String,
        path: String,
    },
    ImageFailed {
        image: String,
        /// In one word, as the relay says it.
        reason: String,
    },
}
