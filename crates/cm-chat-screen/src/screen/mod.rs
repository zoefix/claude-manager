//! The terminal screen the chat feature reads, kept from the program's output with `vt100`.

mod cells;
mod escape;
mod freshness;
mod rows;
mod snapshot;
mod utf8;

use std::num::NonZeroU16;

pub use cells::{CellColor, CellLook, CellRun, Cursor, ScreenRow};
use escape::EscapeState;
use freshness::Freshness;
pub use utf8::incomplete_tail as incomplete_utf8_tail;

use crate::wheel::MouseReports;

/// The most columns or rows a screen takes, as the daemon's terminal streams accept.
pub const MAX_SIDE: u16 = 2000;

/// As the app's xterm keeps: it decides what a resize to more rows pulls back onto the screen.
const SCROLLBACK_ROWS: usize = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SizeError {
    #[error("a screen is 1 to {MAX_SIDE} columns by 1 to {MAX_SIDE} rows, not {cols}x{rows}")]
    OutOfRange { cols: u16, rows: u16 },
}

/// What of a tail can be trusted since the last resize.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrustedTail {
    /// All of it.
    Whole(String),
    /// Only its bottom rows, short of all of it: see [`Screen::fresh_tail`].
    Fresh(String),
}

impl TrustedTail {
    pub fn text(&self) -> &str {
        match self {
            Self::Whole(text) | Self::Fresh(text) => text,
        }
    }

    pub fn into_text(self) -> String {
        match self {
            Self::Whole(text) | Self::Fresh(text) => text,
        }
    }
}

fn checked_size(cols: u16, rows: u16) -> Result<(NonZeroU16, NonZeroU16), SizeError> {
    let side = |value: u16| NonZeroU16::new(value).filter(|side| side.get() <= MAX_SIDE);
    match (side(cols), side(rows)) {
        (Some(cols), Some(rows)) => Ok((cols, rows)),
        _ => Err(SizeError::OutOfRange { cols, rows }),
    }
}

/// A program's terminal, read the way the app reads its xterm.js terminal.
pub struct Screen {
    parser: vt100::Parser,
    /// The start of a UTF-8 sequence the last piece ended in the middle of (at most 3 bytes).
    incomplete: Vec<u8>,
    stream: EscapeState,
    freshness: Freshness,
}

impl Screen {
    pub fn new(cols: u16, rows: u16) -> Result<Self, SizeError> {
        Self::with_scrollback(cols, rows, SCROLLBACK_ROWS)
    }

    /// A screen that keeps at most `scrollback_rows` of the rows scrolled off its top.
    pub fn with_scrollback(
        cols: u16,
        rows: u16,
        scrollback_rows: usize,
    ) -> Result<Self, SizeError> {
        let (cols, rows) = checked_size(cols, rows)?;
        Ok(Self {
            parser: vt100::Parser::new(rows, cols, scrollback_rows),
            incomplete: Vec::new(),
            stream: EscapeState::Ground,
            freshness: Freshness::Redrawn,
        })
    }

    /// `(cols, rows)`.
    pub fn size(&self) -> (u16, u16) {
        let (rows, cols) = self.parser.screen().size();
        (cols.get(), rows.get())
    }

    /// Bytes that draw this screen as it stands, scrollback included, into a fresh terminal of
    /// its size: text with its attributes, the cursor, and the modes that change how input is
    /// sent (see `snapshot.rs` for what it leaves out). They start with a reset, are valid UTF-8,
    /// and end with the start of a character still waiting for its rest, if any.
    pub fn snapshot(&self) -> Vec<u8> {
        self.with_incomplete(snapshot::snapshot(self.parser.screen()))
    }

    /// [`Screen::snapshot`] in at most `max` bytes: the oldest rows of the scrollback are left
    /// out, as few as it takes, and a terminal fed it has only the newest ones. When even the
    /// screen without any scrollback is over `max`, it is that, over `max`.
    ///
    /// A terminal that grows taller pulls rows back out of its scrollback, so one fed this reads
    /// as this screen after such a resize only while it kept at least as many rows as it pulls.
    /// Finding how many rows fit draws the snapshot about log2 of the scrollback's rows times.
    pub fn snapshot_within(&self, max: usize) -> Vec<u8> {
        let max = max.saturating_sub(self.incomplete.len());
        self.with_incomplete(snapshot::snapshot_within(self.parser.screen(), max))
    }

    fn with_incomplete(&self, snapshot: String) -> Vec<u8> {
        let mut bytes = snapshot.into_bytes();
        bytes.extend_from_slice(&self.incomplete);
        bytes
    }

    /// Up to `count` rows from index `from` on, cell by cell. Indexes below
    /// [`Screen::scrollback_len`] are the scrollback, oldest first; the screen's rows follow, top
    /// to bottom. Indexes past the last row are left out.
    ///
    /// Each row reads as it does in a terminal fed [`Screen::snapshot`]. Reading scrollback
    /// rows copies the screen once per call; the screen's own rows are read in place. vt100 reads
    /// the scrollback only through a view moved with `&mut`, and moving it is not just a read: it
    /// widens rows narrower than the screen and drops their wrapping, for good.
    pub fn rows(&self, from: usize, count: usize) -> Vec<ScreenRow> {
        let screen = self.parser.screen();
        let (height, _) = screen.size();
        let back = screen.scrollback_len();
        let end = from
            .saturating_add(count)
            .min(back + usize::from(height.get()));
        let mut found = Vec::with_capacity(end.saturating_sub(from));
        if from < back.min(end) {
            let mut view = screen.clone();
            let mut at = from;
            while at < back.min(end) {
                // The view's top row is then scrollback row `at`.
                view.set_scrollback(back - at);
                let page = (back.min(end) - at).min(usize::from(height.get()));
                found.extend(
                    (0..height.get())
                        .take(page)
                        .map(|row| cells::row(&view, row)),
                );
                at += page;
            }
        }
        found.extend(
            (from.max(back)..end)
                .filter_map(|index| u16::try_from(index - back).ok())
                .map(|row| cells::row(screen, row)),
        );
        found
    }

    /// How many rows of scrollback [`Screen::rows`] reads before the screen's. vt100 keeps none
    /// for the alternate screen, so while it is on it is 0 and `rows` reads only that screen.
    pub fn scrollback_len(&self) -> usize {
        self.parser.screen().scrollback_len()
    }

    /// Whether the program has switched to the alternate screen, as full-screen programs do.
    pub fn is_alternate(&self) -> bool {
        self.parser.screen().alternate_screen()
    }

    pub fn cursor(&self) -> Cursor {
        cells::cursor(self.parser.screen())
    }

    /// Whether the program asked for pastes to come bracketed (`ESC [ ? 2004 h`).
    pub fn is_bracketed_paste(&self) -> bool {
        self.parser.screen().bracketed_paste()
    }

    /// Whether the program put the cursor keys in application mode (`DECCKM`, `ESC [ ? 1 h`):
    /// the arrows then send `ESC O A` and the like rather than `ESC [ A`.
    pub fn is_application_cursor(&self) -> bool {
        self.parser.screen().application_cursor()
    }

    /// How the program asked for mouse reports, for a phone's wheel ([`crate::wheel`]).
    pub fn mouse_reports(&self) -> MouseReports {
        let screen = self.parser.screen();
        match (
            screen.mouse_protocol_mode(),
            screen.mouse_protocol_encoding(),
        ) {
            (vt100::MouseProtocolMode::None | vt100::MouseProtocolMode::Press, _) => {
                MouseReports::Off
            }
            (_, vt100::MouseProtocolEncoding::Sgr) => MouseReports::Sgr,
            (_, vt100::MouseProtocolEncoding::Utf8) => MouseReports::Utf8,
            (_, vt100::MouseProtocolEncoding::Default) => MouseReports::X10,
        }
    }

    /// Where `bytes` start the escape sequence they would leave this screen inside, when it
    /// starts in them. Fed only what comes before, the screen stands between sequences, and a
    /// terminal given its [`Screen::snapshot`] then reads the rest exactly as this one would.
    pub fn unfinished_sequence_start(&self, bytes: &[u8]) -> Option<usize> {
        self.stream.unfinished_start(bytes)
    }

    /// The program's output, in pieces of any size: escape sequences and UTF-8 may be split
    /// anywhere.
    pub fn feed(&mut self, bytes: &[u8]) {
        if self.incomplete.is_empty() {
            let (ready, rest) = bytes.split_at(bytes.len() - utf8::incomplete_tail(bytes));
            self.process(ready);
            self.incomplete.extend_from_slice(rest);
        } else {
            let mut joined = std::mem::take(&mut self.incomplete);
            joined.extend_from_slice(bytes);
            let ready = joined.len() - utf8::incomplete_tail(&joined);
            self.process(&joined[..ready]);
            joined.drain(..ready);
            self.incomplete = joined;
        }
    }

    /// Follows the program's terminal to a new size. Text already on the screen is cut or
    /// padded, not reflowed as xterm would; see [`Screen::is_tail_redrawn`].
    pub fn resize(&mut self, cols: u16, rows: u16) -> Result<(), SizeError> {
        let (cols, rows) = checked_size(cols, rows)?;
        if self.parser.screen().size() == (rows, cols) {
            return Ok(());
        }
        self.parser.set_size(rows, cols);
        self.freshness = Freshness::resized(self.parser.screen(), self.stream);
        Ok(())
    }

    /// `readTerminalTail(tabId, rows)`: the last `rows` rows of the current screen, scrollback
    /// left out, joined with `\n`. Blank rows at the bottom are dropped first, and each row ends
    /// at its last written cell, as xterm's `translateToString(true)` has it: erased cells at
    /// the end go, written spaces stay.
    pub fn tail(&self, rows: usize) -> String {
        rows::tail(self.parser.screen(), rows)
    }

    /// Whether answers read from `tail(rows)` can be trusted since the last resize.
    ///
    /// The rule: true when every row `tail(rows)` takes reads exactly as that row would if every
    /// character on the screen from before the last resize had been erased. Such text may be cut
    /// short, or sit where xterm would have reflowed it, so until then a parser's answer on the
    /// tail may differ from the app's. It turns true as the program draws over or erases that
    /// text or scrolls it away, and is always true before the first resize. Pass the screen's
    /// height or more to ask about the whole screen.
    ///
    /// It errs towards false: output that arrived while the resize had split an escape sequence
    /// counts as old until drawn again, as does the screen behind the alternate one once the
    /// program leaves it, and a cursor restored from before the resize makes the whole screen
    /// count as old again. Output the program sent before it learned of the new size counts as
    /// new; xterm lays that out the same way.
    pub fn is_tail_redrawn(&self, rows: usize) -> bool {
        matches!(self.trusted_tail(rows), Some(TrustedTail::Whole(_)))
    }

    /// The bottom of `tail(rows)` drawn since the last resize, for when the program redrew only
    /// its live area there and older rows remain above it.
    ///
    /// The rule: of the rows `tail(rows)` takes, the run that ends at its last row and goes up
    /// while each row reads exactly as it would with every character from before the last resize
    /// erased (the test of [`Screen::is_tail_redrawn`], row by row in place), stopping before the
    /// first row that does not. A row the program drew over only in part, or never drew since,
    /// stops it. `None` when even the last row does not read so: the bottom of the tail is old.
    /// It is the whole `tail(rows)` exactly when `is_tail_redrawn(rows)`.
    ///
    /// The rows above the run are left out, not read as blank, so a parser sees a shorter tail.
    /// That concludes what the whole tail would only when what the parser reads lies inside the
    /// run: each parser's `is_fresh_enough` says when it does.
    pub fn fresh_tail(&self, rows: usize) -> Option<String> {
        self.trusted_tail(rows).map(TrustedTail::into_text)
    }

    /// `tail(rows)` when [`Screen::is_tail_redrawn`], else [`Screen::fresh_tail`], read at once.
    pub fn trusted_tail(&self, rows: usize) -> Option<TrustedTail> {
        let (text, is_whole) = self.freshness.fresh_tail(self.parser.screen(), rows)?;
        Some(if is_whole {
            TrustedTail::Whole(text)
        } else {
            TrustedTail::Fresh(text)
        })
    }

    /// Counts everything on the screen now as drawn before a resize: for a screen rebuilt from a
    /// [`Screen::snapshot`] whose own trust is unknown.
    pub fn distrust(&mut self) {
        self.freshness = Freshness::resized(self.parser.screen(), self.stream);
    }

    fn process(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.parser.process(bytes);
        self.stream = self.stream.after(bytes);
        self.freshness
            .follow(self.parser.screen(), bytes, self.stream);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(cols: u16, rows: u16, bytes: &[u8]) -> Screen {
        let mut screen = Screen::new(cols, rows).unwrap();
        screen.feed(bytes);
        screen
    }

    #[test]
    fn refuses_an_empty_or_absurd_size() {
        assert_eq!(
            Screen::new(0, 24).err(),
            Some(SizeError::OutOfRange { cols: 0, rows: 24 })
        );
        assert!(Screen::new(80, MAX_SIDE + 1).is_err());
        let mut screen = Screen::new(MAX_SIDE, 1).unwrap();
        assert!(screen.resize(80, 0).is_err());
    }

    #[test]
    fn keeps_what_follows_a_character_split_between_pieces() {
        // Fed straight to vt100 0.18.1 (vte 0.15.0), the space is lost: "·思".
        let mut screen = screen(20, 1, b"\xc2");
        screen.feed(b"\xb7 \xe6\x80\x9d");
        assert_eq!(screen.tail(1), "· 思");
        screen.feed(b"\r\xe6");
        screen.feed(b"\x80");
        assert_eq!(screen.tail(1), "· 思");
        screen.feed(b"\x9d");
        assert_eq!(screen.tail(1), "思思");
    }

    #[test]
    fn hands_invalid_bytes_on_as_they_are() {
        let mut screen = screen(20, 1, b"a\xff\xc3");
        screen.feed(b"(b");
        assert_eq!(screen.tail(1), "a(b");
    }

    #[test]
    fn reads_an_escape_sequence_split_between_pieces() {
        let mut screen = screen(20, 2, b"ab\x1b[");
        screen.feed(b"2");
        screen.feed(b";3Hc");
        assert_eq!(screen.tail(2), "ab\n  c");
    }

    #[test]
    fn reads_only_the_current_screen_without_the_blank_rows_below() {
        let screen = screen(10, 4, b"1\r\n2\r\n3\r\n4\r\n5\r\n\r\n");
        assert_eq!(screen.tail(10), "4\n5");
        assert_eq!(screen.tail(1), "5");
    }

    #[test]
    fn tells_the_input_modes_the_program_set_and_a_snapshot_keeps_them() {
        let mut screen = screen(20, 2, b"a");
        assert!(!screen.is_bracketed_paste() && !screen.is_application_cursor());
        screen.feed(b"\x1b[?2004h\x1b[?1h");
        assert!(screen.is_bracketed_paste() && screen.is_application_cursor());
        let copy = self::screen(20, 2, &screen.snapshot());
        assert!(copy.is_bracketed_paste() && copy.is_application_cursor());
        screen.feed(b"\x1b[?2004l\x1b[?1l");
        assert!(!screen.is_bracketed_paste() && !screen.is_application_cursor());
    }

    #[test]
    fn tells_the_mouse_reports_the_program_asked_for_and_a_snapshot_keeps_them() {
        let mut screen = screen(20, 2, b"a");
        assert_eq!(screen.mouse_reports(), MouseReports::Off);
        screen.feed(b"\x1b[?9h");
        assert_eq!(screen.mouse_reports(), MouseReports::Off, "X10 clicks only");
        screen.feed(b"\x1b[?1000h");
        assert_eq!(screen.mouse_reports(), MouseReports::X10);
        screen.feed(b"\x1b[?1005h");
        assert_eq!(screen.mouse_reports(), MouseReports::Utf8);
        screen.feed(b"\x1b[?1003h\x1b[?1006h");
        assert_eq!(screen.mouse_reports(), MouseReports::Sgr);
        let copy = self::screen(20, 2, &screen.snapshot());
        assert_eq!(copy.mouse_reports(), MouseReports::Sgr);
        screen.feed(b"\x1b[?1003l");
        assert_eq!(screen.mouse_reports(), MouseReports::Off);
    }
}

#[cfg(test)]
#[path = "trust_tests.rs"]
mod trust_tests;
