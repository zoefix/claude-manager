//! The daemon's reader of a chat tab's terminal: the screen kept from the CLI's output with
//! `vt100`, read as the desktop app reads its xterm.js terminal, the app's parsers of that
//! text, and the bytes the app types into the terminal. The parsers behave as their TypeScript
//! originals in `apps/desktop/src/features/claudeChat/`, which each module names; where the
//! terminals themselves differ is in `tests/xterm_parity.rs`.
//!
//! Each parser reads `Screen::tail` of the rows its module's `TAIL_ROWS` says, as the app does.
//! After a resize only `Screen::trusted_tail` of those rows may be read: the whole tail once it
//! is redrawn, or else its fresh bottom rows when the module's `is_fresh_enough` accepts them.
//! What each parser needs of them, and how soon after a resize it has it, is in RESIZE.md.
//!
//! While a phone has the terminal it is as narrow as 30 columns, and the CLI wraps what the app
//! sees on one row: a refusal under `⎿`, a model's description or its version. Those parsers
//! also read the wrapped form (`tests/narrow.rs`), beyond their originals.
//!
//! A client that draws the terminal itself, as the phone does, is sent
//! `Screen::snapshot_within` and then the output, feeds both to a `Screen` of its own and draws
//! it from `Screen::rows` and `Screen::cursor`.

pub mod code_mode_prompt;
pub mod confirm_dialog;
pub mod fast_mode;
pub mod image_marker;
pub mod input;
mod js_text;
pub mod mode_footer;
pub mod model_dialog;
mod screen;
pub mod trust_prompt;
pub mod ultracode;
pub mod wheel;

pub use screen::{
    CellColor, CellLook, CellRun, Cursor, MAX_SIDE, Screen, ScreenRow, SizeError, TrustedTail,
    incomplete_utf8_tail,
};
