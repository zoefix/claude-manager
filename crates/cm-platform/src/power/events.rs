//! Sleep and wake, delivered from the platform's notification thread to an async receiver.

use std::fmt;
use std::sync::mpsc as blocking;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::mpsc;

use super::{PowerError, SLEEP_GRACE};

/// Few events ever wait: a sleep, then a wake.
const CAPACITY: usize = 8;

#[derive(Debug)]
pub enum PowerEvent {
    /// The system is going to sleep: by idling out, by the lid, the menu or the power button.
    /// It waits until the notice is dropped or [`SLEEP_GRACE`] has passed, whichever comes
    /// first; the network still works meanwhile. Nothing can cancel it. On a Modern Standby
    /// PC this comes when Windows is about to pause desktop programs, which can be a while
    /// after the screen went off.
    WillSleep(SleepNotice),
    /// The system is running again; the network may still be coming up. It may also come for
    /// a macOS dark wake (Power Nap), followed by another sleep. A Modern Standby PC may
    /// report it before or after the screen turns on.
    Woke,
}

/// Holds the system's sleep back until it is dropped, for at most [`SLEEP_GRACE`].
pub struct SleepNotice {
    _release: blocking::SyncSender<()>,
}

impl SleepNotice {
    /// Lets the system sleep now; the same as dropping the notice.
    pub fn ready(self) {}
}

impl fmt::Debug for SleepNotice {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SleepNotice")
            .finish_non_exhaustive()
    }
}

/// Sleep and wake notifications for as long as it lives. Dropping it stops them; on macOS,
/// while the system waits on a [`SleepNotice`] held elsewhere, the drop waits with it, at
/// most [`SLEEP_GRACE`].
pub struct PowerEvents {
    // Dropped first: notices nobody read yet let the system go before the watch ends.
    receiver: mpsc::Receiver<PowerEvent>,
    _watch: Watch,
}

#[cfg(target_os = "linux")]
use super::linux::Watch;
#[cfg(target_os = "macos")]
use super::macos::Watch;
#[cfg(windows)]
use super::windows::Watch;

impl PowerEvents {
    /// Registers for the system's notifications, on a thread or queue of the platform's own;
    /// no async runtime is needed to start it.
    pub fn start() -> Result<Self, PowerError> {
        let (sender, receiver) = mpsc::channel(CAPACITY);
        let watch = Watch::start(Arc::new(Dispatcher::new(sender, SLEEP_GRACE)))?;
        Ok(Self {
            receiver,
            _watch: watch,
        })
    }

    /// The next event. `None` only if the platform stopped delivering.
    pub async fn recv(&mut self) -> Option<PowerEvent> {
        self.receiver.recv().await
    }
}

impl fmt::Debug for PowerEvents {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PowerEvents")
            .finish_non_exhaustive()
    }
}

/// What the platform callbacks call; it never blocks for longer than the grace period and
/// never panics.
pub(crate) struct Dispatcher {
    sender: mpsc::Sender<PowerEvent>,
    grace: Duration,
    /// Windows reports one wake twice (automatic, then by the user); one is enough.
    has_woken: Mutex<bool>,
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
impl Dispatcher {
    pub(crate) fn new(sender: mpsc::Sender<PowerEvent>, grace: Duration) -> Self {
        Self {
            sender,
            grace,
            has_woken: Mutex::new(false),
        }
    }

    /// Returns once the receiver let go of the notice, or the grace period ran out, or there
    /// is nobody to tell.
    pub(crate) fn will_sleep(&self) {
        *self
            .has_woken
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = false;
        let (release, released) = blocking::sync_channel(1);
        let notice = SleepNotice { _release: release };
        if self.sender.try_send(PowerEvent::WillSleep(notice)).is_err() {
            return;
        }
        // Nothing is ever sent: the notice being dropped disconnects the channel.
        let _ = released.recv_timeout(self.grace);
    }

    pub(crate) fn woke(&self) {
        let mut has_woken = self
            .has_woken
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !*has_woken && self.sender.try_send(PowerEvent::Woke).is_ok() {
            *has_woken = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Instant;

    use super::*;

    fn dispatcher(grace: Duration) -> (Arc<Dispatcher>, mpsc::Receiver<PowerEvent>) {
        let (sender, receiver) = mpsc::channel(CAPACITY);
        (Arc::new(Dispatcher::new(sender, grace)), receiver)
    }

    #[test]
    fn sleep_waits_until_the_notice_is_released() {
        let (dispatcher, mut receiver) = dispatcher(Duration::from_secs(60));
        let started = Instant::now();
        let sleeping = thread::spawn({
            let dispatcher = Arc::clone(&dispatcher);
            move || dispatcher.will_sleep()
        });
        let Some(PowerEvent::WillSleep(notice)) = receiver.blocking_recv() else {
            panic!("expected a sleep notice");
        };
        assert!(!sleeping.is_finished());
        notice.ready();
        sleeping.join().unwrap();
        assert!(started.elapsed() < Duration::from_secs(30));
    }

    #[test]
    fn sleep_goes_ahead_after_the_grace_period() {
        let (dispatcher, mut receiver) = dispatcher(Duration::from_millis(20));
        let sleeping = thread::spawn({
            let dispatcher = Arc::clone(&dispatcher);
            move || dispatcher.will_sleep()
        });
        let Some(PowerEvent::WillSleep(notice)) = receiver.blocking_recv() else {
            panic!("expected a sleep notice");
        };
        sleeping.join().unwrap();
        drop(notice);
    }

    #[test]
    fn sleep_does_not_wait_when_nobody_listens() {
        let (dispatcher, receiver) = dispatcher(Duration::from_secs(60));
        drop(receiver);
        dispatcher.will_sleep();
    }

    #[test]
    fn sleep_does_not_wait_when_notices_go_unread() {
        let (dispatcher, mut receiver) = dispatcher(Duration::from_secs(60));
        let queued = thread::spawn({
            let dispatcher = Arc::clone(&dispatcher);
            move || dispatcher.will_sleep()
        });
        let Some(PowerEvent::WillSleep(notice)) = receiver.blocking_recv() else {
            panic!("expected a sleep notice");
        };
        drop(notice);
        queued.join().unwrap();
        for _ in 0..CAPACITY {
            assert!(dispatcher.sender.try_send(PowerEvent::Woke).is_ok());
        }
        dispatcher.will_sleep();
    }

    #[test]
    fn dropping_the_receiver_releases_queued_notices() {
        let (dispatcher, receiver) = dispatcher(Duration::from_secs(60));
        let sleeping = thread::spawn({
            let dispatcher = Arc::clone(&dispatcher);
            move || dispatcher.will_sleep()
        });
        while dispatcher.sender.capacity() == CAPACITY {
            thread::yield_now();
        }
        drop(receiver);
        sleeping.join().unwrap();
    }

    #[test]
    fn one_wake_is_reported_once_until_the_next_sleep() {
        let (dispatcher, mut receiver) = dispatcher(Duration::ZERO);
        dispatcher.woke();
        dispatcher.woke();
        dispatcher.will_sleep();
        dispatcher.woke();
        dispatcher.woke();
        drop(dispatcher);
        let mut events = Vec::new();
        while let Some(event) = receiver.blocking_recv() {
            events.push(match event {
                PowerEvent::WillSleep(_) => "sleep",
                PowerEvent::Woke => "woke",
            });
        }
        assert_eq!(events, ["woke", "sleep", "woke"]);
    }
}
