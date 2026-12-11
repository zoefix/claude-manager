//! When this computer sends its summaries (docs/live-activity.md §6.3): a change goes 15 seconds
//! after the last send at the soonest, the changes meanwhile folded into one; work starting, a
//! need becoming urgent, a phone's preferences or key changing go at once; a heartbeat every 10
//! minutes while anything works; and once the last item went, 20 seconds of grace before `done`
//! is said once.

use std::time::Duration;

use tokio::time::Instant;

/// The soonest a change follows the last send.
pub(crate) const COALESCE: Duration = Duration::from_secs(15);
pub(crate) const HEARTBEAT: Duration = Duration::from_secs(10 * 60);
/// How long nothing works before `done`: a queue's next message or 駕駛員's next turn often
/// starts within it.
pub(crate) const GRACE: Duration = Duration::from_secs(20);
/// An urgent need waits this long, so that the card's notification that goes at the same moment
/// is recorded and its answer offered.
pub(crate) const SETTLE: Duration = Duration::from_secs(1);

/// What to do now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Wait,
    /// Build every phone's summary and send them; unless `always`, only when one differs from
    /// what it was last sent. In the grace, from what was built last.
    Build {
        always: bool,
        is_grace: bool,
    },
    /// Nothing works any more: say `done` once.
    Done,
}

/// What the last send said.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Said {
    pub(crate) active: bool,
    pub(crate) urgent: bool,
}

#[derive(Default)]
pub(crate) struct Pace {
    sent_at: Option<Instant>,
    said: Said,
    /// When the last item went.
    empty_since: Option<Instant>,
    /// When a need first counted as urgent, while one does.
    urgent_since: Option<Instant>,
    /// Something changed since the last send.
    is_dirty: bool,
    /// A phone's preferences or key changed, or a phone was added.
    is_forced: bool,
    blocked_until: Option<Instant>,
}

impl Pace {
    pub(crate) fn changed(&mut self) {
        self.is_dirty = true;
    }

    pub(crate) fn force(&mut self) {
        self.is_forced = true;
    }

    pub(crate) fn said(&self) -> Said {
        self.said
    }

    /// When to decide again; none while nothing was said to work.
    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        if self.blocked_until.is_some() {
            return self.blocked_until;
        }
        if !self.said.active {
            return None;
        }
        let sent_at = self.sent_at?;
        let heartbeat = Some(sent_at + HEARTBEAT);
        let soonest = |deadlines: &[Option<Instant>]| deadlines.iter().flatten().min().copied();
        if let Some(since) = self.empty_since {
            return soonest(&[heartbeat, Some(since + GRACE)]);
        }
        let coalesced = self.is_dirty.then_some(sent_at + COALESCE);
        let settled = self
            .urgent_since
            .filter(|_| !self.said.urgent)
            .map(|since| since + SETTLE);
        soonest(&[heartbeat, coalesced, settled])
    }

    /// What to do at `now`, with something at work or not, and urgent or not.
    pub(crate) fn decide(&mut self, now: Instant, active: bool, urgent: bool) -> Step {
        if let Some(until) = self.blocked_until {
            if now < until {
                return Step::Wait;
            }
            self.blocked_until = None;
        }
        if !urgent || !active {
            self.urgent_since = None;
        }
        if !active {
            return self.decide_idle(now);
        }
        self.empty_since = None;
        let urgent_since = urgent.then(|| *self.urgent_since.get_or_insert(now));
        let build = |always| Step::Build {
            always,
            is_grace: false,
        };
        if !self.said.active || self.is_forced {
            return build(true);
        }
        let settled = urgent_since
            .filter(|_| !self.said.urgent)
            .map(|since| since + SETTLE);
        if settled.is_some_and(|at| at <= now) {
            return build(true);
        }
        let sent_at = self.sent_at.unwrap_or(now);
        if sent_at + HEARTBEAT <= now {
            return build(true);
        }
        if self.is_dirty && sent_at + COALESCE <= now {
            return build(false);
        }
        Step::Wait
    }

    fn decide_idle(&mut self, now: Instant) -> Step {
        if !self.said.active {
            return Step::Wait;
        }
        let ends = *self.empty_since.get_or_insert(now) + GRACE;
        if ends <= now {
            return Step::Done;
        }
        let heartbeat = self.sent_at.unwrap_or(now) + HEARTBEAT;
        if self.is_forced || heartbeat <= now {
            return Step::Build {
                always: true,
                is_grace: true,
            };
        }
        Step::Wait
    }

    /// The summaries went at `now`, saying `said`.
    pub(crate) fn sent(&mut self, now: Instant, said: Said) {
        self.sent_at = Some(now);
        self.said = said;
        self.is_dirty = false;
        self.is_forced = false;
        if !said.active {
            self.empty_since = None;
        }
    }

    /// The summaries were built again and said nothing new.
    pub(crate) fn unchanged(&mut self) {
        self.is_dirty = false;
    }

    /// Nothing more goes until `until`; then what stands then goes at once.
    pub(crate) fn block(&mut self, until: Instant) {
        self.blocked_until = Some(until);
        self.said = Said::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORKING: (bool, bool) = (true, false);
    const URGENT: (bool, bool) = (true, true);
    const IDLE: (bool, bool) = (false, false);

    fn at(start: Instant, seconds: u64) -> Instant {
        start + Duration::from_secs(seconds)
    }

    fn decide(pace: &mut Pace, now: Instant, (active, urgent): (bool, bool)) -> Step {
        pace.decide(now, active, urgent)
    }

    fn send(pace: &mut Pace, now: Instant, (active, urgent): (bool, bool)) {
        pace.sent(now, Said { active, urgent });
    }

    const ALWAYS: Step = Step::Build {
        always: true,
        is_grace: false,
    };
    const IF_CHANGED: Step = Step::Build {
        always: false,
        is_grace: false,
    };

    #[test]
    fn work_starting_goes_at_once_and_changes_fold_into_one_after_fifteen_seconds() {
        let start = Instant::now();
        let mut pace = Pace::default();
        assert_eq!(decide(&mut pace, start, IDLE), Step::Wait);
        assert_eq!(pace.next_deadline(), None);
        assert_eq!(decide(&mut pace, start, WORKING), ALWAYS);
        send(&mut pace, start, WORKING);
        for second in [2, 5, 14] {
            pace.changed();
            assert_eq!(decide(&mut pace, at(start, second), WORKING), Step::Wait);
            assert_eq!(pace.next_deadline(), Some(at(start, 15)));
        }
        assert_eq!(decide(&mut pace, at(start, 15), WORKING), IF_CHANGED);
        pace.unchanged();
        assert_eq!(decide(&mut pace, at(start, 16), WORKING), Step::Wait);
        assert_eq!(pace.next_deadline(), Some(start + HEARTBEAT));
    }

    #[test]
    fn an_urgent_need_goes_at_once_after_its_card_settles() {
        let start = Instant::now();
        let mut pace = Pace::default();
        decide(&mut pace, start, WORKING);
        send(&mut pace, start, WORKING);
        assert_eq!(decide(&mut pace, at(start, 3), URGENT), Step::Wait);
        assert_eq!(pace.next_deadline(), Some(at(start, 3) + SETTLE));
        assert_eq!(decide(&mut pace, at(start, 3) + SETTLE, URGENT), ALWAYS);
        send(&mut pace, at(start, 4), URGENT);
        pace.changed();
        assert_eq!(decide(&mut pace, at(start, 5), URGENT), Step::Wait);
        assert_eq!(pace.next_deadline(), Some(at(start, 19)));
    }

    #[test]
    fn a_heartbeat_every_ten_minutes_while_anything_works() {
        let start = Instant::now();
        let mut pace = Pace::default();
        decide(&mut pace, start, WORKING);
        send(&mut pace, start, WORKING);
        assert_eq!(decide(&mut pace, at(start, 599), WORKING), Step::Wait);
        assert_eq!(decide(&mut pace, at(start, 600), WORKING), ALWAYS);
    }

    #[test]
    fn done_comes_after_twenty_seconds_of_nothing_and_then_silence() {
        let start = Instant::now();
        let mut pace = Pace::default();
        decide(&mut pace, start, WORKING);
        send(&mut pace, start, WORKING);
        assert_eq!(decide(&mut pace, at(start, 30), IDLE), Step::Wait);
        assert_eq!(pace.next_deadline(), Some(at(start, 50)));
        // Back within the grace: no news, and nothing to say yet.
        assert_eq!(decide(&mut pace, at(start, 40), WORKING), Step::Wait);
        assert_eq!(decide(&mut pace, at(start, 41), IDLE), Step::Wait);
        assert_eq!(pace.next_deadline(), Some(at(start, 61)));
        assert_eq!(decide(&mut pace, at(start, 61), IDLE), Step::Done);
        send(&mut pace, at(start, 61), IDLE);
        assert_eq!(decide(&mut pace, at(start, 2000), IDLE), Step::Wait);
        assert_eq!(pace.next_deadline(), None);
        assert_eq!(decide(&mut pace, at(start, 2001), WORKING), ALWAYS);
    }

    #[test]
    fn a_forced_send_in_the_grace_says_what_was_said() {
        let start = Instant::now();
        let mut pace = Pace::default();
        decide(&mut pace, start, WORKING);
        send(&mut pace, start, WORKING);
        decide(&mut pace, at(start, 1), IDLE);
        pace.force();
        assert_eq!(
            decide(&mut pace, at(start, 2), IDLE),
            Step::Build {
                always: true,
                is_grace: true
            }
        );
        pace.force();
        assert_eq!(decide(&mut pace, at(start, 3), WORKING), ALWAYS);
    }

    #[test]
    fn a_block_holds_everything_and_then_what_stands_goes() {
        let start = Instant::now();
        let mut pace = Pace::default();
        decide(&mut pace, start, WORKING);
        send(&mut pace, start, WORKING);
        pace.block(at(start, 6 * 3600));
        assert_eq!(decide(&mut pace, at(start, 3600), URGENT), Step::Wait);
        assert_eq!(pace.next_deadline(), Some(at(start, 6 * 3600)));
        assert_eq!(decide(&mut pace, at(start, 6 * 3600), WORKING), ALWAYS);
    }
}
