//! What one opening of a terminal waits to send the phone, in order: the follower puts in what
//! its copy of the screen took, the session takes out what may go now. Output goes at most once
//! every [`TERMINAL_OUTPUT_INTERVAL`], at most [`TERMINAL_PART_BYTES`] at a time; more than
//! [`TERMINAL_BACKLOG_BYTES`] of it waiting is dropped for a fresh screen. Bytes stay in memory
//! only, and `Debug` never shows them.

use std::collections::VecDeque;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cm_chat_screen::wheel::MouseReports;
use cm_remote::api::limits::{
    TERMINAL_BACKLOG_BYTES, TERMINAL_OUTPUT_INTERVAL, TERMINAL_PART_BYTES,
};
use cm_remote::api::{TerminalEndReason, TerminalEvent};
use tokio::time::Instant;

/// What around an event a message adds, for what the channel can still take.
const AROUND: usize = 128;

/// The terminal as the follower's copy last stood: what keys and pastes are made for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Modes {
    pub(crate) generation: u64,
    pub(crate) cols: u16,
    pub(crate) rows: u16,
    pub(crate) is_bracketed_paste: bool,
    pub(crate) is_application_cursor: bool,
    /// How the program takes the wheel.
    pub(crate) mouse: MouseReports,
    pub(crate) is_desktop_watching: bool,
}

enum Item {
    Screen(TerminalEvent),
    Output {
        generation: u64,
        at: u64,
        bytes: Vec<u8>,
    },
    Resize {
        generation: u64,
        cols: u16,
        rows: u16,
    },
    Other(TerminalEvent),
}

#[derive(Default)]
pub(crate) struct Backlog {
    items: VecDeque<Item>,
    /// Output waiting, in bytes.
    waiting: usize,
    last_output: Option<Instant>,
    /// A `chatTerminal.resync` cleared what waited: nothing goes until the next screen.
    is_awaiting_screen: bool,
    ended: Option<TerminalEndReason>,
    is_ended_taken: bool,
    /// The opening is over for the phone: no key or paste goes in any more.
    is_closed: bool,
    pub(crate) modes: Modes,
    /// The last `n` of `chatTerminal.keys` pressed.
    pub(crate) last_keys: u64,
}

impl Backlog {
    pub(crate) fn new(modes: Modes) -> Self {
        Self {
            modes,
            ..Self::default()
        }
    }

    /// Output the follower's copy took, starting at `at` of `generation`'s. True when more waits
    /// than the phone is sent: then make a fresh screen instead.
    pub(crate) fn output(&mut self, generation: u64, at: u64, bytes: Vec<u8>) -> bool {
        if self.is_awaiting_screen || bytes.is_empty() {
            return false;
        }
        self.waiting += bytes.len();
        match self.items.back_mut() {
            Some(Item::Output {
                generation: last,
                at: start,
                bytes: kept,
            }) if *last == generation && *start + kept.len() as u64 == at => {
                kept.extend_from_slice(&bytes);
            }
            _ => self.items.push_back(Item::Output {
                generation,
                at,
                bytes,
            }),
        }
        self.waiting > TERMINAL_BACKLOG_BYTES
    }

    pub(crate) fn resize(&mut self, generation: u64, cols: u16, rows: u16) {
        if !self.is_awaiting_screen {
            self.items.push_back(Item::Resize {
                generation,
                cols,
                rows,
            });
        }
    }

    /// `relaunching` or `desktop`, in order with the rest.
    pub(crate) fn event(&mut self, event: TerminalEvent) {
        self.items.push_back(Item::Other(event));
    }

    /// A fresh screen in `parts`: what waited of the screen before goes.
    pub(crate) fn screen(&mut self, parts: Vec<TerminalEvent>) {
        self.items.retain(|item| matches!(item, Item::Other(_)));
        self.waiting = 0;
        self.items.extend(parts.into_iter().map(Item::Screen));
        self.is_awaiting_screen = false;
    }

    /// `chatTerminal.resync`, or the same terminal opened again: nothing that waited goes, and
    /// the next event is a screen.
    pub(crate) fn resync(&mut self) {
        self.items.clear();
        self.waiting = 0;
        self.is_awaiting_screen = true;
    }

    /// The opening ends once what waits is out. Only the first reason counts.
    pub(crate) fn end(&mut self, reason: TerminalEndReason) {
        self.ended.get_or_insert(reason);
        self.is_closed = true;
    }

    pub(crate) fn close(&mut self) {
        self.is_closed = true;
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.is_closed
    }

    /// When an output that waits may go: the follower wakes the session then.
    pub(crate) fn output_due(&self) -> Option<Instant> {
        let is_waiting = self
            .items
            .iter()
            .any(|item| matches!(item, Item::Output { .. }));
        if !is_waiting || self.is_awaiting_screen {
            return None;
        }
        Some(
            self.last_output
                .map_or_else(Instant::now, |last| last + TERMINAL_OUTPUT_INTERVAL),
        )
    }

    /// What may go now, in order, while the channel takes `room` more bytes; `ended` last.
    pub(crate) fn take(&mut self, now: Instant, room: usize) -> Vec<TerminalEvent> {
        let mut taken = Vec::new();
        if self.is_ended_taken {
            return taken;
        }
        let mut room = room;
        while !self.is_awaiting_screen && room > 0 {
            let Some(item) = self.items.pop_front() else {
                break;
            };
            let event = match item {
                Item::Screen(event) | Item::Other(event) => event,
                Item::Resize {
                    generation,
                    cols,
                    rows,
                } => TerminalEvent::Resize {
                    generation,
                    cols,
                    rows,
                },
                Item::Output {
                    generation,
                    at,
                    mut bytes,
                } => {
                    let is_due = self
                        .last_output
                        .is_none_or(|last| now >= last + TERMINAL_OUTPUT_INTERVAL);
                    if !is_due {
                        self.items.push_front(Item::Output {
                            generation,
                            at,
                            bytes,
                        });
                        break;
                    }
                    let rest = bytes.split_off(bytes.len().min(TERMINAL_PART_BYTES));
                    self.waiting = self.waiting.saturating_sub(bytes.len());
                    if !rest.is_empty() {
                        self.items.push_front(Item::Output {
                            generation,
                            at: at + bytes.len() as u64,
                            bytes: rest,
                        });
                    }
                    self.last_output = Some(now);
                    TerminalEvent::Output {
                        generation,
                        at,
                        data: STANDARD.encode(&bytes),
                    }
                }
            };
            room = room.saturating_sub(size_of(&event) + AROUND);
            taken.push(event);
        }
        let is_drained = self.items.is_empty() || self.is_awaiting_screen;
        if let Some(reason) = self.ended
            && is_drained
            && !self.is_ended_taken
        {
            self.is_ended_taken = true;
            taken.push(TerminalEvent::Ended { reason });
        }
        taken
    }
}

fn size_of(event: &TerminalEvent) -> usize {
    match event {
        TerminalEvent::Screen { data, .. } | TerminalEvent::Output { data, .. } => data.len(),
        _ => 0,
    }
}

#[cfg(test)]
#[path = "backlog_tests.rs"]
mod tests;
