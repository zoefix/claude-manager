//! How the computer reads a phone's requests about a terminal: strictly, and only from a session
//! `computer.get` gave [`PhoneFeature::ChatTerminal`]; a size and the wheel only from one also
//! given [`PhoneFeature::ChatTerminalFit`]. Whether the terminal is this session's, and of the
//! generation named, the computer checks itself.

use cm_chat_proto::limits::{MAX_SEND_CHARS, is_valid_key};

use super::request::{
    CloseChatTerminal, OpenChatTerminal, PressTerminalKeys, ReleaseChatTerminal,
    ResyncChatTerminal, SendToTerminal, SizeChatTerminal, TerminalSize,
};
use crate::api::chat::{check_chat, parse_about_chat};
use crate::api::codec::{DecodeError, PhoneRequest, parse};
use crate::api::computer::PhoneFeature;
use crate::api::error::ApiError;
use crate::api::granted::Granted;
use crate::api::limits::{
    MAX_FIT_COLS, MAX_FIT_ROWS, MAX_TERMINAL_KEYS, MIN_FIT_COLS, MIN_FIT_ROWS,
};

/// What `unsupported` names for a session not given the terminal.
pub const CHAT_TERMINAL: &str = "chatTerminal";
/// What `unsupported` names for a session given the terminal but not its fitting to the phone:
/// a size, the wheel, `chatTerminal.size` or `chatTerminal.release`.
pub const CHAT_TERMINAL_FIT: &str = "chatTerminalFit";
/// What `unsupported` names for a conversation whose terminal the computer does not hold: one
/// Claude Code runs in the account's Linux itself.
pub const NOT_HOSTED: &str = "notHosted";

fn check(holds: bool, field: &str) -> Result<(), ApiError> {
    if holds {
        Ok(())
    } else {
        Err(ApiError::invalid(field))
    }
}

fn require_terminal(granted: &Granted) -> Result<(), ApiError> {
    if granted.has_feature(PhoneFeature::ChatTerminal) {
        Ok(())
    } else {
        Err(ApiError::unsupported(CHAT_TERMINAL))
    }
}

fn require_fit(granted: &Granted) -> Result<(), ApiError> {
    require_terminal(granted)?;
    if granted.has_feature(PhoneFeature::ChatTerminalFit) {
        Ok(())
    } else {
        Err(ApiError::unsupported(CHAT_TERMINAL_FIT))
    }
}

fn check_terminal(terminal: &str) -> Result<(), ApiError> {
    check(is_valid_key(terminal), "terminal")
}

/// A size a phone gives its terminal, within the bounds the computer keeps it to.
fn check_size(size: TerminalSize, field: &str) -> Result<(), ApiError> {
    let fits = (MIN_FIT_COLS..=MAX_FIT_COLS).contains(&size.cols)
        && (MIN_FIT_ROWS..=MAX_FIT_ROWS).contains(&size.rows);
    check(fits, field)
}

impl PhoneRequest for OpenChatTerminal {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let open: Self = parse_about_chat(body)?;
        check_chat(&open.chat)?;
        require_terminal(granted)?;
        if let Some(size) = open.size {
            check_size(size, "size")?;
            require_fit(granted)?;
        }
        Ok(open)
    }
}

impl PhoneRequest for CloseChatTerminal {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let close: Self = parse(body)?;
        check_terminal(&close.terminal)?;
        require_terminal(granted)?;
        Ok(close)
    }
}

impl PhoneRequest for ResyncChatTerminal {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let resync: Self = parse(body)?;
        check_terminal(&resync.terminal)?;
        require_terminal(granted)?;
        Ok(resync)
    }
}

impl PhoneRequest for PressTerminalKeys {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let press: Self = parse(body)?;
        check_terminal(&press.terminal)?;
        check(press.n >= 1, "n")?;
        check(!press.keys.is_empty(), "keys")?;
        if press.keys.len() > MAX_TERMINAL_KEYS {
            return Err(ApiError::too_large("keys", MAX_TERMINAL_KEYS).into());
        }
        require_terminal(granted)?;
        if press.keys.iter().any(|key| key.is_wheel()) {
            require_fit(granted)?;
        }
        Ok(press)
    }
}

impl PhoneRequest for SizeChatTerminal {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let size: Self = parse(body)?;
        check_terminal(&size.terminal)?;
        check((MIN_FIT_COLS..=MAX_FIT_COLS).contains(&size.cols), "cols")?;
        check((MIN_FIT_ROWS..=MAX_FIT_ROWS).contains(&size.rows), "rows")?;
        require_fit(granted)?;
        Ok(size)
    }
}

impl PhoneRequest for ReleaseChatTerminal {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let release: Self = parse(body)?;
        check_terminal(&release.terminal)?;
        require_fit(granted)?;
        Ok(release)
    }
}

impl PhoneRequest for SendToTerminal {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let send: Self = parse(body)?;
        check_terminal(&send.terminal)?;
        check(is_valid_key(&send.key), "key")?;
        check(!send.text.is_empty(), "text")?;
        if send.text.chars().count() > MAX_SEND_CHARS {
            return Err(ApiError::too_large("text", MAX_SEND_CHARS).into());
        }
        require_terminal(granted)?;
        Ok(send)
    }
}
