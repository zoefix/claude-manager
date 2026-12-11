//! A conversation's terminal on a phone, as the computer's third phone version gives it
//! (`docs/daemon-chat/remote.md`, 第三期契約): the phone sees the same screen as the computer's
//! terminal pane, presses keys by name and pastes whole text.
//!
//! The phone does not resize the terminal and is not one of its viewers: the computer reads the
//! terminal for it as it reads it for itself, keeps a screen of its own per opening and sends the
//! phone a snapshot of that, then the raw output. Everything here needs
//! [`PhoneFeature::ChatTerminal`](super::PhoneFeature::ChatTerminal) given in `computer.get` and
//! all of the switches to view, send, answer, use full access and use the terminal
//! ([`PhoneCapability::ChatTerminal`](super::PhoneCapability::ChatTerminal)): what one can type
//! there is no less than what full access allows.
//!
//! A phone also given [`PhoneFeature::ChatTerminalFit`](super::PhoneFeature::ChatTerminalFit)
//! has the terminal take its own size while it uses it (`size` in `chatTerminal.open`,
//! `chatTerminal.size`), the last to take it wins, and the computer's pane takes it back when
//! someone uses it there; the `owner` event says whose it is.

mod event;
mod request;
mod validate;

pub use event::{TerminalEndReason, TerminalEvent, TerminalOpened, TerminalOpening, TerminalOwner};
pub use request::{
    CloseChatTerminal, OpenChatTerminal, PressTerminalKeys, ReleaseChatTerminal,
    ResyncChatTerminal, SendToTerminal, SizeChatTerminal, TerminalKey, TerminalSize,
};
pub use validate::{CHAT_TERMINAL, CHAT_TERMINAL_FIT, NOT_HOSTED};
