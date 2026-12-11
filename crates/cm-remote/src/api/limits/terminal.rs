//! What the computer's third phone version added: a conversation's terminal on a phone
//! (`chatTerminal`). How many a phone may have open, how much one event and one request carry,
//! and how often.

use std::time::Duration;

/// Terminals one session has open at once.
pub const MAX_SESSION_TERMINALS: usize = 2;
/// Terminals one phone has open at once, across its sessions; the computer holds it to this.
pub const MAX_PHONE_TERMINALS: usize = 2;
/// Terminals open on the computer at once, for every phone.
pub const MAX_COMPUTER_TERMINALS: usize = 6;
/// Keys one `chatTerminal.keys` presses.
pub const MAX_TERMINAL_KEYS: usize = 16;
/// Keys one phone presses a minute ([`RateClass::TerminalKey`](crate::api::RateClass)).
pub const TERMINAL_KEYS_PER_MINUTE: usize = 240;
/// Wheel steps one phone sends a minute ([`RateClass::TerminalWheel`](crate::api::RateClass)):
/// twenty a second.
pub const TERMINAL_WHEEL_PER_MINUTE: usize = 1200;
/// A terminal's id, as the computer gives one: a key of the chat contract's
/// ([`is_valid_key`](cm_chat_proto::limits::is_valid_key)).
pub const MAX_TERMINAL_ID_CHARS: usize = cm_chat_proto::limits::MAX_KEY_CHARS;

/// Raw bytes of one part of a `screen`, and of one `output`, before base64.
pub const TERMINAL_PART_BYTES: usize = 24 * 1024;
/// What one snapshot comes to at most: the oldest rows of its scrollback are left out until it
/// fits (`Screen::snapshot_within`). The screen alone may be larger, up to
/// [`MAX_TERMINAL_SCREEN_PARTS`] parts.
pub const TERMINAL_SNAPSHOT_BYTES: usize = 192 * 1024;
/// Parts of one `screen` at most: the largest screen (400 by 200 cells) with every cell in a
/// color of its own fits.
pub const MAX_TERMINAL_SCREEN_PARTS: u32 = 256;
/// Output that waits for the phone beyond this is dropped, and a fresh `screen` goes out
/// instead.
pub const TERMINAL_BACKLOG_BYTES: usize = 256 * 1024;
/// At most one `output` this often: ten a second.
pub const TERMINAL_OUTPUT_INTERVAL: Duration = Duration::from_millis(100);
/// Rows of scrollback the computer's copy of a terminal keeps for a phone.
pub const TERMINAL_SCROLLBACK_ROWS: usize = 300;
/// Rows of scrollback a phone keeps of what it was sent and shown since.
pub const PHONE_TERMINAL_SCROLLBACK_ROWS: usize = 1000;

/// One opening lasts at most this long: then it ends with `timeUp`, and the phone asks its
/// person again before it opens the terminal anew.
pub const TERMINAL_OPEN_LIMIT: Duration = Duration::from_secs(30 * 60);
/// A key or a paste waits at most this long while the computer reads the screen itself (a mode
/// switch, an image, a dialog) before it is refused with `busy{screenBusy}`.
pub const TERMINAL_SCREEN_WAIT: Duration = Duration::from_secs(3);
/// The answer to a `chatTerminal.send` is kept this long for its `key`, as a message's is.
pub const TERMINAL_SEND_KEPT: Duration =
    Duration::from_secs(cm_chat_proto::limits::KEY_LIFETIME_SECONDS);

/// The sizes a phone may give its terminal (`chatTerminal.open`'s `size`, `chatTerminal.size`):
/// no narrower than Claude Code's own screens read, no larger than the computer keeps a
/// terminal.
pub const MIN_FIT_COLS: u16 = 30;
pub const MAX_FIT_COLS: u16 = 400;
pub const MIN_FIT_ROWS: u16 = 8;
pub const MAX_FIT_ROWS: u16 = 200;
/// A terminal takes a phone's size at most this often; the last one asked for goes.
pub const TERMINAL_FIT_INTERVAL: Duration = Duration::from_millis(200);
/// After it takes a phone's size, the computer waits for the program to stop redrawing, at most
/// this long, before it sends the phone the first `screen`.
pub const TERMINAL_FIT_SETTLE: Duration = Duration::from_millis(300);
