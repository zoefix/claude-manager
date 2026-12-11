use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use cm_chat_proto::limits::{
    MAX_ADDED_IMAGES_PER_MINUTE, MAX_SENDS_PER_MINUTE, MAX_STARTS_PER_MINUTE,
};

use super::error::ApiError;
use super::limits::{TERMINAL_KEYS_PER_MINUTE, TERMINAL_WHEEL_PER_MINUTE};

const WINDOW: Duration = Duration::from_secs(60);

/// What a request counts against. Each [`Method`](super::Method) names its classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RateClass {
    /// Every request but an upload's parts, which their image's [`RateClass::AddImage`] bounds.
    Request,
    /// `chat.command` with `send`.
    Send,
    AddImage,
    StartChat,
    StartAccount,
    /// Each key of a `chatTerminal.keys` but the wheel's.
    TerminalKey,
    /// Each wheel step of a `chatTerminal.keys`. A request of wheel steps alone counts only
    /// these, not as a [`RateClass::Request`]: a phone scrolls with several a second.
    TerminalWheel,
}

impl RateClass {
    pub fn per_minute(self) -> usize {
        match self {
            Self::Request => 120,
            Self::Send => count(MAX_SENDS_PER_MINUTE),
            Self::AddImage => count(MAX_ADDED_IMAGES_PER_MINUTE),
            Self::StartChat => count(MAX_STARTS_PER_MINUTE),
            Self::StartAccount => 6,
            Self::TerminalKey => TERMINAL_KEYS_PER_MINUTE,
            Self::TerminalWheel => TERMINAL_WHEEL_PER_MINUTE,
        }
    }
}

fn count(per_minute: u32) -> usize {
    usize::try_from(per_minute).unwrap_or(usize::MAX)
}

/// One phone's requests of the last minute, by class. It belongs to the phone rather than to a
/// session, so that reconnecting does not start the count over.
#[derive(Debug, Default)]
pub struct RateLimits {
    taken: HashMap<RateClass, VecDeque<Instant>>,
}

impl RateLimits {
    pub fn new() -> Self {
        Self::default()
    }

    /// Counts one request of `class` at `now`, unless the last minute already holds as many as
    /// it may.
    pub fn take(&mut self, class: RateClass, now: Instant) -> Result<(), ApiError> {
        self.take_many(class, 1, now)
    }

    /// Takes back the last request of `class` counted: one that turned out to count against
    /// another class alone.
    pub fn give_back(&mut self, class: RateClass) {
        if let Some(taken) = self.taken.get_mut(&class) {
            taken.pop_back();
        }
    }

    /// Counts `count` of `class` at `now`, all of them or none: none when the last minute
    /// already holds more than `class` lets them in.
    pub fn take_many(
        &mut self,
        class: RateClass,
        count: usize,
        now: Instant,
    ) -> Result<(), ApiError> {
        let taken = self.taken.entry(class).or_default();
        while let Some(oldest) = taken.front() {
            match oldest.checked_add(WINDOW) {
                Some(free_at) if free_at > now => break,
                _ => {
                    taken.pop_front();
                }
            }
        }
        let limit = class.per_minute();
        if taken.len().saturating_add(count) <= limit {
            taken.extend(std::iter::repeat_n(now, count));
            return Ok(());
        }
        // Room for `count` once as many of the oldest have gone as there are too many.
        let wait = (taken.len() + count)
            .checked_sub(limit + 1)
            .filter(|_| count <= limit)
            .and_then(|at| taken.get(at))
            .and_then(|oldest| oldest.checked_add(WINDOW))
            .map_or(WINDOW, |free_at| free_at.saturating_duration_since(now));
        Err(ApiError::RateLimited {
            retry_after_seconds: u32::try_from(wait.as_secs() + 1).unwrap_or(u32::MAX),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_a_class_its_rate_and_then_says_when_to_try_again() {
        let start = Instant::now();
        let mut limits = RateLimits::new();
        for second in 0..6 {
            let now = start + Duration::from_secs(second);
            assert_eq!(limits.take(RateClass::StartAccount, now), Ok(()));
        }
        let refused = limits.take(RateClass::StartAccount, start + Duration::from_secs(30));
        assert_eq!(
            refused,
            Err(ApiError::RateLimited {
                retry_after_seconds: 31
            })
        );
        assert_eq!(limits.take(RateClass::Send, start), Ok(()));
        let a_minute_on = start + Duration::from_secs(60);
        assert_eq!(limits.take(RateClass::StartAccount, a_minute_on), Ok(()));
        assert!(limits.take(RateClass::StartAccount, a_minute_on).is_err());
    }

    #[test]
    fn follows_the_chat_contracts_rates() {
        assert_eq!(RateClass::Send.per_minute(), 30);
        assert_eq!(RateClass::AddImage.per_minute(), 20);
        assert_eq!(RateClass::StartChat.per_minute(), 10);
        assert_eq!(RateClass::Request.per_minute(), 120);
        assert_eq!(RateClass::TerminalKey.per_minute(), 240);
        assert_eq!(RateClass::TerminalWheel.per_minute(), 1200);
    }

    #[test]
    fn a_request_given_back_leaves_room_for_another() {
        let now = Instant::now();
        let mut limits = RateLimits::new();
        for _ in 0..RateClass::Request.per_minute() {
            limits.take(RateClass::Request, now).unwrap();
        }
        assert!(limits.take(RateClass::Request, now).is_err());
        limits.give_back(RateClass::Request);
        assert_eq!(limits.take(RateClass::Request, now), Ok(()));
        limits.give_back(RateClass::StartAccount);
    }

    #[test]
    fn takes_keys_all_at_once_or_none_of_them() {
        let start = Instant::now();
        let mut limits = RateLimits::new();
        for second in 0..15 {
            let now = start + Duration::from_secs(second);
            assert_eq!(limits.take_many(RateClass::TerminalKey, 16, now), Ok(()));
        }
        let at = start + Duration::from_secs(20);
        // 240 taken: 16 more fit once the first second's 16 have gone.
        assert_eq!(
            limits.take_many(RateClass::TerminalKey, 16, at),
            Err(ApiError::RateLimited {
                retry_after_seconds: 41
            })
        );
        assert_eq!(limits.take_many(RateClass::TerminalKey, 0, at), Ok(()));
        let later = start + Duration::from_secs(60);
        assert_eq!(limits.take_many(RateClass::TerminalKey, 16, later), Ok(()));
        assert!(limits.take(RateClass::TerminalKey, later).is_err());
        assert_eq!(
            limits.take_many(RateClass::TerminalKey, 241, later + WINDOW * 2),
            Err(ApiError::RateLimited {
                retry_after_seconds: 61
            })
        );
    }
}
