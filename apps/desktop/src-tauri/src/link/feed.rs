//! The window's event feed: one per window, each carrying everything. A window expects its
//! feed to begin with a snapshot. A window that subscribes while the link is up
//! gets one fetched for it; events arriving meanwhile wait and follow it in order, and since
//! events carry whole entities the last one for each entity wins. A window that subscribes
//! while the link is down waits for the snapshot the daemon sends on the next connection.

use std::sync::Arc;

use cm_proto::{Event, NoticeCode, Snapshot};
use tauri::ipc::{Channel, InvokeResponseBody};

/// Events held for a subscriber whose snapshot is on its way; far more than arrive in the
/// few milliseconds that takes.
const MAX_BACKLOG: usize = 4096;

/// Where the feed's JSON messages go.
pub(super) trait Sink {
    /// False once the receiving window is gone.
    fn send(&self, json: &str) -> bool;
}

impl Sink for Channel<InvokeResponseBody> {
    fn send(&self, json: &str) -> bool {
        Channel::send(self, InvokeResponseBody::Json(json.to_owned())).is_ok()
    }
}

pub(super) struct Feed<S> {
    subscribers: Vec<Subscriber<S>>,
    generation: u64,
    /// Crash and update notices that arrived with nobody to show them; the daemon sends them
    /// only once.
    held: Vec<Arc<str>>,
}

struct Subscriber<S> {
    /// The window's label: each window has at most one feed.
    window: String,
    sink: S,
    generation: u64,
    phase: Phase,
}

enum Phase {
    /// The next snapshot from the daemon starts the feed; anything before it is moot.
    AwaitingSnapshot,
    /// A snapshot was requested for this subscriber; events wait until it arrives.
    Priming(Vec<Arc<str>>),
    Live,
}

impl<S> Default for Feed<S> {
    fn default() -> Self {
        Self {
            subscribers: Vec::new(),
            generation: 0,
            held: Vec::new(),
        }
    }
}

impl<S: Sink> Feed<S> {
    /// Makes `sink` the feed of `window`, replacing its earlier one (a reloaded page). When
    /// the link is up, returns the generation for which a snapshot must be fetched and
    /// passed to [`Self::primed`].
    pub(super) fn attach(&mut self, window: &str, sink: S, is_connected: bool) -> Option<u64> {
        self.detach(window);
        self.generation += 1;
        let phase = if is_connected {
            Phase::Priming(Vec::new())
        } else {
            Phase::AwaitingSnapshot
        };
        self.subscribers.push(Subscriber {
            window: window.to_owned(),
            sink,
            generation: self.generation,
            phase,
        });
        is_connected.then_some(self.generation)
    }

    /// Ends the earlier feed of `window`, whose page went away.
    fn detach(&mut self, window: &str) {
        self.subscribers
            .retain(|subscriber| subscriber.window != window);
    }

    /// Passes on an event from the daemon to every feed it belongs in. Returns the
    /// generations to prime again: feeds whose backlog overflowed need a newer snapshot.
    pub(super) fn deliver(&mut self, event: &Event, json: &Arc<str>) -> Vec<u64> {
        if is_once_notice(event) && !self.has_live_feed() {
            // Held until a window that shows notices goes live; a priming one gets it then.
            self.held.push(Arc::clone(json));
            return Vec::new();
        }
        let mut reprime = Vec::new();
        let mut index = 0;
        while index < self.subscribers.len() {
            let outcome = self.deliver_to(index, event, json);
            match outcome {
                Delivery::Done => index += 1,
                Delivery::Reprime(generation) => {
                    reprime.push(generation);
                    index += 1;
                }
                Delivery::WindowGone => {
                    self.subscribers.remove(index);
                }
            }
        }
        reprime
    }

    fn deliver_to(&mut self, index: usize, event: &Event, json: &Arc<str>) -> Delivery {
        let subscriber = &mut self.subscribers[index];
        if let Event::Snapshot(_) = event {
            if matches!(subscriber.phase, Phase::Live) {
                return send_or_gone(&subscriber.sink, json);
            }
            // The daemon's own snapshot supersedes anything held or requested so far.
            return self.go_live(index, json, Vec::new());
        }
        match &mut subscriber.phase {
            Phase::Live => send_or_gone(&subscriber.sink, json),
            Phase::Priming(backlog) if backlog.len() < MAX_BACKLOG => {
                backlog.push(Arc::clone(json));
                Delivery::Done
            }
            Phase::Priming(backlog) => {
                backlog.clear();
                self.generation += 1;
                subscriber.generation = self.generation;
                Delivery::Reprime(self.generation)
            }
            Phase::AwaitingSnapshot => Delivery::Done,
        }
    }

    /// The snapshot fetched for `generation` arrived.
    pub(super) fn primed(&mut self, generation: u64, snapshot: &Snapshot) {
        let Some(index) = self.position(generation) else {
            return;
        };
        let subscriber = &mut self.subscribers[index];
        let Phase::Priming(backlog) = &mut subscriber.phase else {
            return;
        };
        let backlog = std::mem::take(backlog);
        match encode_snapshot(snapshot.clone()) {
            Some(message) => {
                if matches!(self.go_live(index, &message, backlog), Delivery::WindowGone) {
                    self.subscribers.remove(index);
                }
            }
            None => self.subscribers[index].phase = Phase::AwaitingSnapshot,
        }
    }

    /// The snapshot for `generation` could not be fetched; the next connection brings one.
    pub(super) fn priming_failed(&mut self, generation: u64) {
        if let Some(index) = self.position(generation) {
            let subscriber = &mut self.subscribers[index];
            if matches!(subscriber.phase, Phase::Priming(_)) {
                subscriber.phase = Phase::AwaitingSnapshot;
            }
        }
    }

    /// The connection dropped; the reconnect starts every feed with a snapshot.
    pub(super) fn disconnected(&mut self) {
        for subscriber in &mut self.subscribers {
            subscriber.phase = Phase::AwaitingSnapshot;
        }
    }

    fn position(&self, generation: u64) -> Option<usize> {
        self.subscribers
            .iter()
            .position(|subscriber| subscriber.generation == generation)
    }

    fn has_live_feed(&self) -> bool {
        self.subscribers
            .iter()
            .any(|subscriber| !matches!(subscriber.phase, Phase::AwaitingSnapshot))
    }

    /// Starts the feed at `index` with `snapshot`, then what waited for it.
    fn go_live(&mut self, index: usize, snapshot: &str, backlog: Vec<Arc<str>>) -> Delivery {
        let subscriber = &mut self.subscribers[index];
        subscriber.phase = Phase::Live;
        let held = std::mem::take(&mut self.held);
        let messages = std::iter::once(snapshot)
            .chain(backlog.iter().map(AsRef::as_ref))
            .chain(held.iter().map(AsRef::as_ref));
        for message in messages {
            if !subscriber.sink.send(message) {
                return Delivery::WindowGone;
            }
        }
        Delivery::Done
    }
}

enum Delivery {
    Done,
    Reprime(u64),
    WindowGone,
}

fn send_or_gone(sink: &impl Sink, message: &str) -> Delivery {
    if sink.send(message) {
        Delivery::Done
    } else {
        Delivery::WindowGone
    }
}

fn encode_snapshot(snapshot: Snapshot) -> Option<String> {
    match serde_json::to_string(&Event::Snapshot(Box::new(snapshot))) {
        Ok(json) => Some(json),
        Err(error) => {
            tracing::error!(%error, "could not encode a snapshot for a window");
            None
        }
    }
}

/// Notices the daemon sends to its first subscriber only.
fn is_once_notice(event: &Event) -> bool {
    matches!(
        event,
        Event::Notice(notice)
            if matches!(notice.code, NoticeCode::DaemonRecovered | NoticeCode::DaemonUpdated)
    )
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use cm_model::InstanceId;
    use cm_proto::{Notice, Removed};
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::test_fixtures::{snapshot, view};

    #[derive(Clone, Default)]
    struct Recorder {
        messages: Rc<RefCell<Vec<String>>>,
        is_closed: Rc<RefCell<bool>>,
    }

    impl Sink for Recorder {
        fn send(&self, json: &str) -> bool {
            if *self.is_closed.borrow() {
                return false;
            }
            self.messages.borrow_mut().push(json.to_owned());
            true
        }
    }

    impl Recorder {
        fn take(&self) -> Vec<String> {
            std::mem::take(&mut self.messages.borrow_mut())
        }
    }

    fn encode(event: &Event) -> Arc<str> {
        serde_json::to_string(event).unwrap().into()
    }

    fn removed(id: InstanceId) -> (Event, Arc<str>) {
        let event = Event::InstanceRemoved(Removed { id });
        let json = encode(&event);
        (event, json)
    }

    fn prefs_changed() -> (Event, Arc<str>) {
        let event = Event::PrefsChanged(Box::default());
        let json = encode(&event);
        (event, json)
    }

    fn crash_notice() -> (Event, Arc<str>) {
        let event = Event::Notice(Notice::new(NoticeCode::DaemonRecovered, None));
        let json = encode(&event);
        (event, json)
    }

    fn snapshot_event(snapshot: Snapshot) -> (Event, Arc<str>) {
        let event = Event::Snapshot(Box::new(snapshot));
        let json = encode(&event);
        (event, json)
    }

    fn main_feed(feed: &mut Feed<Recorder>, is_connected: bool) -> (Recorder, Option<u64>) {
        let sink = Recorder::default();
        let generation = feed.attach("main", sink.clone(), is_connected);
        (sink, generation)
    }

    #[test]
    fn a_subscriber_on_a_live_link_starts_with_its_snapshot_then_the_held_events() {
        let mut feed = Feed::default();
        let (sink, generation) = main_feed(&mut feed, true);
        let (event, json) = removed(InstanceId::generate());
        assert!(feed.deliver(&event, &json).is_empty());
        assert!(sink.take().is_empty());

        let snapshot = snapshot(Vec::new());
        feed.primed(generation.unwrap(), &snapshot);
        let (_, expected) = snapshot_event(snapshot);
        assert_eq!(sink.take(), vec![expected.to_string(), json.to_string()]);

        let (event, json) = prefs_changed();
        feed.deliver(&event, &json);
        assert_eq!(sink.take(), vec![json.to_string()]);
    }

    #[test]
    fn the_daemons_snapshot_supersedes_a_pending_one() {
        let mut feed = Feed::default();
        let (sink, generation) = main_feed(&mut feed, true);
        let (event, json) = removed(InstanceId::generate());
        feed.deliver(&event, &json);
        let (daemon_event, daemon_json) = snapshot_event(snapshot(Vec::new()));
        feed.deliver(&daemon_event, &daemon_json);
        feed.primed(generation.unwrap(), &snapshot(Vec::new()));
        assert_eq!(sink.take(), vec![daemon_json.to_string()]);
    }

    #[test]
    fn a_subscriber_on_a_down_link_waits_for_the_next_snapshot() {
        let mut feed = Feed::default();
        let (sink, generation) = main_feed(&mut feed, false);
        assert_eq!(generation, None);
        let (event, json) = prefs_changed();
        feed.deliver(&event, &json);
        let (snapshot, snapshot_json) = snapshot_event(snapshot(Vec::new()));
        feed.deliver(&snapshot, &snapshot_json);
        feed.deliver(&event, &json);
        assert_eq!(
            sink.take(),
            vec![snapshot_json.to_string(), json.to_string()]
        );
    }

    #[test]
    fn keeps_a_crash_notice_until_someone_can_see_it() {
        let mut feed = Feed::default();
        let (event, json) = crash_notice();
        feed.deliver(&event, &json);
        let (sink, generation) = main_feed(&mut feed, true);
        let snapshot = snapshot(Vec::new());
        feed.primed(generation.unwrap(), &snapshot);
        let (_, expected) = snapshot_event(snapshot);
        assert_eq!(sink.take(), vec![expected.to_string(), json.to_string()]);
    }

    #[test]
    fn keeps_an_update_notice_until_someone_can_see_it() {
        let mut feed = Feed::default();
        let event = Event::Notice(Notice::new(NoticeCode::DaemonUpdated, None));
        let json = encode(&event);
        feed.deliver(&event, &json);
        let (sink, generation) = main_feed(&mut feed, true);
        let snapshot = snapshot(Vec::new());
        feed.primed(generation.unwrap(), &snapshot);
        let (_, expected) = snapshot_event(snapshot);
        assert_eq!(sink.take(), vec![expected.to_string(), json.to_string()]);
    }

    #[test]
    fn a_replaced_subscriber_hears_nothing_more() {
        let mut feed = Feed::default();
        let (first, old) = main_feed(&mut feed, true);
        let (second, new) = main_feed(&mut feed, true);
        let stale = snapshot(Vec::new());
        feed.primed(old.unwrap(), &stale);
        let fresh = snapshot(vec![view(InstanceId::generate(), 1, "Work")]);
        feed.primed(new.unwrap(), &fresh);
        assert!(first.take().is_empty());
        let (_, expected) = snapshot_event(fresh);
        assert_eq!(second.take(), vec![expected.to_string()]);
    }

    #[test]
    fn drops_a_subscriber_whose_window_is_gone() {
        let mut feed = Feed::default();
        let (sink, generation) = main_feed(&mut feed, true);
        feed.primed(generation.unwrap(), &snapshot(Vec::new()));
        *sink.is_closed.borrow_mut() = true;
        let (event, json) = prefs_changed();
        feed.deliver(&event, &json);
        assert!(feed.subscribers.is_empty());
    }

    #[test]
    fn a_reconnect_restarts_the_feed_from_the_daemons_snapshot() {
        let mut feed = Feed::default();
        let (sink, generation) = main_feed(&mut feed, true);
        let first = snapshot(Vec::new());
        feed.primed(generation.unwrap(), &first);
        feed.disconnected();
        let (event, json) = prefs_changed();
        feed.deliver(&event, &json);
        let (event, next) = snapshot_event(snapshot(Vec::new()));
        feed.deliver(&event, &next);
        let (_, first) = snapshot_event(first);
        assert_eq!(sink.take(), vec![first.to_string(), next.to_string()]);
    }

    #[test]
    fn asks_for_a_newer_snapshot_when_the_backlog_overflows() {
        let mut feed = Feed::default();
        let (sink, first) = main_feed(&mut feed, true);
        let (event, json) = prefs_changed();
        let mut reprime = Vec::new();
        for _ in 0..=MAX_BACKLOG {
            reprime.extend(feed.deliver(&event, &json));
        }
        assert_eq!(reprime.len(), 1);
        let second = reprime[0];
        assert_ne!(first, Some(second));
        feed.primed(first.unwrap(), &snapshot(Vec::new()));
        let fresh = snapshot(vec![view(InstanceId::generate(), 1, "Work")]);
        feed.primed(second, &fresh);
        let (_, expected) = snapshot_event(fresh);
        assert_eq!(sink.take(), vec![expected.to_string()]);
    }
}
