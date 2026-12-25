//! What the daemon's own runner of a host's conversation follows (stage2.md, 誰餵它): where
//! each role's log stands and how the roles and the host fare, as a watch the keepers update in
//! passing, and the bridge's newest lines in memory. Nothing here waits for the runner: one
//! that falls behind reads the rest from the line log on disk, or rebuilds from the terminal
//! log's snapshot.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use bytes::Bytes;
use cm_proto::{ChatHostEndedBy, ChatHostRole, ErrorCode, ExitStatus};
use tokio::sync::watch;

mod pace;
mod read;

pub(crate) use pace::{RESIZE_HOLD, SizePace};
pub(crate) use read::TerminalRead;

/// The bridge's newest lines kept in memory for the runner: at most this many...
const RING_LINES: usize = 1024;
/// ...and this many bytes.
const RING_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TapRole {
    Starting,
    Running,
    /// `status` is none when the account stopping ended it.
    Exited {
        status: Option<ExitStatus>,
    },
    Failed {
        code: ErrorCode,
    },
}

impl TapRole {
    pub(crate) fn is_over(self) -> bool {
        matches!(self, Self::Exited { .. } | Self::Failed { .. })
    }
}

/// One role's session as the runner sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RoleTap {
    pub(crate) generation: u64,
    pub(crate) state: TapRole,
    /// Its program is started once its account's conversations are in place.
    pub(crate) awaits_records: bool,
    /// The position the next output gets: bytes of the terminal, or the bridge's next line.
    pub(crate) next: u64,
    /// Counts the terminal's size changes.
    pub(crate) resizes: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct TapState {
    pub(crate) terminal: Option<RoleTap>,
    pub(crate) bridge: Option<RoleTap>,
    /// The account is stopping; its sessions end next.
    pub(crate) is_account_stopping: bool,
    /// The conversation ends here for good: a rebuild that waits its turn never gets it.
    pub(crate) is_ending: bool,
    pub(crate) ended: Option<ChatHostEndedBy>,
    pub(crate) is_removed: bool,
    /// The runners that have the host for themselves (`chat_host/seat.rs`).
    pub(crate) seats: usize,
    /// The host is about to be removed: such a runner lets it go.
    pub(crate) is_leaving: bool,
}

impl TapState {
    fn role_mut(&mut self, role: ChatHostRole) -> &mut Option<RoleTap> {
        match role {
            ChatHostRole::Terminal => &mut self.terminal,
            ChatHostRole::Bridge => &mut self.bridge,
        }
    }
}

#[derive(Default)]
struct Ring {
    generation: u64,
    lines: VecDeque<(u64, Bytes)>,
    bytes: usize,
}

pub(crate) struct Tap {
    state: watch::Sender<TapState>,
    /// Only a host the daemon runs keeps lines in memory.
    is_followed: AtomicBool,
    ring: Mutex<Ring>,
    /// The runner reads the screen for something under way: a viewer's resize waits.
    hold: watch::Sender<bool>,
}

impl Default for Tap {
    fn default() -> Self {
        Self {
            state: watch::Sender::new(TapState::default()),
            is_followed: AtomicBool::new(false),
            ring: Mutex::new(Ring::default()),
            hold: watch::Sender::new(false),
        }
    }
}

impl Tap {
    pub(crate) fn subscribe(&self) -> watch::Receiver<TapState> {
        self.state.subscribe()
    }

    pub(crate) fn has_seat(&self) -> bool {
        self.state.borrow().seats > 0
    }

    /// Whether the host waits for its runner to let go, to be removed then.
    pub(crate) fn is_leaving(&self) -> bool {
        self.state.borrow().is_leaving
    }

    pub(crate) fn follow(&self) {
        self.is_followed.store(true, Ordering::Release);
    }

    pub(crate) fn is_followed(&self) -> bool {
        self.is_followed.load(Ordering::Acquire)
    }

    pub(crate) fn hold_resizes(&self, is_held: bool) {
        self.hold
            .send_if_modified(|held| std::mem::replace(held, is_held) != is_held);
    }

    /// True while the runner reads the screen for something under way, so that what a phone
    /// types waits for it.
    pub(crate) fn screen_hold(&self) -> watch::Receiver<bool> {
        self.hold.subscribe()
    }

    fn ring(&self) -> MutexGuard<'_, Ring> {
        self.ring.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn change(&self, change: impl FnOnce(&mut TapState)) {
        self.state.send_if_modified(|state| {
            let before = state.clone();
            change(state);
            *state != before
        });
    }

    pub(crate) fn role_reserved(&self, role: ChatHostRole, generation: u64, next: u64) {
        self.change(|state| {
            *state.role_mut(role) = Some(RoleTap {
                generation,
                state: TapRole::Starting,
                awaits_records: false,
                next,
                resizes: 0,
            });
        });
    }

    pub(crate) fn role_state(&self, role: ChatHostRole, generation: u64, to: TapRole) {
        self.change(|state| {
            if let Some(tap) = state
                .role_mut(role)
                .as_mut()
                .filter(|tap| tap.generation == generation)
            {
                tap.state = to;
            }
        });
    }

    pub(crate) fn awaits_records(&self, role: ChatHostRole, generation: u64, is_waiting: bool) {
        self.change(|state| {
            if let Some(tap) = state
                .role_mut(role)
                .as_mut()
                .filter(|tap| tap.generation == generation)
            {
                tap.awaits_records = is_waiting;
            }
        });
    }

    pub(crate) fn terminal_moved(&self, generation: u64, next: u64, is_resized: bool) {
        self.change(|state| {
            if let Some(tap) = state
                .terminal
                .as_mut()
                .filter(|tap| tap.generation == generation)
            {
                tap.next = next;
                tap.resizes += u64::from(is_resized);
            }
        });
    }

    /// Lines the bridge finished, `bytes` each ending with a newline, from line `from`.
    pub(crate) fn bridge_lines(&self, generation: u64, from: u64, bytes: &Bytes, next: u64) {
        if self.is_followed.load(Ordering::Acquire) {
            let mut ring = self.ring();
            if ring.generation != generation {
                *ring = Ring {
                    generation,
                    ..Ring::default()
                };
            }
            let mut start = 0;
            let ends = bytes.iter().enumerate().filter(|(_, byte)| **byte == b'\n');
            for (number, (index, _)) in (from..).zip(ends) {
                let line = bytes.slice(start..index);
                start = index + 1;
                ring.bytes += line.len();
                ring.lines.push_back((number, line));
            }
            while ring.lines.len() > RING_LINES || ring.bytes > RING_BYTES {
                match ring.lines.pop_front() {
                    Some((_, dropped)) => ring.bytes -= dropped.len(),
                    None => break,
                }
            }
        }
        self.change(|state| {
            if let Some(tap) = state
                .bridge
                .as_mut()
                .filter(|tap| tap.generation == generation)
            {
                tap.next = next;
            }
        });
    }

    /// Bridge `generation` ended and the runner read all it wrote: memory keeps none of it.
    pub(crate) fn forget_lines(&self, generation: u64) {
        let mut ring = self.ring();
        if ring.generation == generation {
            *ring = Ring {
                generation,
                ..Ring::default()
            };
        }
    }

    /// The lines after `after` up to `until`, newline left out; `None` when memory no longer
    /// has all of them.
    pub(crate) fn lines_after(
        &self,
        generation: u64,
        after: u64,
        until: u64,
    ) -> Option<Vec<(u64, Bytes)>> {
        let ring = self.ring();
        if after + 1 >= until {
            return Some(Vec::new());
        }
        let first = ring.lines.front()?.0;
        if ring.generation != generation || first > after + 1 {
            return None;
        }
        let skip = usize::try_from(after + 1 - first).ok()?;
        Some(
            ring.lines
                .iter()
                .skip(skip)
                .take_while(|(number, _)| *number < until)
                .cloned()
                .collect(),
        )
    }
}

#[cfg(test)]
pub(crate) mod fixture;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_newest_lines_and_says_when_it_lost_some() {
        let tap = Tap::default();
        tap.role_reserved(ChatHostRole::Bridge, 1, 1);
        tap.bridge_lines(1, 1, &Bytes::from_static(b"a\nb\n"), 3);
        assert_eq!(tap.lines_after(1, 0, 3), None, "not followed: nothing kept");
        tap.follow();
        tap.bridge_lines(1, 3, &Bytes::from_static(b"c\nd\n"), 5);
        let after = tap.lines_after(1, 3, 5).unwrap();
        assert_eq!(after, [(4, Bytes::from_static(b"d"))]);
        assert_eq!(tap.lines_after(1, 1, 5), None, "line 2 was never kept");
        assert_eq!(tap.lines_after(1, 4, 5), Some(Vec::new()));
        assert_eq!(tap.lines_after(2, 3, 5), None, "another bridge's");
        assert_eq!(tap.subscribe().borrow().bridge.unwrap().next, 5);

        let many: Vec<u8> = (0..RING_LINES + 10).flat_map(|_| *b"x\n").collect();
        tap.bridge_lines(1, 5, &Bytes::from(many), 5 + RING_LINES as u64 + 10);
        let next = 5 + RING_LINES as u64 + 10;
        assert_eq!(tap.lines_after(1, 4, next), None);
        assert_eq!(tap.lines_after(1, 20, next).unwrap().len(), RING_LINES - 6);
    }

    #[test]
    fn lets_go_of_an_ended_bridges_lines_once_they_were_read() {
        let tap = Tap::default();
        tap.follow();
        tap.role_reserved(ChatHostRole::Bridge, 1, 1);
        tap.bridge_lines(1, 1, &Bytes::from_static(b"a\nb\n"), 3);
        tap.forget_lines(2);
        assert_eq!(
            tap.lines_after(1, 0, 3).unwrap().len(),
            2,
            "another bridge's"
        );
        tap.forget_lines(1);
        assert_eq!(tap.lines_after(1, 0, 3), None);
        assert_eq!(tap.ring().bytes, 0);
        // A line that still came is kept, and read from memory.
        tap.bridge_lines(1, 3, &Bytes::from_static(b"c\n"), 4);
        assert_eq!(
            tap.lines_after(1, 2, 4),
            Some(vec![(3, Bytes::from_static(b"c"))])
        );
    }

    #[test]
    fn tells_only_what_changed_and_only_of_the_role_it_is() {
        let tap = Tap::default();
        let mut watching = tap.subscribe();
        tap.role_reserved(ChatHostRole::Terminal, 2, 0);
        assert!(watching.has_changed().unwrap());
        watching.borrow_and_update();
        tap.role_state(ChatHostRole::Terminal, 1, TapRole::Running);
        tap.terminal_moved(1, 10, true);
        assert!(!watching.has_changed().unwrap(), "an older session's");
        tap.terminal_moved(2, 10, true);
        let terminal = watching.borrow_and_update().terminal.unwrap();
        assert_eq!((terminal.next, terminal.resizes), (10, 1));
        tap.change(|state| state.is_removed = false);
        assert!(!watching.has_changed().unwrap());
    }
}
