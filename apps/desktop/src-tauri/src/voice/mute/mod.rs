//! Other sound muted while the microphone records (`muteWhileRecording`), as OpenLess does it:
//! the default output device's own mute switch (no volume change, no pausing players), turned
//! on once a recording counts and back off when the microphone stops, however the recording
//! ends. Only what was off is turned on, and only that is turned off again.
//!
//! The switching runs on a thread of its own, in the order asked: a mute may wait for the start
//! sound to play, and the stop sound plays once the sound is back. What is muted is noted in a
//! file first, so a crash or a forced quit is undone at the next start; quitting and a panic put
//! the sound back at once.

mod control;
#[cfg(target_os = "macos")]
mod mac;
mod record;
#[cfg(windows)]
mod windows;

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, MutexGuard, Once, PoisonError, TryLockError};
use std::thread;
use std::time::{Duration, Instant};

use tauri::AppHandle;

use self::control::Controller;
use self::record::{FileStore, NoStore, Store};
use super::sounds::{self, Cue};

#[cfg(target_os = "macos")]
type Platform = mac::CoreAudio;
#[cfg(windows)]
type Platform = windows::Endpoint;
#[cfg(not(any(target_os = "macos", windows)))]
type Platform = none::Nothing;

/// One for the process: the worker, quitting and the panic hook all reach it.
static CONTROLLER: Mutex<Option<Controller<Platform>>> = Mutex::new(None);

enum Request {
    Mute { after: Duration },
    Restore { then: Option<Cue> },
}

/// The session's handle on the mute.
pub(crate) struct Mute {
    app: AppHandle,
    requests: Option<Sender<Request>>,
}

impl Mute {
    /// Starts the worker, which first puts back what a crashed run left muted.
    pub(crate) fn start(app: &AppHandle) -> Self {
        let store: Box<dyn Store> = match FileStore::in_data_folder() {
            Some(store) => Box::new(store),
            None => Box::new(NoStore),
        };
        *lock() = Some(Controller::new(Platform::default(), store));
        install_panic_hook();
        let (requests, received) = mpsc::channel();
        let worker = app.clone();
        let spawned = thread::Builder::new()
            .name("voice-mute".into())
            .spawn(move || run(&worker, &received));
        if let Err(error) = &spawned {
            tracing::warn!(%error, "could not start muting other sound while recording");
        }
        Self {
            app: app.clone(),
            requests: spawned.is_ok().then_some(requests),
        }
    }

    /// Mutes other sound `after` from now (once the start sound has played).
    pub(crate) fn mute(&self, after: Duration) {
        self.send(Request::Mute { after });
    }

    /// Puts the sound back, then plays `then`.
    pub(crate) fn restore(&self, then: Option<Cue>) {
        if !self.send(Request::Restore { then })
            && let Some(cue) = then
        {
            sounds::play(&self.app, cue);
        }
    }

    fn send(&self, request: Request) -> bool {
        self.requests
            .as_ref()
            .is_some_and(|requests| requests.send(request).is_ok())
    }
}

/// The app is quitting: the sound back on now, and no more muting.
pub(crate) fn shut_down() {
    if let Some(controller) = lock().as_mut() {
        controller.close();
    }
}

fn run(app: &AppHandle, requests: &Receiver<Request>) {
    with_controller(Controller::recover);
    let mut due: Option<Instant> = None;
    loop {
        let request = match due {
            Some(at) => match requests.recv_timeout(at.saturating_duration_since(Instant::now())) {
                Ok(request) => Some(request),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            },
            None => match requests.recv() {
                Ok(request) => Some(request),
                Err(_) => break,
            },
        };
        match request {
            None => {
                due = None;
                with_controller(Controller::mute);
            }
            Some(Request::Mute { after }) if after.is_zero() => {
                due = None;
                with_controller(Controller::mute);
            }
            Some(Request::Mute { after }) => due = Some(Instant::now() + after),
            Some(Request::Restore { then }) => {
                // A mute still waiting for the start sound never happens.
                due = None;
                with_controller(Controller::restore);
                if let Some(cue) = then {
                    sounds::play(app, cue);
                }
            }
        }
    }
    with_controller(Controller::restore);
}

fn with_controller(work: impl FnOnce(&mut Controller<Platform>)) {
    if let Some(controller) = lock().as_mut() {
        work(controller);
    }
}

fn lock() -> MutexGuard<'static, Option<Controller<Platform>>> {
    // A panic mid-switch leaves at worst a record to put back, which the controller handles.
    CONTROLLER.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A panic anywhere puts the sound back before the app may go down. Not when the panic is the
/// worker's own, mid-switch, holding the lock: the record covers that at the next start.
fn install_panic_hook() {
    static INSTALLED: Once = Once::new();
    INSTALLED.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let controller = match CONTROLLER.try_lock() {
                Ok(controller) => Some(controller),
                Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
                Err(TryLockError::WouldBlock) => None,
            };
            if let Some(mut controller) = controller
                && let Some(controller) = controller.as_mut()
            {
                controller.restore();
            }
            previous(info);
        }));
    });
}

#[cfg(not(any(target_os = "macos", windows)))]
mod none {
    use super::control::{Applied, Output};
    use super::record::Record;

    #[derive(Default)]
    pub(super) struct Nothing;

    impl Output for Nothing {
        fn plan(&self) -> Result<Option<Record>, String> {
            Ok(None)
        }

        fn set(&self, _record: &Record, _is_muted: bool) -> Result<Applied, String> {
            Ok(Applied::Done)
        }
    }
}
