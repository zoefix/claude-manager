//! Why an account's line to its Codex server is to be open, and when to look at the account over
//! it.

use std::time::Duration;

use tokio::time::Instant;

use super::look::Cause;
use super::threads::Which;

/// Several conversations are refused at about the same time.
const DOUBT_AFTER: Duration = Duration::from_millis(500);
/// Each such look has the sign-in renewed.
const DOUBT_EVERY: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Default)]
pub(super) struct Needs {
    /// Sign-ins under way.
    pub(super) sign_ins: usize,
    /// The account has a conversation with Codex.
    pub(super) is_talking: bool,
    /// One may have begun or ended since `is_talking` was found.
    pub(super) is_uncounted: bool,
    /// Somebody asked for something lately, and may ask again until then.
    pub(super) until: Option<Instant>,
    /// Somebody may be signing in in a terminal until then.
    pub(super) follows_until: Option<Instant>,
    pub(super) look: Option<Due>,
    pub(super) threads: Option<DueThreads>,
    /// How often its conversations were read, and up to which of these times what is kept of
    /// them follows.
    pub(super) listings: u64,
    copied: u64,
    /// When the last look was due that a refused sign-in brought about.
    doubted_at: Option<Instant>,
}

/// A look at the account that is still to come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Due {
    pub(super) at: Instant,
    pub(super) cause: Cause,
}

/// A reading of its conversations that is still to come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct DueThreads {
    pub(super) at: Instant,
    pub(super) which: Which,
}

impl Needs {
    /// Of an account whose conversations nobody counted yet.
    pub(super) fn uncounted() -> Self {
        Self {
            is_uncounted: true,
            ..Self::default()
        }
    }

    /// From when on it is needed; `None` while nobody needs it.
    pub(super) fn wanted_at(&self, now: Instant) -> Option<Instant> {
        let is_wanted = self.sign_ins > 0 || self.is_used(now) || self.follows(now);
        if is_wanted || self.has_to_copy() {
            return Some(now);
        }
        let threads = self.threads.as_ref().map(|due| due.at);
        [self.look.map(|due| due.at), threads]
            .into_iter()
            .flatten()
            .min()
    }

    /// Whether somebody uses the account's Codex, or looks at it.
    pub(super) fn is_used(&self, now: Instant) -> bool {
        self.is_talking || self.until.is_some_and(|until| until > now)
    }

    pub(super) fn follows(&self, now: Instant) -> bool {
        self.follows_until.is_some_and(|until| until > now)
    }

    /// When some of it is over by itself.
    pub(super) fn ends_at(&self, now: Instant) -> Option<Instant> {
        [self.until, self.follows_until]
            .into_iter()
            .flatten()
            .filter(|until| *until > now)
            .min()
    }

    /// One look does for everybody who asks for one until it comes.
    pub(super) fn want_look(&mut self, at: Instant, cause: Cause) {
        self.look = Some(match self.look {
            Some(due) => Due {
                at: due.at.min(at),
                cause: due.cause.and(cause),
            },
            None => Due { at, cause },
        });
    }

    /// One reading does for everybody who asks for one until it comes.
    pub(super) fn want_threads(&mut self, at: Instant, which: Which) {
        self.threads = Some(match self.threads.take() {
            Some(due) => DueThreads {
                at: due.at.min(at),
                which: due.which.and(which),
            },
            None => DueThreads { at, which },
        });
    }

    /// Its conversations were read: what is kept of them is to follow.
    pub(super) fn listed(&mut self) {
        self.listings += 1;
    }

    pub(super) fn has_to_copy(&self) -> bool {
        self.copied < self.listings
    }

    /// What is kept follows reading number `listing`, as far as it could.
    pub(super) fn copied_up_to(&mut self, listing: u64) {
        self.copied = self.copied.max(listing);
    }

    /// OpenAI refused somebody's sign-in; whether that brings about a look of its own.
    pub(super) fn doubt(&mut self, now: Instant) -> bool {
        if self.look.is_some_and(|due| due.cause.is_doubted) {
            return false;
        }
        let soon = now + DOUBT_AFTER;
        let at = self
            .doubted_at
            .map_or(soon, |last| soon.max(last + DOUBT_EVERY));
        self.doubted_at = Some(at);
        let cause = Cause {
            is_doubted: true,
            is_brief: true,
            ..Cause::default()
        };
        self.want_look(at, cause);
        true
    }

    /// Its server cannot be reached: only what still goes on wants it.
    pub(super) fn give_up(&mut self) {
        (self.until, self.follows_until) = (None, None);
        (self.look, self.threads) = (None, None);
        self.copied = self.listings;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn needs(change: impl FnOnce(&mut Needs)) -> Needs {
        let mut needs = Needs::default();
        change(&mut needs);
        needs
    }

    #[test]
    fn each_reason_alone_keeps_it_open() {
        let now = Instant::now();
        assert_eq!(Needs::default().wanted_at(now), None);
        for goes_on in [
            needs(|needs| needs.sign_ins = 1),
            needs(|needs| needs.is_talking = true),
            needs(Needs::listed),
        ] {
            let later = now + 1000 * SECOND;
            assert_eq!(goes_on.wanted_at(later), Some(later));
            assert_eq!(goes_on.ends_at(now), None);
        }
        let until = Some(now + SECOND);
        for ends in [
            needs(|needs| needs.until = until),
            needs(|needs| needs.follows_until = until),
        ] {
            assert_eq!(ends.wanted_at(now), Some(now));
            assert_eq!(ends.ends_at(now), until);
            let then = now + SECOND;
            assert_eq!((ends.wanted_at(then), ends.ends_at(then)), (None, None));
        }
        let due = now + 5 * SECOND;
        let looks = needs(|needs| needs.want_look(due, Cause::default()));
        let reads = needs(|needs| needs.want_threads(due, Which::All));
        for waits in [&looks, &reads] {
            assert_eq!(waits.wanted_at(now), Some(due), "not before it is due");
        }
        let both = needs(|needs| {
            needs.want_look(due, Cause::default());
            needs.want_threads(now, Which::All);
        });
        assert_eq!(both.wanted_at(now), Some(now));
    }

    #[test]
    fn one_reading_does_for_all_who_ask_before_it() {
        let now = Instant::now();
        let asked = needs(|needs| {
            needs.want_threads(now + 2 * SECOND, Which::one("a"));
            needs.want_threads(now + SECOND, Which::one("b"));
        });
        let expected = DueThreads {
            at: now + SECOND,
            which: Which::one("a").and(Which::one("b")),
        };
        assert_eq!(asked.threads, Some(expected));
    }

    #[test]
    fn what_is_kept_follows_every_reading() {
        let now = Instant::now();
        let mut needs = needs(Needs::listed);
        let first = needs.listings;
        // They were read once more meanwhile.
        needs.listed();
        needs.copied_up_to(first);
        assert!(needs.has_to_copy());
        needs.copied_up_to(needs.listings);
        assert_eq!((needs.has_to_copy(), needs.wanted_at(now)), (false, None));
        needs.copied_up_to(first);
        assert!(!needs.has_to_copy());
        assert!(!needs.is_used(now), "nobody looks at the quota for it");
    }

    #[test]
    fn one_look_answers_all_who_ask_before_it() {
        let now = Instant::now();
        let doubted = Cause {
            is_doubted: true,
            is_brief: true,
            ..Cause::default()
        };
        let needs = needs(|needs| {
            needs.want_look(now + 9 * SECOND, doubted);
            needs.want_look(now + SECOND, Cause::default());
            needs.want_look(now + 5 * SECOND, doubted);
        });
        let expected = Due {
            at: now + SECOND,
            cause: Cause {
                is_doubted: true,
                ..Cause::default()
            },
        };
        assert_eq!(needs.look, Some(expected));
    }

    #[test]
    fn many_refusals_make_one_look_every_little_while() {
        let now = Instant::now();
        let mut needs = Needs::default();
        let asked: Vec<_> = (0..4).map(|_| needs.doubt(now)).collect();
        assert_eq!(asked, [true, false, false, false]);
        let first = needs.look.take().unwrap();
        assert!(first.cause.is_doubted);
        assert_eq!(first.at, now + DOUBT_AFTER);
        needs.doubt(now + SECOND);
        assert_eq!(needs.look.take().unwrap().at, first.at + DOUBT_EVERY);
        let later = now + 60 * SECOND;
        needs.doubt(later);
        assert_eq!(needs.look.unwrap().at, later + DOUBT_AFTER);
    }

    #[test]
    fn what_cannot_be_reached_is_wanted_only_by_what_goes_on() {
        let now = Instant::now();
        let mut needs = needs(|needs| {
            needs.until = Some(now + SECOND);
            needs.want_look(now, Cause::default());
            needs.want_threads(now, Which::All);
            needs.listed();
        });
        needs.give_up();
        assert_eq!(needs.wanted_at(now), None);
        needs.is_talking = true;
        needs.give_up();
        assert_eq!(needs.wanted_at(now), Some(now));
    }
}
