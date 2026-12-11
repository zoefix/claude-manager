//! Voice input's native half (`docs/voice-input.md`): the global hotkey (`hotkey`), the
//! microphone (`capture`), the recording's course (`session`), filling in the text
//! (`insert`), other sound muted while recording (`mute`), the floating capsule (`overlay`),
//! permissions, sounds, and the daemon's part
//! (`daemon`, the only place that calls it). Started by the main app's setup only: never in a
//! desktop helper app, a self-test, or a launch refused outside the Applications folder.

pub(crate) mod commands;

mod capture;
mod daemon;
mod hotkey;
mod insert;
mod mute;
mod overlay;
mod permissions;
mod session;
mod settings;
mod sounds;
mod state;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager, WindowEvent};
use tokio::sync::mpsc::{self, UnboundedSender};

use self::daemon::Heard;
use self::hotkey::Hotkey;
pub(crate) use self::overlay::is_capsule;
use self::overlay::{Capsule, Look};
use self::session::Command;
use self::settings::Settings;
use self::state::{ACCESS_EVENT, HotkeyStatus, VoiceAccess, VoiceState};
use crate::link::DaemonLink;
use crate::{focus, window};

/// After asking for Accessibility, how long and how often to look whether it was given.
const TRUST_WATCH: Duration = Duration::from_secs(120);
const TRUST_POLL: Duration = Duration::from_secs(2);

/// Voice input, managed by the app.
pub(crate) struct Voice {
    inner: Arc<Inner>,
}

pub(crate) struct Inner {
    app: AppHandle,
    link: DaemonLink,
    hotkey: Hotkey,
    capsule: Capsule,
    mute: mute::Mute,
    /// The last state published, for `voice_state`.
    state: Mutex<VoiceState>,
    settings: Mutex<Settings>,
    commands: UnboundedSender<Command>,
}

/// Follows the daemon's preferences and starts the session task. Before the link starts, so
/// the first snapshot's preferences are heard.
pub(crate) fn start(app: &AppHandle, link: &DaemonLink) {
    let (commands, receiver) = mpsc::unbounded_channel();
    let decisions = commands.clone();
    let hotkey = Hotkey::new(Arc::new(move |action| {
        let _ = decisions.send(Command::Hotkey(action));
    }));
    let inner = Arc::new(Inner {
        app: app.clone(),
        link: link.clone(),
        hotkey,
        capsule: Capsule::default(),
        mute: mute::Mute::start(app),
        state: Mutex::new(VoiceState::idle()),
        settings: Mutex::new(Settings::default()),
        commands: commands.clone(),
    });
    link.add_listener(move |event| {
        let command = match daemon::heard(event) {
            Some(Heard::Preferences(preferences)) => {
                // The look first: the capsule is made with it once voice input turns on.
                let _ = commands.send(Command::Look(Look::of(preferences)));
                Command::Settings(Settings::of(&preferences.voice))
            }
            Some(Heard::Partial { session, text }) => Command::Partial {
                session: session.to_owned(),
                text: text.to_owned(),
            },
            Some(Heard::Polishing { session, text }) => Command::Polishing {
                session: session.to_owned(),
                text: text.to_owned(),
            },
            None => return,
        };
        let _ = commands.send(command);
    });
    follow_main_window_focus(app, &inner);
    app.manage(Voice {
        inner: Arc::clone(&inner),
    });
    tauri::async_runtime::spawn(session::run(inner, receiver));
}

/// The app is quitting: sound muted for a recording comes back now.
pub(crate) fn shut_down() {
    mute::shut_down();
}

/// A hotkey the settings page suspended comes back once the main window loses the keyboard.
fn follow_main_window_focus(app: &AppHandle, inner: &Arc<Inner>) {
    let Some(main) = window::main_window(app) else {
        return;
    };
    let watched = main.clone();
    let inner = Arc::clone(inner);
    main.on_window_event(move |event| {
        // On Windows the flag drops whenever WebView2's own window takes the focus, so the
        // system says whether the window is still in front.
        if matches!(event, WindowEvent::Focused(false))
            && !focus::has_focus(&watched.as_ref().window())
        {
            let mut interpreter = hotkey::lock(inner.hotkey.interpreter());
            if interpreter.is_suspended(hotkey::now_ms()) {
                interpreter.suspend(false, hotkey::now_ms());
            }
        }
    });
}

impl Voice {
    fn send(&self, command: Command) {
        if self.inner.commands.send(command).is_err() {
            tracing::warn!("voice input has stopped");
        }
    }

    fn state(&self) -> VoiceState {
        lock(&self.inner.state).clone()
    }

    fn access(&self) -> VoiceAccess {
        VoiceAccess {
            microphone: permissions::microphone(),
            accessibility: permissions::accessibility(),
            hotkey: self.inner.hotkey.status(),
        }
    }

    /// While the settings page records a new hotkey, the hook lets every key pass.
    fn suspend_hotkey(&self, is_suspended: bool) {
        hotkey::lock(self.inner.hotkey.interpreter()).suspend(is_suspended, hotkey::now_ms());
    }

    /// Installs the hotkey now if Accessibility came since it could not be.
    fn retry_hotkey(&self) {
        if self.inner.hotkey.status() == HotkeyStatus::NeedsAccessibility
            && permissions::is_accessibility_trusted()
        {
            self.inner.refresh_hotkey();
        }
    }

    /// Looks for a while whether the person allowed Accessibility, then installs the hotkey.
    fn watch_trust(&self) {
        let voice = Arc::clone(&self.inner);
        tauri::async_runtime::spawn(async move {
            let polls = TRUST_WATCH.as_secs() / TRUST_POLL.as_secs();
            for _ in 0..polls {
                tokio::time::sleep(TRUST_POLL).await;
                if permissions::is_accessibility_trusted() {
                    voice.refresh_hotkey();
                    return;
                }
            }
        });
    }
}

impl Inner {
    /// Matches the hook to the settings; tells the window when its status changed.
    fn refresh_hotkey(&self) {
        let before = self.hotkey.status();
        let after = self.hotkey.apply(&self.settings);
        self.announce_hotkey(before, after);
    }

    /// [`Inner::refresh_hotkey`], replacing a hook the system took away.
    fn check_hotkey(&self) {
        let before = self.hotkey.status();
        let after = self.hotkey.check(&self.settings);
        self.announce_hotkey(before, after);
    }

    fn announce_hotkey(&self, before: HotkeyStatus, after: HotkeyStatus) {
        if after != before {
            let access = VoiceAccess {
                microphone: permissions::microphone(),
                accessibility: permissions::accessibility(),
                hotkey: after,
            };
            if let Err(error) = self.app.emit_to(window::MAIN, ACCESS_EVENT, access) {
                tracing::debug!(%error, "could not tell the window about the voice hotkey");
            }
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Each value is replaced whole, so a panic elsewhere cannot leave one half-written.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
