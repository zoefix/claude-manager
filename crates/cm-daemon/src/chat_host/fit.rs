//! Whose size a held terminal has (`remote.md`, 終端機跟著手機): the window's pane, or the phone
//! that last asked for its own. The last to ask wins; the window takes the size back when it
//! attaches, when someone types in it and from its banner, and a resize of the window while a
//! phone has the size is only kept for later. When the phone that has it lets go, the window's
//! own size comes back, or the default with no window.

use std::time::Duration;

use cm_proto::TtySize;
use tokio::time::Instant;

/// The size a terminal nobody sizes has.
pub(crate) const DEFAULT_SIZE: TtySize = TtySize {
    cols: 120,
    rows: 40,
};
/// A window the daemon let go of (a new `claude`, a window that fell behind) attaches again
/// within this long without taking the size back.
const RETURN_GRACE: Duration = Duration::from_secs(30);

/// Who the terminal's size is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SizeOwner {
    /// Nobody: the size stays as it was last.
    #[default]
    Nobody,
    /// The window's pane.
    Window,
    /// The phone of this seat ([`super::PhoneSeat`]), at its size.
    Phone { seat: u64, size: TtySize },
}

/// How soon a size goes to the terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pace {
    /// The window's: once its resizes stop coming, so that a drag resizes once.
    Drag,
    /// A phone's, or one a phone let go of: at most a few a second.
    Claim,
    /// The window took it back: before anything it types next.
    Now,
}

/// A size the terminal is to take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SizeAsk {
    pub(crate) size: TtySize,
    pub(crate) pace: Pace,
}

#[derive(Debug, Default)]
pub(crate) struct Fit {
    owner: SizeOwner,
    /// The window's own size, as it last asked; kept while a phone has the terminal.
    desired: Option<TtySize>,
    /// Until when a window let go of comes back as it was.
    returns_until: Option<Instant>,
}

impl Fit {
    pub(crate) fn owner(&self) -> SizeOwner {
        self.owner
    }

    /// The size of the phone that has the terminal: the size a new `claude` starts at.
    pub(crate) fn phone_size(&self) -> Option<TtySize> {
        match self.owner {
            SizeOwner::Phone { size, .. } => Some(size),
            _ => None,
        }
    }

    /// The window resized its pane: the size to go, unless a phone has the terminal.
    pub(crate) fn window_resized(&mut self, size: TtySize) -> Option<SizeAsk> {
        self.desired = Some(size);
        if matches!(self.owner, SizeOwner::Phone { .. }) {
            return None;
        }
        self.owner = SizeOwner::Window;
        Some(SizeAsk {
            size,
            pace: Pace::Drag,
        })
    }

    /// The window takes the size back: its own size goes at once if a phone had it.
    pub(crate) fn window_took(&mut self) -> Option<SizeAsk> {
        let was = std::mem::replace(&mut self.owner, SizeOwner::Window);
        matches!(was, SizeOwner::Phone { .. }).then(|| SizeAsk {
            size: self.desired.unwrap_or(DEFAULT_SIZE),
            pace: Pace::Now,
        })
    }

    /// A window attached: it takes the size back, unless it comes back from being let go.
    pub(crate) fn window_attached(&mut self, now: Instant) -> Option<SizeAsk> {
        if self.returns_until.take().is_some_and(|until| now <= until) {
            return None;
        }
        self.window_took()
    }

    /// The daemon let the window go, for it to attach again at once.
    pub(crate) fn window_will_return(&mut self, now: Instant) {
        self.returns_until = Some(now + RETURN_GRACE);
    }

    /// The window went. True when the size was its: nobody has it now.
    pub(crate) fn window_left(&mut self) -> bool {
        self.returns_until = None;
        if self.owner != SizeOwner::Window {
            return false;
        }
        self.owner = SizeOwner::Nobody;
        true
    }

    /// The phone of `seat` asks for `size`; the terminal has `applied` now. The size it had
    /// before any phone took it is the window's, should none have asked yet.
    pub(crate) fn claim(&mut self, seat: u64, size: TtySize, applied: Option<TtySize>) -> SizeAsk {
        if !matches!(self.owner, SizeOwner::Phone { .. }) && self.desired.is_none() {
            self.desired = applied;
        }
        self.owner = SizeOwner::Phone { seat, size };
        SizeAsk {
            size,
            pace: Pace::Claim,
        }
    }

    /// The phone of `seat` lets go: if it had the size, the window's comes back, or with no
    /// window the default, and nobody has it.
    pub(crate) fn release(&mut self, seat: u64, has_window: bool) -> Option<SizeAsk> {
        if !matches!(self.owner, SizeOwner::Phone { seat: owner, .. } if owner == seat) {
            return None;
        }
        let size = if has_window {
            self.owner = SizeOwner::Window;
            self.desired.unwrap_or(DEFAULT_SIZE)
        } else {
            self.owner = SizeOwner::Nobody;
            DEFAULT_SIZE
        };
        Some(SizeAsk {
            size,
            pace: Pace::Claim,
        })
    }
}

#[cfg(test)]
#[path = "fit_tests.rs"]
mod tests;
