//! The iPhones' Live Activity from this computer's side (`docs/daemon-chat/remote.md`,
//! 鎖定畫面的即時動態): what works here ([`inputs`], over one stretch of work in [`stretch`]),
//! one summary per phone ([`build`]) that says of a need only what that phone's notification
//! did ([`cards`]), when to send ([`pace`]) and the server's call ([`send`]). The subsystem's
//! task drives it (`actor/live.rs`); everything here is plain state.

pub(crate) mod build;
pub(crate) mod cards;
pub(crate) mod inputs;
pub(crate) mod pace;
pub(crate) mod send;
pub(crate) mod stretch;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::time::Duration;

use cm_remote::DeviceId;
use cm_remote::live::LiveSummary;
use tokio::time::Instant;

use self::cards::LiveCards;
use self::inputs::LiveInputs;
use self::pace::Pace;
use self::stretch::Stretch;
use crate::remote::secrets::PhoneId;

/// What works is looked at no more often than this, however often things change.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// Nothing goes for this long once the server says it has no such path: it is older.
pub(crate) const UNSUPPORTED_FOR: Duration = Duration::from_secs(6 * 60 * 60);
/// Nor once it says another computer sent with this computer's id.
pub(crate) const TAKEN_FOR: Duration = Duration::from_secs(10 * 60);
/// A conversation's new line changes nothing in the conversation list, so while one is in a
/// summary its line is read again this often.
const REREAD_EVERY: Duration = pace::COALESCE;

#[derive(Default)]
pub(crate) struct Live {
    pub(crate) cards: LiveCards,
    pub(crate) pace: Pace,
    pub(crate) stretch: Stretch,
    /// The same without the accounts only some phones hear of, while there are any.
    pub(crate) stretch_told_to_all: Option<Stretch>,
    look_at: Option<Instant>,
    looked_at: Option<Instant>,
    /// When the conversations in the last summary are read again.
    reread_at: Option<Instant>,
    /// The listed conversations are being read; nothing else is looked at meanwhile.
    is_reading: bool,
    /// What changed while they were read, which that reading may have missed.
    missed: Option<Missed>,
    /// What was built last while something worked: what the grace says again.
    pub(crate) last: Option<LiveInputs>,
    /// What each phone was sent last, without its time.
    pub(crate) sent: HashMap<PhoneId, LiveSummary>,
    seq: u64,
    /// Phones removed since: the server is to drop this computer's summary for each.
    pub(crate) removed: Vec<DeviceId>,
    /// Refusals since the daemon started, by the server's code.
    pub(crate) refused: HashMap<&'static str, u32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Missed {
    Change,
    Force,
}

impl Live {
    /// Something changed: look again soon.
    pub(crate) fn poke(&mut self, now: Instant) {
        if self.is_reading {
            self.missed.get_or_insert(Missed::Change);
        }
        self.pace.changed();
        let soonest = self.looked_at.map_or(now, |at| at + LOOK_EVERY).max(now);
        self.look_at = Some(self.look_at.map_or(soonest, |at| at.min(soonest)));
    }

    /// Something changed that goes at once.
    pub(crate) fn force(&mut self, now: Instant) {
        if self.is_reading {
            self.missed = Some(Missed::Force);
        }
        self.pace.force();
        self.poke(now);
    }

    pub(crate) fn reading(&mut self) {
        self.is_reading = true;
    }

    /// The reading came back and what it read was dealt with: what changed meanwhile is still
    /// to be said.
    pub(crate) fn read(&mut self) {
        self.is_reading = false;
        match self.missed.take() {
            Some(Missed::Change) => self.pace.changed(),
            Some(Missed::Force) => self.pace.force(),
            None => {}
        }
    }

    pub(crate) fn removed(&mut self, device: DeviceId, now: Instant) {
        self.removed.push(device);
        self.look_at = Some(now);
    }

    /// Every pairing ended: the server clears the phones itself. Only the count goes on.
    pub(crate) fn reset(&mut self) {
        let seq = self.seq;
        *self = Self::default();
        self.seq = seq;
    }

    pub(crate) fn forget(&mut self, phone: PhoneId) {
        self.cards.forget(phone);
        self.sent.remove(&phone);
    }

    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        if self.is_reading {
            return None;
        }
        [
            self.look_at,
            self.reread_at,
            self.pace.next_deadline(),
            self.stretch.next_deadline(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub(crate) fn is_due(&self, now: Instant) -> bool {
        self.next_deadline().is_some_and(|at| at <= now)
    }

    pub(crate) fn looked(&mut self, now: Instant) {
        self.look_at = None;
        self.looked_at = Some(now);
        if self.reread_at.is_some_and(|at| at <= now) {
            self.reread_at = None;
            self.pace.changed();
        }
    }

    /// What was read went into a summary: while it holds a conversation, read it again later.
    pub(crate) fn read_again(&mut self, inputs: &LiveInputs, now: Instant) {
        let has_chat = inputs
            .items
            .iter()
            .any(|item| item.kind == cm_remote::live::LiveItemKind::Chat);
        self.reread_at = has_chat.then(|| now + REREAD_EVERY);
    }

    /// The next submission's number: always above the last, and the time in milliseconds when
    /// that is higher, so that a restarted daemon still counts up.
    pub(crate) fn next_seq(&mut self, now_millis: u64) -> u64 {
        self.seq = self.seq.saturating_add(1).max(now_millis);
        self.seq
    }
}
