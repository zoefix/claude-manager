//! When a terminal the daemon reads takes the size it is asked for (stage2.md, 畫面信任 2; and
//! `remote.md`, 終端機跟著手機): a window's resize once none followed for [`RESIZE_QUIET`], a
//! phone's at most once every [`TERMINAL_FIT_INTERVAL`], the window taking it back at once; and
//! each, while the runner reads the screen for a mode switch, an image or a dialog, until it is
//! done or [`RESIZE_HOLD`] passed since the first waited.

use std::time::Duration;

use cm_proto::TtySize;
use cm_remote::api::limits::TERMINAL_FIT_INTERVAL;
use tokio::sync::watch;
use tokio::time::Instant;

use super::super::fit::{Pace, SizeAsk};

/// A window's resize waits this long for the next, so that dragging a window resizes once.
pub(crate) const RESIZE_QUIET: Duration = Duration::from_millis(150);
/// A resize waits at most this long for the screen operation under way.
pub(crate) const RESIZE_HOLD: Duration = Duration::from_secs(3);

/// What waits to go: the size, when it may, and since when one has waited.
#[derive(Debug, Clone, Copy)]
struct Waiting {
    ask: SizeAsk,
    due: Instant,
    first: Instant,
}

pub(crate) struct SizePace {
    pub(super) hold: watch::Receiver<bool>,
    pub(super) asks: watch::Receiver<Option<SizeAsk>>,
    /// The size the terminal has, as far as this pace knows.
    applied: Option<TtySize>,
    waiting: Option<Waiting>,
    last_applied: Option<Instant>,
}

impl SizePace {
    pub(crate) fn new(
        hold: watch::Receiver<bool>,
        asks: watch::Receiver<Option<SizeAsk>>,
        applied: Option<TtySize>,
    ) -> Self {
        let mut pace = Self {
            hold,
            asks,
            applied,
            waiting: None,
            last_applied: None,
        };
        pace.asks.mark_changed();
        pace.take_ask();
        pace
    }

    /// Takes in the size asked for last, if it changed.
    pub(crate) fn take_ask(&mut self) {
        if !self.asks.has_changed().unwrap_or(false) {
            return;
        }
        let Some(ask) = *self.asks.borrow_and_update() else {
            return;
        };
        if Some(ask.size) == self.applied {
            self.waiting = None;
            return;
        }
        let now = Instant::now();
        let first = self.waiting.map_or(now, |waiting| waiting.first);
        let due = match ask.pace {
            Pace::Drag => now + RESIZE_QUIET,
            Pace::Claim => self
                .last_applied
                .map_or(now, |last| (last + TERMINAL_FIT_INTERVAL).max(now)),
            Pace::Now => now,
        };
        self.waiting = Some(Waiting { ask, due, first });
    }

    /// Whether the window took the size back and its size waits: nothing it types goes first.
    pub(crate) fn is_urgent(&self) -> bool {
        self.waiting
            .is_some_and(|waiting| waiting.ask.pace == Pace::Now)
    }

    /// The terminal took `size`.
    pub(crate) fn applied(&mut self, size: TtySize) {
        self.applied = Some(size);
        self.last_applied = Some(Instant::now());
    }

    /// Resolves with the size once it may go; never while none waits. Dropped half way, it
    /// starts over where it was.
    pub(crate) async fn due(&mut self) -> TtySize {
        loop {
            self.take_ask();
            let Some(waiting) = self.waiting else {
                if self.asks.changed().await.is_err() {
                    return std::future::pending().await;
                }
                // `changed` saw the new size: `take_ask` reads it next.
                self.asks.mark_changed();
                continue;
            };
            tokio::select! {
                biased;
                changed = self.asks.changed() => {
                    if changed.is_ok() {
                        self.asks.mark_changed();
                    }
                    continue;
                }
                () = tokio::time::sleep_until(waiting.due) => {}
            }
            let limit = waiting.first + RESIZE_HOLD;
            while *self.hold.borrow_and_update() && Instant::now() < limit {
                tokio::select! {
                    changed = self.hold.changed() => if changed.is_err() { break },
                    () = tokio::time::sleep_until(limit) => {}
                }
            }
            // A size asked for meanwhile goes in its place, unless it has to wait longer.
            self.take_ask();
            match self.waiting.take() {
                Some(now) if now.due <= Instant::now() => return now.ask.size,
                still => self.waiting = still,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Tap;
    use super::*;

    fn size(cols: u16) -> TtySize {
        TtySize { cols, rows: 30 }
    }

    fn asking(asks: &watch::Sender<Option<SizeAsk>>, cols: u16, pace: Pace) {
        asks.send_replace(Some(SizeAsk {
            size: size(cols),
            pace,
        }));
    }

    #[tokio::test(start_paused = true)]
    async fn a_resize_waits_for_the_next_and_for_the_screen_at_most_a_while() {
        let tap = Tap::default();
        let asks = watch::Sender::new(None);
        let mut pace = SizePace::new(tap.screen_hold(), asks.subscribe(), Some(size(70)));
        let started = Instant::now();
        asking(&asks, 80, Pace::Drag);
        tokio::time::advance(Duration::from_millis(100)).await;
        asking(&asks, 90, Pace::Drag);
        assert_eq!(pace.due().await, size(90));
        pace.applied(size(90));
        assert_eq!(
            started.elapsed(),
            Duration::from_millis(250),
            "one, once quiet"
        );

        tap.hold_resizes(true);
        let started = Instant::now();
        asking(&asks, 100, Pace::Drag);
        assert_eq!(pace.due().await, size(100));
        pace.applied(size(100));
        assert_eq!(started.elapsed(), RESIZE_HOLD, "held, at most this long");

        let started = Instant::now();
        asking(&asks, 110, Pace::Drag);
        let release = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            tap.hold_resizes(false);
        };
        let (due, ()) = tokio::join!(pace.due(), release);
        assert_eq!(due, size(110));
        assert_eq!(
            started.elapsed(),
            Duration::from_secs(1),
            "until the screen is read"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_phones_sizes_go_a_few_a_second_the_last_one_last() {
        let tap = Tap::default();
        let asks = watch::Sender::new(None);
        let mut pace = SizePace::new(tap.screen_hold(), asks.subscribe(), Some(size(120)));
        let started = Instant::now();
        asking(&asks, 46, Pace::Claim);
        assert_eq!(pace.due().await, size(46));
        pace.applied(size(46));
        assert_eq!(started.elapsed(), Duration::ZERO, "the first at once");
        asking(&asks, 50, Pace::Claim);
        tokio::time::advance(Duration::from_millis(50)).await;
        asking(&asks, 60, Pace::Claim);
        assert_eq!(pace.due().await, size(60));
        pace.applied(size(60));
        assert_eq!(started.elapsed(), TERMINAL_FIT_INTERVAL);
        // The size it has already goes nowhere.
        asking(&asks, 60, Pace::Claim);
        pace.take_ask();
        assert!(pace.waiting.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn the_window_taking_it_back_goes_at_once_but_waits_for_the_screen() {
        let tap = Tap::default();
        let asks = watch::Sender::new(None);
        let mut pace = SizePace::new(tap.screen_hold(), asks.subscribe(), Some(size(46)));
        asking(&asks, 120, Pace::Now);
        pace.take_ask();
        assert!(pace.is_urgent());
        let started = Instant::now();
        assert_eq!(pace.due().await, size(120));
        pace.applied(size(120));
        assert_eq!(started.elapsed(), Duration::ZERO);
        assert!(!pace.is_urgent());

        // Taken back before the phone's size went: nothing goes.
        asking(&asks, 46, Pace::Claim);
        pace.take_ask();
        asking(&asks, 120, Pace::Now);
        pace.take_ask();
        assert!(pace.waiting.is_none());

        tap.hold_resizes(true);
        asking(&asks, 46, Pace::Claim);
        assert_eq!(pace.due().await, size(46));
        pace.applied(size(46));
        let started = Instant::now();
        asking(&asks, 120, Pace::Now);
        assert_eq!(pace.due().await, size(120));
        assert_eq!(started.elapsed(), RESIZE_HOLD, "held, at most this long");
    }

    #[tokio::test(start_paused = true)]
    async fn a_size_asked_while_it_waits_goes() {
        let tap = Tap::default();
        let asks = watch::Sender::new(None);
        let mut pace = SizePace::new(tap.screen_hold(), asks.subscribe(), Some(size(120)));
        let ask = async {
            tokio::time::sleep(Duration::from_millis(10)).await;
            asking(&asks, 46, Pace::Claim);
        };
        let (due, ()) = tokio::join!(pace.due(), ask);
        assert_eq!(due, size(46));
    }

    #[tokio::test(start_paused = true)]
    async fn a_size_asked_before_the_pace_began_goes_too() {
        let tap = Tap::default();
        let asks = watch::Sender::new(Some(SizeAsk {
            size: size(46),
            pace: Pace::Claim,
        }));
        let mut pace = SizePace::new(tap.screen_hold(), asks.subscribe(), Some(size(120)));
        assert_eq!(pace.due().await, size(46));
        let mut same = SizePace::new(tap.screen_hold(), asks.subscribe(), Some(size(46)));
        same.take_ask();
        assert!(same.waiting.is_none(), "a new `claude` started at it");
    }
}
