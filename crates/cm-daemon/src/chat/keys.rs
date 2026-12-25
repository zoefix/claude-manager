//! Keys of actions the service carries out itself (`chat.start` per account, the desktop's
//! controls per conversation): sent again within the hour, a key gets the first answer back and
//! does nothing a second time, as the engine does for `chat.command`.

use std::collections::VecDeque;
use std::time::Duration;

use cm_proto::chat::limits::{KEPT_KEYS, KEY_LIFETIME_SECONDS};
use tokio::time::Instant;

const LIFETIME: Duration = Duration::from_secs(KEY_LIFETIME_SECONDS);

/// The newest [`KEPT_KEYS`] keys of the last hour, with what each was answered.
pub(crate) struct Remembered<T> {
    kept: VecDeque<(String, Instant, T)>,
}

impl<T> Default for Remembered<T> {
    fn default() -> Self {
        Self {
            kept: VecDeque::new(),
        }
    }
}

impl<T: Clone> Remembered<T> {
    pub(crate) fn get(&mut self, key: &str, now: Instant) -> Option<T> {
        self.forget_old(now);
        self.kept
            .iter()
            .find(|(kept, _, _)| kept == key)
            .map(|(_, _, answer)| answer.clone())
    }

    pub(crate) fn put(&mut self, key: &str, answer: T, now: Instant) {
        self.forget_old(now);
        self.kept.retain(|(kept, _, _)| kept != key);
        if self.kept.len() >= KEPT_KEYS {
            self.kept.pop_front();
        }
        self.kept.push_back((key.to_owned(), now, answer));
    }

    /// `key` answers `now` from here on instead of `was`; with none it does everything anew. One
    /// that answers something else by now stays as it is.
    pub(crate) fn change(&mut self, key: &str, was: &T, now: Option<T>)
    where
        T: PartialEq,
    {
        let is_it = |(kept, _, answer): &(String, Instant, T)| kept == key && answer == was;
        let Some(at) = self.kept.iter().position(is_it) else {
            return;
        };
        match now {
            Some(now) => self.kept[at].2 = now,
            None => {
                self.kept.remove(at);
            }
        }
    }

    fn forget_old(&mut self, now: Instant) {
        while self
            .kept
            .front()
            .is_some_and(|(_, at, _)| now.saturating_duration_since(*at) >= LIFETIME)
        {
            self.kept.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_a_key_again_within_the_hour_only() {
        let start = Instant::now();
        let mut keys = Remembered::default();
        keys.put("k1", 7, start);
        assert_eq!(keys.get("k1", start + Duration::from_secs(60)), Some(7));
        assert_eq!(keys.get("k1", start + LIFETIME), None);
        for index in 0..=KEPT_KEYS {
            keys.put(&format!("k{index}"), index, start);
        }
        assert_eq!(keys.get("k0", start), None, "the oldest made room");
        assert_eq!(keys.get(&format!("k{KEPT_KEYS}"), start), Some(KEPT_KEYS));
    }

    #[test]
    fn a_key_answers_what_became_of_its_first_answer() {
        let now = Instant::now();
        let mut keys = Remembered::default();
        keys.put("k1", 7, now);
        keys.change("k1", &7, Some(8));
        assert_eq!(keys.get("k1", now), Some(8));
        for (key, was) in [("k1", 7), ("k2", 8)] {
            keys.change(key, &was, None);
            assert_eq!(keys.get("k1", now), Some(8), "{key} {was}");
        }
        keys.change("k1", &8, None);
        assert_eq!(keys.get("k1", now), None);
    }
}
