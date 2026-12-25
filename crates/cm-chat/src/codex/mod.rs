//! One conversation with the official Codex app server, as the daemon runs it: the same
//! deterministic state machine without I/O as [`crate::conversation`], fed the relay's lines and
//! answering with the events and items a Claude conversation has, so that no viewer needs to know
//! which of the two it shows.

mod approval;
mod asking;
mod controls;
mod conversation;
mod effects;
mod ending;
mod in_passing;
mod input;
mod notices;
pub mod past;
mod patch;
mod plan;
mod rows;
mod running;
mod shell;
mod slash;
mod subagents;
mod usage;
mod waited;
mod wire;
mod words;

pub use approval::folder_as_here;
pub use controls::MODES;
pub use conversation::{CARD_WORDS, CodexConversation};
pub use effects::{CodexEffects, CodexRefusal, CodexRequest};
pub use ending::is_needed_by_forks;
pub use input::{CodexConfig, CodexFact, CodexInput, CodexStart, CodexWaiting};
pub use rows::{
    SESSIONS_SERVER, START_OUTCOME, START_SESSION, ToolCaller, recorded_picture, typed_in,
};
pub use slash::is_command;
pub use wire::hand_down_cuts;

/// How the keys begin that the app sends under what it says in a conversation for another one of
/// the account's: such a message is nobody's.
pub const RELAYED_KEY: &str = "sub-session-";
