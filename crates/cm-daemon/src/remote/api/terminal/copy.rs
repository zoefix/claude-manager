//! The daemon's own copy of a terminal for one phone: fed what the terminal log gives out, in
//! order, and what it took is what the phone is sent, so that the phone's screen, which starts
//! from this copy's snapshot, reads as this one does. The copy takes output only up to the start
//! of an escape sequence the output ends inside, and keeps that start for the next, so that a
//! snapshot is never taken in the middle of one.

use std::sync::{Mutex, MutexGuard, PoisonError};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cm_chat_screen::{Screen, SizeError};
use cm_remote::api::TerminalEvent;
use cm_remote::api::limits::{
    TERMINAL_PART_BYTES, TERMINAL_SCROLLBACK_ROWS, TERMINAL_SNAPSHOT_BYTES,
};

use super::backlog::{Backlog, Modes};
use crate::chat_host::ReplayItem;

/// Past this, the start of a sequence that does not end is taken as it is.
const MAX_HELD: usize = 64 * 1024;

pub(crate) struct ScreenCopy {
    screen: Screen,
    generation: u64,
    /// Where the next byte the copy takes stands in this generation's output.
    fed: u64,
    held: Vec<u8>,
    /// The last snapshot sent left the oldest rows of the scrollback out.
    is_short: bool,
}

impl ScreenCopy {
    /// A copy of `generation`'s terminal from the log's base screen, `cols` by `rows`, and what
    /// the log kept after it, which ends at `next`.
    pub(crate) fn rebuilt(
        generation: u64,
        (cols, rows): (u16, u16),
        snapshot: &[u8],
        rest: Vec<ReplayItem>,
        next: u64,
    ) -> Result<Self, SizeError> {
        let mut copy = Self {
            screen: Screen::with_scrollback(cols, rows, TERMINAL_SCROLLBACK_ROWS)?,
            generation,
            fed: 0,
            held: Vec::new(),
            is_short: false,
        };
        copy.feed(snapshot.to_vec());
        copy.take(rest, None);
        copy.caught_up(next);
        Ok(copy)
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    /// Where the terminal log stands for this copy: what it read, what it holds included.
    pub(crate) fn read(&self) -> u64 {
        self.fed + self.held.len() as u64
    }

    /// The log gave out everything up to `next`.
    pub(crate) fn caught_up(&mut self, next: u64) {
        self.fed = next.saturating_sub(self.held.len() as u64);
    }

    pub(crate) fn size(&self) -> (u16, u16) {
        self.screen.size()
    }

    pub(crate) fn modes(&self, is_desktop_watching: bool) -> Modes {
        let (cols, rows) = self.screen.size();
        Modes {
            generation: self.generation,
            cols,
            rows,
            is_bracketed_paste: self.screen.is_bracketed_paste(),
            is_application_cursor: self.screen.is_application_cursor(),
            mouse: self.screen.mouse_reports(),
            is_desktop_watching,
        }
    }

    /// Takes what the log gave out after the last time, in order, and hands each piece and size
    /// change to `backlog` for the phone. True when the phone needs a fresh screen instead: too
    /// much waits for it, or its screen would differ from this one after a size change.
    pub(crate) fn take(
        &mut self,
        items: Vec<ReplayItem>,
        backlog: Option<&Mutex<Backlog>>,
    ) -> bool {
        let mut needs_screen = false;
        for item in items {
            match item {
                ReplayItem::Output(bytes) => {
                    let at = self.fed;
                    let fed = self.feed(bytes);
                    if let Some(backlog) = backlog {
                        needs_screen |= lock(backlog).output(self.generation, at, fed);
                    }
                }
                ReplayItem::Resize(size) => {
                    let (cols, rows) = (size.cols(), size.rows());
                    let (_, before) = self.screen.size();
                    if self.screen.resize(cols, rows).is_err() {
                        continue;
                    }
                    // A taller screen pulls rows back out of the scrollback: one the phone was
                    // sent short has fewer to pull than this one.
                    if self.is_short && rows > before {
                        needs_screen = true;
                    } else if let Some(backlog) = backlog {
                        lock(backlog).resize(self.generation, cols, rows);
                    }
                }
            }
        }
        needs_screen
    }

    /// Feeds `bytes` after what was held, up to where an unfinished sequence starts; returns what
    /// it fed.
    fn feed(&mut self, bytes: Vec<u8>) -> Vec<u8> {
        let mut data = std::mem::take(&mut self.held);
        data.extend_from_slice(&bytes);
        let cut = match self.screen.unfinished_sequence_start(&data) {
            Some(start) if data.len() - start <= MAX_HELD => start,
            _ => data.len(),
        };
        self.held = data.split_off(cut);
        self.screen.feed(&data);
        self.fed += data.len() as u64;
        data
    }

    /// A `screen` of this copy as it stands, in parts: the oldest rows of the scrollback left out
    /// when it would not fit [`TERMINAL_SNAPSHOT_BYTES`] otherwise.
    pub(crate) fn screen(&mut self) -> Vec<TerminalEvent> {
        let whole = self.screen.snapshot();
        self.is_short = whole.len() > TERMINAL_SNAPSHOT_BYTES;
        let bytes = if self.is_short {
            self.screen.snapshot_within(TERMINAL_SNAPSHOT_BYTES)
        } else {
            whole
        };
        let (cols, rows) = self.screen.size();
        let pieces: Vec<&[u8]> = bytes.chunks(TERMINAL_PART_BYTES).collect();
        let parts = u32::try_from(pieces.len().max(1)).unwrap_or(u32::MAX);
        if pieces.is_empty() {
            return vec![screen_part(self.generation, (cols, rows), (1, 1), b"")];
        }
        pieces
            .into_iter()
            .zip(1..)
            .map(|(piece, part)| screen_part(self.generation, (cols, rows), (part, parts), piece))
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn screen_now(&self) -> &Screen {
        &self.screen
    }
}

fn lock(backlog: &Mutex<Backlog>) -> MutexGuard<'_, Backlog> {
    // Plain values; whole after any panic.
    backlog.lock().unwrap_or_else(PoisonError::into_inner)
}

fn screen_part(
    generation: u64,
    (cols, rows): (u16, u16),
    (part, parts): (u32, u32),
    bytes: &[u8],
) -> TerminalEvent {
    TerminalEvent::Screen {
        generation,
        cols,
        rows,
        part,
        parts,
        data: STANDARD.encode(bytes),
    }
}

#[cfg(test)]
#[path = "copy_tests.rs"]
mod tests;
