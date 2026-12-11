//! How often, and how much at once, the tools of a run may be used.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::Instant;

const MINUTE: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(super) struct Limits {
    /// When what is counted under a name was done lately.
    made: Mutex<HashMap<String, VecDeque<Instant>>>,
    slots: Mutex<HashMap<String, Arc<Semaphore>>>,
    /// Places of the calls that wait for one of a name's slots.
    lines: Mutex<HashMap<String, Arc<Semaphore>>>,
    /// When what is done at most once a while under a name was done last.
    last: Mutex<HashMap<String, Instant>>,
}

/// How many things under one name run at once, how many more wait their turn, and how long
/// each may wait.
#[derive(Debug, Clone, Copy)]
pub(super) struct Line {
    pub(super) at_once: usize,
    pub(super) waiting: usize,
    pub(super) wait: Duration,
}

/// Why no slot came.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NoSlot {
    /// As many as may wait their turn already do.
    LineFull,
    /// None came free while it waited.
    TooLong,
}

fn lock<T>(table: &Mutex<T>) -> MutexGuard<'_, T> {
    table.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Limits {
    /// Counts one more of `what`; `false` past `most` a minute.
    pub(super) fn within(&self, what: &str, most: usize) -> bool {
        let mut made = lock(&self.made);
        let now = Instant::now();
        let is_recent = |at: &Instant| now.duration_since(*at) <= MINUTE;
        made.retain(|_, made| made.back().is_some_and(is_recent));
        let recent = made.entry(what.to_owned()).or_default();
        while recent.front().is_some_and(|at| !is_recent(at)) {
            recent.pop_front();
        }
        if recent.len() >= most {
            return false;
        }
        recent.push_back(now);
        true
    }

    /// Whether `what` may be done now, at most once each `span`; counted when it may.
    pub(super) fn once_in(&self, what: &str, span: Duration) -> bool {
        let mut last = lock(&self.last);
        let now = Instant::now();
        if last
            .get(what)
            .is_some_and(|at| now.duration_since(*at) < span)
        {
            return false;
        }
        last.insert(what.to_owned(), now);
        true
    }

    /// One of the `most` things `what` may have under way at once, until the permit goes.
    pub(super) fn slot(&self, what: &str, most: usize) -> Option<OwnedSemaphorePermit> {
        let mut slots = lock(&self.slots);
        slots.retain(|_, slots| Arc::strong_count(slots) > 1);
        let slots = slots
            .entry(what.to_owned())
            .or_insert_with(|| Arc::new(Semaphore::new(most)));
        Arc::clone(slots).try_acquire_owned().ok()
    }

    /// A slot as `slot` gives it; past `line.at_once`, the first that comes free to those that
    /// wait their turn, in the order they came.
    pub(super) async fn slot_in_line(
        &self,
        what: &str,
        line: Line,
    ) -> Result<OwnedSemaphorePermit, NoSlot> {
        let (slots, places) = {
            let mut slots = lock(&self.slots);
            slots.retain(|_, slots| Arc::strong_count(slots) > 1);
            let mut lines = lock(&self.lines);
            lines.retain(|_, places| Arc::strong_count(places) > 1);
            let slots = slots
                .entry(what.to_owned())
                .or_insert_with(|| Arc::new(Semaphore::new(line.at_once)));
            let places = lines
                .entry(what.to_owned())
                .or_insert_with(|| Arc::new(Semaphore::new(line.waiting)));
            (Arc::clone(slots), Arc::clone(places))
        };
        if let Ok(slot) = Arc::clone(&slots).try_acquire_owned() {
            return Ok(slot);
        }
        let Ok(_place) = places.try_acquire_owned() else {
            return Err(NoSlot::LineFull);
        };
        match tokio::time::timeout(line.wait, slots.acquire_owned()).await {
            Ok(Ok(slot)) => Ok(slot),
            // Its semaphore is never closed: only the time can run out.
            _ => Err(NoSlot::TooLong),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn counts_a_minute_for_each_name_by_itself() {
        let limits = Limits::default();
        assert!(limits.within("one", 2) && limits.within("one", 2));
        assert!(!limits.within("one", 2));
        assert!(limits.within("two", 2));
        tokio::time::advance(MINUTE + Duration::from_secs(1)).await;
        assert!(limits.within("one", 2));
    }

    #[tokio::test(start_paused = true)]
    async fn once_a_while_is_once_for_each_name() {
        let limits = Limits::default();
        let span = Duration::from_secs(300);
        assert!(limits.once_in("one", span));
        assert!(!limits.once_in("one", span));
        assert!(limits.once_in("two", span));
        tokio::time::advance(span).await;
        assert!(limits.once_in("one", span));
    }

    const LINE: Line = Line {
        at_once: 1,
        waiting: 1,
        wait: Duration::from_secs(30),
    };

    /// 09JFB2J1.
    #[tokio::test(start_paused = true)]
    async fn calls_past_those_at_once_wait_their_turn_as_long_as_there_is_room() {
        let limits = Arc::new(Limits::default());
        let held = limits.slot_in_line("goal", LINE).await.unwrap();
        let waiting = tokio::spawn({
            let limits = Arc::clone(&limits);
            async move { limits.slot_in_line("goal", LINE).await.map(drop) }
        });
        tokio::task::yield_now().await;
        assert_eq!(
            limits.slot_in_line("goal", LINE).await.map(drop),
            Err(NoSlot::LineFull)
        );
        assert!(limits.slot_in_line("another", LINE).await.is_ok());
        drop(held);
        assert_eq!(waiting.await.unwrap(), Ok(()));
    }

    /// 09JFB2J1.
    #[tokio::test(start_paused = true)]
    async fn a_call_waits_only_so_long_and_frees_its_place() {
        let limits = Limits::default();
        let _held = limits.slot_in_line("goal", LINE).await.unwrap();
        assert_eq!(
            limits.slot_in_line("goal", LINE).await.map(drop),
            Err(NoSlot::TooLong)
        );
        assert_eq!(
            limits.slot_in_line("goal", LINE).await.map(drop),
            Err(NoSlot::TooLong),
            "its place was given back"
        );
    }

    #[test]
    fn a_slot_is_free_once_its_permit_goes() {
        let limits = Limits::default();
        let held = limits.slot("goal", 1).unwrap();
        assert!(limits.slot("goal", 1).is_none());
        assert!(limits.slot("another", 1).is_some());
        drop(held);
        assert!(limits.slot("goal", 1).is_some());
    }
}
