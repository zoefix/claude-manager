//! Counting the reasons to stay awake, so the platform holds one assertion at most.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::{AWAKE_REASON, PowerError};

/// A platform's way of keeping the system from idle sleep. The assertion is released when the
/// returned value is dropped.
pub(crate) trait Backend: Send + Sync {
    fn acquire(&self, reason: &str) -> Result<Assertion, PowerError>;
}

pub(crate) type Assertion = Box<dyn Send>;

/// Keeps the computer from idle-sleeping while any [`AwakeGuard`] from [`KeepAwake::hold`]
/// lives; see [`crate::power`] for what it cannot prevent. Clones share one count.
#[derive(Clone)]
pub struct KeepAwake {
    shared: Arc<Shared>,
}

struct Shared {
    backend: Box<dyn Backend>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    guards: usize,
    assertion: Option<Assertion>,
}

/// While it lives, the computer does not idle-sleep. Dropping the last one lets it.
pub struct AwakeGuard {
    shared: Arc<Shared>,
}

impl Shared {
    /// The count stays consistent even if a holder panicked; there is nothing to repair.
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl KeepAwake {
    pub fn new() -> Self {
        Self::with_backend(Box::new(platform_backend()))
    }

    pub(crate) fn with_backend(backend: Box<dyn Backend>) -> Self {
        Self {
            shared: Arc::new(Shared {
                backend,
                state: Mutex::new(State::default()),
            }),
        }
    }

    /// The first guard asks the system; later ones only count. Quick enough for async code.
    /// When the system refuses, nothing is held and a later call asks again.
    pub fn hold(&self) -> Result<AwakeGuard, PowerError> {
        let mut state = self.shared.state();
        if state.assertion.is_none() {
            state.assertion = Some(self.shared.backend.acquire(AWAKE_REASON)?);
        }
        state.guards += 1;
        Ok(AwakeGuard {
            shared: Arc::clone(&self.shared),
        })
    }

    pub fn is_keeping_awake(&self) -> bool {
        self.shared.state().assertion.is_some()
    }
}

impl Default for KeepAwake {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for AwakeGuard {
    fn drop(&mut self) {
        let mut state = self.shared.state();
        state.guards = state.guards.saturating_sub(1);
        if state.guards == 0 {
            // Released under the lock so that a new hold never overlaps the old assertion.
            drop(state.assertion.take());
        }
    }
}

impl fmt::Debug for KeepAwake {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = self.shared.state();
        formatter
            .debug_struct("KeepAwake")
            .field("guards", &state.guards)
            .field("is_keeping_awake", &state.assertion.is_some())
            .finish()
    }
}

impl fmt::Debug for AwakeGuard {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("AwakeGuard").finish_non_exhaustive()
    }
}

#[cfg(target_os = "linux")]
fn platform_backend() -> super::linux::Unsupported {
    super::linux::Unsupported
}

#[cfg(target_os = "macos")]
fn platform_backend() -> super::macos::Assertions {
    super::macos::Assertions
}

#[cfg(windows)]
fn platform_backend() -> super::windows::Requests {
    super::windows::Requests
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use super::*;

    #[derive(Default)]
    struct Counters {
        acquired: AtomicUsize,
        released: AtomicUsize,
        is_refusing: AtomicBool,
        reason: Mutex<String>,
    }

    struct Fake(Arc<Counters>);

    struct FakeAssertion(Arc<Counters>);

    impl Drop for FakeAssertion {
        fn drop(&mut self) {
            self.0.released.fetch_add(1, Ordering::SeqCst);
        }
    }

    impl Backend for Fake {
        fn acquire(&self, reason: &str) -> Result<Assertion, PowerError> {
            if self.0.is_refusing.load(Ordering::SeqCst) {
                return Err(PowerError::StayAwake(io::Error::other("refused")));
            }
            *self.0.reason.lock().unwrap() = reason.to_owned();
            self.0.acquired.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(FakeAssertion(Arc::clone(&self.0))))
        }
    }

    fn fake() -> (KeepAwake, Arc<Counters>) {
        let counters = Arc::new(Counters::default());
        (
            KeepAwake::with_backend(Box::new(Fake(Arc::clone(&counters)))),
            counters,
        )
    }

    fn counts(counters: &Counters) -> (usize, usize) {
        (
            counters.acquired.load(Ordering::SeqCst),
            counters.released.load(Ordering::SeqCst),
        )
    }

    #[test]
    fn many_guards_share_one_assertion_released_with_the_last() {
        let (awake, counters) = fake();
        assert!(!awake.is_keeping_awake());
        let first = awake.hold().unwrap();
        let second = awake.clone().hold().unwrap();
        let third = awake.hold().unwrap();
        assert_eq!(counts(&counters), (1, 0));
        assert_eq!(*counters.reason.lock().unwrap(), AWAKE_REASON);
        drop(second);
        drop(first);
        assert_eq!(counts(&counters), (1, 0));
        assert!(awake.is_keeping_awake());
        drop(third);
        assert_eq!(counts(&counters), (1, 1));
        assert!(!awake.is_keeping_awake());
    }

    #[test]
    fn holding_again_after_release_asks_the_system_again() {
        let (awake, counters) = fake();
        drop(awake.hold().unwrap());
        let guard = awake.hold().unwrap();
        assert_eq!(counts(&counters), (2, 1));
        drop(guard);
        assert_eq!(counts(&counters), (2, 2));
    }

    #[test]
    fn a_refusal_is_an_error_that_holds_nothing_and_is_retried() {
        let (awake, counters) = fake();
        counters.is_refusing.store(true, Ordering::SeqCst);
        assert!(matches!(awake.hold(), Err(PowerError::StayAwake(_))));
        assert!(!awake.is_keeping_awake());
        counters.is_refusing.store(false, Ordering::SeqCst);
        let guard = awake.hold().unwrap();
        assert_eq!(counts(&counters), (1, 0));
        drop(guard);
        assert_eq!(counts(&counters), (1, 1));
    }

    #[test]
    fn guards_dropped_on_other_threads_still_release_once() {
        let (awake, counters) = fake();
        let guards: Vec<_> = (0..16).map(|_| awake.hold().unwrap()).collect();
        let threads: Vec<_> = guards
            .into_iter()
            .map(|guard| std::thread::spawn(move || drop(guard)))
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(counts(&counters), (1, 1));
        assert!(!awake.is_keeping_awake());
    }

    #[test]
    fn a_guard_outlives_the_keep_awake_it_came_from() {
        let (awake, counters) = fake();
        let guard = awake.hold().unwrap();
        drop(awake);
        assert_eq!(counts(&counters), (1, 0));
        drop(guard);
        assert_eq!(counts(&counters), (1, 1));
    }
}
