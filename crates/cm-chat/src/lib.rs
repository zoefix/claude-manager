//! The daemon's chat logic, without I/O: reading and writing the bridge's wire, turning what it
//! says into the chat contract of `cm-chat-proto`, the conversation that keeps it all
//! (`docs/daemon-chat/protocol.md`), and the watch of its terminal's screen.

pub mod codex;
pub mod conversation;
pub mod translate;
pub mod watch;
pub mod wire;

pub use watch::{Interest, ScreenFact, ScreenWatcher, TypeRefused, WatchError, typed_bytes};
