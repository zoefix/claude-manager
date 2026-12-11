//! Keys the app posts itself (the paste's Cmd+V or Ctrl+V, Windows' menu mask), told apart
//! from the person's typing without a mark on the events. A mark (macOS
//! `kCGEventSourceUserData`, Windows `dwExtraInfo`) is there for the target app to read and
//! sets our keys apart from the ones other dictation tools post, so the poster announces the
//! exact events instead, and the hook takes them in order within a short window.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};

use super::now_ms;

/// How long after posting the hook may still see the announced events.
const WINDOW_MS: u64 = 1_000;

/// A key code, and whether it goes down or up.
pub(crate) type PostedKey = (u16, bool);

static EXPECTED: Mutex<Expected> = Mutex::new(Expected::new());

/// Called right before posting `keys`, in the order they are posted.
pub(crate) fn expect(keys: &[PostedKey]) {
    lock().expect(keys, now_ms());
}

/// Posting failed: nothing announced is coming any more.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn forget() {
    lock().forget();
}

/// Whether the hook's event is the next one the app posted; consumes it if so.
pub(crate) fn take(code: u16, is_down: bool) -> bool {
    lock().take((code, is_down), now_ms())
}

fn lock() -> std::sync::MutexGuard<'static, Expected> {
    // Every change leaves the queue whole, so a panic elsewhere cannot spoil it.
    EXPECTED.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug)]
struct Expected {
    keys: VecDeque<PostedKey>,
    until_ms: u64,
}

impl Expected {
    const fn new() -> Self {
        Self {
            keys: VecDeque::new(),
            until_ms: 0,
        }
    }

    fn expect(&mut self, keys: &[PostedKey], now: u64) {
        self.keys = keys.iter().copied().collect();
        self.until_ms = now.saturating_add(WINDOW_MS);
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    fn forget(&mut self) {
        self.keys.clear();
    }

    fn take(&mut self, key: PostedKey, now: u64) -> bool {
        if now > self.until_ms {
            self.keys.clear();
            return false;
        }
        if self.keys.front() == Some(&key) {
            self.keys.pop_front();
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const V: u16 = 9;
    const C: u16 = 8;

    #[test]
    fn takes_the_announced_keys_in_order_once() {
        let mut expected = Expected::new();
        expected.expect(&[(V, true), (V, false)], 100);
        // The release cannot come before the press.
        assert!(!expected.take((V, false), 110));
        assert!(expected.take((V, true), 110));
        assert!(expected.take((V, false), 120));
        // The person's own Cmd+V right after is theirs.
        assert!(!expected.take((V, true), 130));
        assert!(!expected.take((V, false), 140));
    }

    #[test]
    fn a_key_typed_in_between_is_the_persons() {
        let mut expected = Expected::new();
        expected.expect(&[(V, true), (V, false)], 0);
        assert!(!expected.take((C, true), 5));
        assert!(expected.take((V, true), 6));
        assert!(!expected.take((C, false), 7));
        assert!(expected.take((V, false), 8));
    }

    #[test]
    fn nothing_is_taken_after_the_window_or_a_failed_post() {
        let mut expected = Expected::new();
        expected.expect(&[(V, true), (V, false)], 0);
        assert!(!expected.take((V, true), WINDOW_MS + 1));
        // The late window also dropped the rest.
        assert!(!expected.take((V, false), 2));
        expected.expect(&[(V, true)], 10);
        expected.forget();
        assert!(!expected.take((V, true), 11));
        // Nothing announced: nothing taken.
        assert!(!Expected::new().take((V, true), 0));
    }
}
