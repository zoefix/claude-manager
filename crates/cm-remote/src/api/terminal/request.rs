//! What a phone asks of a conversation's terminal. It names keys and sends text: the computer
//! turns each key into fixed bytes and the text into one bracketed paste, so nothing a phone
//! sends reaches the terminal as it was written.

use std::fmt;

use cm_chat_proto::ChatRef;
use serde::{Deserialize, Serialize};

use crate::redact::Length;

/// `chatTerminal.open`: the terminal of the conversation `chat` names, as `chat.open` names it
/// (協作's goals and tasks too, by their `chat`). The phone asked its person to confirm it is
/// them just before; the request carries nothing of that. Its events follow on the subscription
/// the answer gives. Opening the same conversation's terminal again answers with the same
/// terminal and subscription, and a fresh `screen` follows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenChatTerminal {
    pub chat: ChatRef,
    /// The phone's own size, from a phone given
    /// [`PhoneFeature::ChatTerminalFit`](crate::api::PhoneFeature::ChatTerminalFit): the
    /// terminal takes it before its first `screen`, and the size is this phone's until another
    /// takes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<TerminalSize>,
}

/// A terminal's size in cells, as a phone fits it to its screen: within
/// [`MIN_FIT_COLS`](crate::api::limits::MIN_FIT_COLS)–[`MAX_FIT_COLS`](crate::api::limits::MAX_FIT_COLS)
/// by [`MIN_FIT_ROWS`](crate::api::limits::MIN_FIT_ROWS)–[`MAX_FIT_ROWS`](crate::api::limits::MAX_FIT_ROWS).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TerminalSize {
    pub cols: u16,
    pub rows: u16,
}

/// `chatTerminal.size`: the phone's screen changed (it turned, its keyboard came or went, its
/// text grew): the terminal takes this size, and it is this phone's from now on. The computer
/// applies at most a few a second, the last one last.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SizeChatTerminal {
    pub terminal: String,
    pub cols: u16,
    pub rows: u16,
}

impl SizeChatTerminal {
    pub fn size(&self) -> TerminalSize {
        TerminalSize {
            cols: self.cols,
            rows: self.rows,
        }
    }
}

/// `chatTerminal.release`: the phone no longer holds the terminal's size; the computer's pane, or
/// else its default, has it back. Closing the terminal does the same.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReleaseChatTerminal {
    pub terminal: String,
}

/// `chatTerminal.close`: stop following a terminal. The terminal itself goes on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloseChatTerminal {
    pub terminal: String,
}

/// `chatTerminal.resync`: the phone missed events, or its screen went wrong. The answer says
/// where the stream goes on from; its next event there is a fresh `screen`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResyncChatTerminal {
    pub terminal: String,
}

/// A key a phone presses. The computer sends its bytes: the arrows as the terminal's own cursor
/// key mode has them (`ESC [ A` or `ESC O A`), `interrupt` as the byte 0x03, never a signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TerminalKey {
    Esc,
    Tab,
    /// Shift+Tab: Claude Code goes on to its next mode with it.
    BackTab,
    Up,
    Down,
    Left,
    Right,
    Enter,
    /// `1`, `2` and `3`: Claude Code's menus take them as choices.
    One,
    Two,
    Three,
    /// Control+C. A phone sends it only once its person held the key.
    Interrupt,
    /// One step of the mouse wheel, from a phone given
    /// [`PhoneFeature::ChatTerminalFit`](crate::api::PhoneFeature::ChatTerminalFit): the
    /// computer sends it as the program asked for mouse reports, over the middle of the screen,
    /// or not at all while it asked for none. It counts against
    /// [`RateClass::TerminalWheel`](crate::api::RateClass::TerminalWheel), not as a key.
    WheelUp,
    WheelDown,
}

impl TerminalKey {
    pub const ALL: &[TerminalKey] = &[
        TerminalKey::Esc,
        TerminalKey::Tab,
        TerminalKey::BackTab,
        TerminalKey::Up,
        TerminalKey::Down,
        TerminalKey::Left,
        TerminalKey::Right,
        TerminalKey::Enter,
        TerminalKey::One,
        TerminalKey::Two,
        TerminalKey::Three,
        TerminalKey::Interrupt,
        TerminalKey::WheelUp,
        TerminalKey::WheelDown,
    ];

    pub fn is_wheel(self) -> bool {
        matches!(self, Self::WheelUp | Self::WheelDown)
    }

    /// The bytes the key sends to a terminal whose cursor keys are in application mode
    /// (`DECCKM`, `ESC [ ? 1 h`) or not. The wheel has none of its own: it depends on the mouse
    /// reports the program asked for (`cm_chat_screen::wheel`).
    pub fn bytes(self, is_application_cursor: bool) -> &'static [u8] {
        let arrow = |normal: &'static [u8], application: &'static [u8]| {
            if is_application_cursor {
                application
            } else {
                normal
            }
        };
        match self {
            Self::Esc => b"\x1b",
            Self::Tab => b"\t",
            Self::BackTab => b"\x1b[Z",
            Self::Up => arrow(b"\x1b[A", b"\x1bOA"),
            Self::Down => arrow(b"\x1b[B", b"\x1bOB"),
            Self::Right => arrow(b"\x1b[C", b"\x1bOC"),
            Self::Left => arrow(b"\x1b[D", b"\x1bOD"),
            Self::Enter => b"\r",
            Self::One => b"1",
            Self::Two => b"2",
            Self::Three => b"3",
            Self::Interrupt => b"\x03",
            Self::WheelUp | Self::WheelDown => b"",
        }
    }
}

/// `chatTerminal.keys`: up to [`MAX_TERMINAL_KEYS`](crate::api::limits::MAX_TERMINAL_KEYS) keys,
/// pressed in order. Each counts against
/// [`RateClass::TerminalKey`](crate::api::RateClass::TerminalKey).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PressTerminalKeys {
    pub terminal: String,
    /// The `generation` the phone's screen is of: keys meant for an earlier `claude` are
    /// refused with `busy{terminalChanged}`, so that they press nothing in the next one.
    pub generation: u64,
    /// Counts up from 1 within one opening: keys sent again with an `n` no greater than the last
    /// taken are not pressed again.
    pub n: u64,
    pub keys: Vec<TerminalKey>,
}

/// `chatTerminal.send`: `text` pasted whole into the terminal, and Enter after it when `enter`.
/// The computer pastes it as one bracketed paste, with every control character but line breaks
/// and tabs taken out, and refuses with `busy{noPaste}` while the program has bracketed paste
/// off: lines never run one by one. Nothing else is done to it: `/`, `!` and `#` mean in the
/// terminal what they mean there. The same `key` again answers as the first time. `Debug` leaves
/// the text out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SendToTerminal {
    pub terminal: String,
    pub generation: u64,
    pub key: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub enter: bool,
}

impl fmt::Debug for SendToTerminal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SendToTerminal")
            .field("terminal", &self.terminal)
            .field("generation", &self.generation)
            .field("key", &self.key)
            .field("text", &Length(self.text.len()))
            .field("enter", &self.enter)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_follow_the_cursor_key_mode_and_the_rest_do_not() {
        assert_eq!(TerminalKey::Up.bytes(false), b"\x1b[A");
        assert_eq!(TerminalKey::Up.bytes(true), b"\x1bOA");
        assert_eq!(TerminalKey::Left.bytes(true), b"\x1bOD");
        for key in TerminalKey::ALL {
            if !matches!(
                key,
                TerminalKey::Up | TerminalKey::Down | TerminalKey::Left | TerminalKey::Right
            ) && !key.is_wheel()
            {
                assert_eq!(key.bytes(true), key.bytes(false), "{key:?}");
            }
        }
        assert_eq!(TerminalKey::Interrupt.bytes(false), [3]);
        assert_eq!(TerminalKey::BackTab.bytes(false), b"\x1b[Z");
    }

    #[test]
    fn a_key_is_spelled_in_camel_case_and_none_other_is_read() {
        assert_eq!(
            serde_json::to_value(TerminalKey::BackTab).unwrap(),
            "backTab"
        );
        assert!(serde_json::from_str::<TerminalKey>("\"f1\"").is_err());
    }

    #[test]
    fn the_wheel_is_spelled_as_the_contract_has_it_and_has_no_bytes_of_its_own() {
        assert_eq!(
            serde_json::to_value([TerminalKey::WheelUp, TerminalKey::WheelDown]).unwrap(),
            serde_json::json!(["wheelUp", "wheelDown"])
        );
        assert!(TerminalKey::WheelUp.bytes(false).is_empty());
        assert!(!TerminalKey::Up.is_wheel());
    }

    #[test]
    fn an_opening_without_a_size_reads_and_writes_as_before() {
        let open: OpenChatTerminal = serde_json::from_value(serde_json::json!({
            "chat": { "instance": "0194e3a0-0000-7000-8000-000000000001", "session": "s1" },
        }))
        .unwrap();
        assert_eq!(open.size, None);
        assert!(serde_json::to_value(&open).unwrap().get("size").is_none());
        let sized = OpenChatTerminal {
            size: Some(TerminalSize { cols: 46, rows: 20 }),
            ..open
        };
        assert_eq!(
            serde_json::to_value(&sized).unwrap()["size"],
            serde_json::json!({ "cols": 46, "rows": 20 })
        );
    }

    #[test]
    fn debug_leaves_the_text_out() {
        let send = SendToTerminal {
            terminal: "t1".to_owned(),
            generation: 1,
            key: "k".to_owned(),
            text: "export TOKEN=secret".to_owned(),
            enter: true,
        };
        assert!(!format!("{send:?}").contains("secret"));
    }
}
