//! Follows a conversation's terminal for one phone the way the daemon's runner reads it for
//! itself (stage2.md, 誰餵它): never one of the terminal's viewers, never a hold on the screen.
//! It watches the host's tap, reads what the terminal log gave out after where it stands into its
//! own [`ScreenCopy`], and hands that to the opening's backlog; whatever it cannot follow (a new
//! `claude`, a position the log no longer keeps, too much waiting) it sends as a fresh screen. To
//! a phone given `chatTerminalFit` it says whose the terminal's size is after each fresh screen
//! and as it changes. It ends the opening when the conversation's `claude` ends for good, the
//! account stops, the host goes, the phone may no longer use the terminal, or it was open
//! [`TERMINAL_OPEN_LIMIT`].

use std::sync::Arc;
use std::time::Duration;

use cm_proto::ChatHostEndedBy;
use cm_remote::api::limits::{TERMINAL_OPEN_LIMIT, TERMINAL_OUTPUT_INTERVAL};
use cm_remote::api::{Method, PhoneFeature, TerminalEndReason, TerminalEvent, TerminalOwner};
use tokio::sync::watch;
use tokio::time::Instant;

use super::copy::ScreenCopy;
use super::opening::Opening;
use super::room;
use crate::chat_host::{ReplayItem, SizeOwner, TapState, TerminalRead};
use crate::remote::api::session::{Allowed, Given, allowed_now, given_now};
use crate::remote::service::Wake;

/// More than this at once is fed off the async threads.
const INLINE_BYTES: usize = 64 * 1024;
/// How often it looks at what no tap change tells: the window, the switches, the clock.
const LOOK_EVERY: Duration = Duration::from_millis(250);

pub(crate) struct Follower {
    pub(crate) opening: Arc<Opening>,
    pub(crate) wake: Wake,
    pub(crate) allowed: Allowed,
    pub(crate) given: Given,
    /// How long the opening lasts.
    pub(crate) lasts: Duration,
    /// Its place among the terminals phones have open, freed as it ends.
    _seat: room::Seat,
    copy: Option<ScreenCopy>,
    is_relaunch_told: bool,
    told_watching: bool,
    owners: watch::Receiver<SizeOwner>,
    told_owner: Option<TerminalOwner>,
}

enum Woke {
    Tap,
    Gone,
    Resync,
    Look,
    Owner,
    TimeUp,
    Stopped,
}

impl Follower {
    pub(crate) fn new(
        opening: Arc<Opening>,
        (wake, allowed, given): (Wake, Allowed, Given),
        lasts: Duration,
        seat: room::Seat,
    ) -> Self {
        let told_watching = opening.backlog().modes.is_desktop_watching;
        let owners = opening.host().size_owners();
        Self {
            opening,
            wake,
            allowed,
            given,
            lasts,
            _seat: seat,
            copy: None,
            is_relaunch_told: false,
            told_watching,
            owners,
            told_owner: None,
        }
    }

    pub(crate) async fn run(mut self) {
        let host = Arc::clone(self.opening.host());
        let mut tap = host.tap.subscribe();
        let ends_at = Instant::now() + self.lasts.min(TERMINAL_OPEN_LIMIT);
        let reason = loop {
            let state = tap.borrow_and_update().clone();
            if let Some(reason) = self.step(&state).await {
                break reason;
            }
            self.wake.wake();
            let look = if self.opening.backlog().output_due().is_some() {
                TERMINAL_OUTPUT_INTERVAL
            } else {
                LOOK_EVERY
            };
            let woke = tokio::select! {
                changed = tap.changed() => if changed.is_ok() { Woke::Tap } else { Woke::Gone },
                () = self.opening.resync.notified() => Woke::Resync,
                () = self.opening.stop.notified() => Woke::Stopped,
                changed = self.owners.changed() => if changed.is_ok() { Woke::Owner } else { Woke::Gone },
                () = tokio::time::sleep(look) => Woke::Look,
                () = tokio::time::sleep_until(ends_at) => Woke::TimeUp,
            };
            match woke {
                Woke::Tap | Woke::Look => {}
                Woke::Owner => self.tell_owner(false),
                Woke::Gone => break TerminalEndReason::HostGone,
                // Ended from outside, with its own reason: nothing more to follow.
                Woke::Stopped => break TerminalEndReason::ClosedOnComputer,
                Woke::TimeUp => break TerminalEndReason::TimeUp,
                Woke::Resync => {
                    self.send_screen().await;
                    let watching = self.opening.host().is_terminal_watched();
                    self.tell_watching(watching, true);
                    self.tell_owner(true);
                }
            }
        };
        self.opening.backlog().end(reason);
        self.wake.wake();
    }

    /// Follows what changed; the reason the opening ends, once it does.
    async fn step(&mut self, state: &TapState) -> Option<TerminalEndReason> {
        if !self.is_allowed() {
            return Some(TerminalEndReason::SwitchOff);
        }
        if let Some(terminal) = state.terminal {
            let is_new = self
                .copy
                .as_ref()
                .is_none_or(|copy| copy.generation() != terminal.generation);
            if is_new {
                if self.copy.is_some() && !self.is_relaunch_told {
                    self.opening.backlog().event(TerminalEvent::Relaunching);
                }
                if self.begin(terminal.generation).await {
                    self.is_relaunch_told = false;
                }
            } else {
                self.follow().await;
            }
        }
        if let Some(reason) = ended(state) {
            return Some(reason);
        }
        let host = Arc::clone(self.opening.host());
        let (is_relaunching, keeps_terminal, is_watched) = {
            let host_state = host.lock();
            (
                host_state.is_relaunching,
                host_state.keeps_terminal_viewer(),
                host_state.has_window(),
            )
        };
        if is_relaunching && !self.is_relaunch_told && self.copy.is_some() {
            self.is_relaunch_told = true;
            self.opening.backlog().event(TerminalEvent::Relaunching);
        }
        let is_over = state.terminal.is_some_and(|terminal| {
            terminal.state.is_over()
                && self
                    .copy
                    .as_ref()
                    .is_some_and(|copy| copy.generation() == terminal.generation)
        });
        if is_over && !is_relaunching && !keeps_terminal {
            return Some(TerminalEndReason::Exited);
        }
        self.tell_watching(is_watched, false);
        None
    }

    fn is_allowed(&self) -> bool {
        allowed_now(&self.allowed)
            .require(Method::OpenChatTerminal.capabilities())
            .is_ok()
            && given_now(&self.given).has_feature(PhoneFeature::ChatTerminal)
    }

    /// Whose the size is, as this phone sees it; only to a phone given `chatTerminalFit`, and
    /// only once it has a screen.
    fn tell_owner(&mut self, is_anyway: bool) {
        if self.copy.is_none() || !given_now(&self.given).has_feature(PhoneFeature::ChatTerminalFit)
        {
            return;
        }
        let owner = match *self.owners.borrow_and_update() {
            SizeOwner::Nobody => TerminalOwner::Nobody,
            SizeOwner::Window => TerminalOwner::Desktop,
            SizeOwner::Phone { seat, .. } if seat == self.opening.seat.id() => {
                TerminalOwner::ThisPhone
            }
            SizeOwner::Phone { .. } => TerminalOwner::OtherPhone,
        };
        if self.told_owner == Some(owner) && !is_anyway {
            return;
        }
        self.told_owner = Some(owner);
        self.opening.backlog().event(TerminalEvent::Owner { owner });
    }

    fn tell_watching(&mut self, is_watched: bool, is_anyway: bool) {
        if is_watched == self.told_watching && !is_anyway {
            return;
        }
        self.told_watching = is_watched;
        let mut backlog = self.opening.backlog();
        backlog.modes.is_desktop_watching = is_watched;
        backlog.event(TerminalEvent::Desktop {
            is_watching: is_watched,
        });
    }

    /// A copy of the terminal of `generation` from the log's base screen, sent whole.
    async fn begin(&mut self, generation: u64) -> bool {
        let host = Arc::clone(self.opening.host());
        let Some((read, next)) = host.terminal_since(generation, u64::MAX) else {
            return false;
        };
        let fallback = host
            .terminal_size()
            .map_or((120, 40), |size| (size.cols, size.rows));
        let built = blocking(move || rebuild(generation, read, next, fallback)).await;
        let Some(copy) = built else {
            return false;
        };
        self.copy = Some(copy);
        self.send_screen().await;
        self.tell_owner(true);
        true
    }

    /// What the terminal printed since the copy last took, for the phone.
    async fn follow(&mut self) {
        let Some(mut copy) = self.copy.take() else {
            return;
        };
        let host = Arc::clone(self.opening.host());
        let Some((read, next)) = host.terminal_since(copy.generation(), copy.read()) else {
            self.copy = Some(copy);
            return;
        };
        let opening = Arc::clone(&self.opening);
        let generation = copy.generation();
        let fallback = copy.size();
        let is_large = read_bytes(&read) > INLINE_BYTES;
        let take = move || match read {
            TerminalRead::After(items) => {
                let needs_screen = copy.take(items, Some(opening.backlog_lock()));
                copy.caught_up(next);
                Some((copy, needs_screen))
            }
            rebuilt @ TerminalRead::Rebuilt { .. } => {
                rebuild(generation, rebuilt, next, fallback).map(|copy| (copy, true))
            }
        };
        let taken = if is_large {
            blocking(take).await
        } else {
            take()
        };
        let Some((copy, needs_screen)) = taken else {
            return;
        };
        self.copy = Some(copy);
        if needs_screen {
            self.send_screen().await;
        } else {
            self.tell_modes();
        }
    }

    /// The copy as it stands, as a fresh screen in place of what waited.
    async fn send_screen(&mut self) {
        let Some(mut copy) = self.copy.take() else {
            return;
        };
        let made = blocking(move || {
            let parts = copy.screen();
            Some((copy, parts))
        })
        .await;
        let Some((copy, parts)) = made else {
            return;
        };
        self.copy = Some(copy);
        self.opening.backlog().screen(parts);
        self.tell_modes();
    }

    fn tell_modes(&self) {
        if let Some(copy) = &self.copy {
            let mut backlog = self.opening.backlog();
            backlog.modes = copy.modes(backlog.modes.is_desktop_watching);
        }
    }
}

/// Why the opening ends, from what the host's tap says of it.
fn ended(state: &TapState) -> Option<TerminalEndReason> {
    if state.is_account_stopping {
        return Some(TerminalEndReason::AccountStopped);
    }
    match state.ended {
        Some(ChatHostEndedBy::InstanceStopping) => Some(TerminalEndReason::AccountStopped),
        Some(ChatHostEndedBy::Exited) => Some(TerminalEndReason::Exited),
        Some(ChatHostEndedBy::Idle | ChatHostEndedBy::DaemonRestarted) => {
            Some(TerminalEndReason::HostGone)
        }
        None if state.is_removed => Some(TerminalEndReason::HostGone),
        None => None,
    }
}

fn rebuild(
    generation: u64,
    read: TerminalRead,
    next: u64,
    fallback: (u16, u16),
) -> Option<ScreenCopy> {
    let built = match read {
        TerminalRead::Rebuilt {
            size,
            snapshot,
            rest,
        } => ScreenCopy::rebuilt(
            generation,
            (size.cols(), size.rows()),
            &snapshot,
            rest,
            next,
        ),
        TerminalRead::After(items) => ScreenCopy::rebuilt(generation, fallback, b"", items, next),
    };
    match built {
        Ok(copy) => Some(copy),
        Err(error) => {
            tracing::warn!(%error, "a phone's copy of a terminal could not be made");
            None
        }
    }
}

fn read_bytes(read: &TerminalRead) -> usize {
    let (snapshot, items) = match read {
        TerminalRead::After(items) => (0, items),
        TerminalRead::Rebuilt { snapshot, rest, .. } => (snapshot.len(), rest),
    };
    snapshot
        + items
            .iter()
            .map(|item| match item {
                ReplayItem::Output(bytes) => bytes.len(),
                ReplayItem::Resize(_) => 0,
            })
            .sum::<usize>()
}

/// `work` on a blocking thread: a copy of a large screen takes a while to feed or draw.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Option<T> + Send + 'static,
) -> Option<T> {
    match tokio::task::spawn_blocking(work).await {
        Ok(done) => done,
        Err(error) => {
            tracing::warn!(%error, "a phone's copy of a terminal stopped");
            None
        }
    }
}
