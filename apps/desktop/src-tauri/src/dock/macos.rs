//! macOS: a regular app while anything of it is on screen, an accessory app otherwise (when the
//! person chose so). Every decision and policy change runs on the main thread, in order with the
//! window's own show and hide.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use cm_proto::Event;
use tauri::{ActivationPolicy, AppHandle, Manager, Runtime, WebviewWindow};

use super::policy::{self, Scene};
use crate::link::LinkEvent;
use crate::{native, tray, voice, window};

pub(crate) struct DockIcon {
    /// A self-test stays out of the Dock throughout, so nothing here touches it.
    is_managed: bool,
    /// Started by the login item, out of the Dock (`shell`), and the window not shown or kept
    /// in the background yet: nothing brings the icon in until that is settled.
    is_login_start: AtomicBool,
    /// The person closed the main window and it has not shown since. Visibility alone can't
    /// say so: hiding the app (⌘H) takes the window off screen as well.
    is_window_closed: AtomicBool,
    hides_in_background: AtomicBool,
    /// Whether the app is an accessory app now.
    is_hidden: AtomicBool,
    /// The icon may not leave before this: a second after it last showed (at launch, or
    /// coming back), or after the window left full screen.
    held_until: Mutex<Instant>,
    /// A later look is already on its way; each look schedules another while still held.
    is_rechecking: AtomicBool,
}

impl DockIcon {
    /// `is_login_launch`: the app starts as an accessory app, as `shell` sets it.
    pub(crate) fn new(is_managed: bool, is_login_launch: bool) -> Self {
        let now = Instant::now();
        let is_login_start = is_managed && is_login_launch;
        Self {
            is_managed,
            is_login_start: AtomicBool::new(is_login_start),
            is_window_closed: AtomicBool::new(false),
            hides_in_background: AtomicBool::new(false),
            is_hidden: AtomicBool::new(is_login_start),
            held_until: Mutex::new(policy::hold(now, now)),
            is_rechecking: AtomicBool::new(false),
        }
    }

    fn held_until(&self) -> Instant {
        *self
            .held_until
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn hold(&self) {
        let mut held_until = self
            .held_until
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *held_until = policy::hold(*held_until, Instant::now());
    }
}

/// Learns the preference from the daemon; whether it changed.
pub(crate) fn follow<R: Runtime>(app: &AppHandle<R>, event: LinkEvent<'_>) -> bool {
    let hides = match event {
        LinkEvent::Daemon(Event::Snapshot(snapshot)) => {
            snapshot.preferences.hide_icon_in_background
        }
        LinkEvent::Daemon(Event::PrefsChanged(preferences)) => preferences.hide_icon_in_background,
        _ => return false,
    };
    app.try_state::<DockIcon>()
        .is_some_and(|state| state.hides_in_background.swap(hides, Ordering::SeqCst) != hides)
}

/// Whether the app is out of the Dock now, so the menu bar extra carries what the Dock icon
/// would show.
pub(crate) fn is_hidden<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.try_state::<DockIcon>()
        .is_some_and(|state| state.is_hidden.load(Ordering::SeqCst))
}

/// Looks at what is on screen and leaves or rejoins the Dock to match.
pub(crate) fn refresh<R: Runtime>(app: &AppHandle<R>) {
    let handle = app.clone();
    if let Err(error) = app.run_on_main_thread(move || sync(&handle)) {
        tracing::warn!(%error, "could not schedule a Dock icon update");
    }
}

/// The person closed the main window. Leaving full screen first animates, so then the icon
/// is held for it.
pub(crate) fn main_window_closed<R: Runtime>(app: &AppHandle<R>, was_full_screen: bool) {
    let Some(state) = app.try_state::<DockIcon>() else {
        return;
    };
    state.is_window_closed.store(true, Ordering::SeqCst);
    if was_full_screen {
        state.hold();
    }
    refresh(app);
}

/// Whether a launch stays in the background: no window and no Dock icon, only the menu bar
/// extra. Only one by the login item can.
pub(crate) fn starts_in_background<R: Runtime>(app: &AppHandle<R>, is_login_launch: bool) -> bool {
    app.try_state::<DockIcon>().is_some_and(|state| {
        state.is_managed
            && policy::starts_in_background(
                is_login_launch,
                state.hides_in_background.load(Ordering::SeqCst),
                tray::is_shown(app),
            )
    })
}

/// Keeps a login launch in the background, as if the person had closed the window.
pub(crate) fn stay_in_background<R: Runtime>(app: &AppHandle<R>) {
    let Some(state) = app.try_state::<DockIcon>() else {
        return;
    };
    state.is_window_closed.store(true, Ordering::SeqCst);
    state.is_login_start.store(false, Ordering::SeqCst);
    tracing::info!("started at login in the background");
    refresh(app);
}

/// Back in the Dock before the main window shows, so it opens in a regular app with its menu
/// bar. On the main thread, right before the window's own show.
pub(crate) fn before_show<R: Runtime>(app: &AppHandle<R>) {
    if let Some(state) = app.try_state::<DockIcon>()
        && state.is_managed
    {
        state.is_login_start.store(false, Ordering::SeqCst);
        state.is_window_closed.store(false, Ordering::SeqCst);
        set_hidden(app, &state, false);
    }
}

fn sync<R: Runtime>(app: &AppHandle<R>) {
    let Some(state) = app.try_state::<DockIcon>() else {
        return;
    };
    if !state.is_managed || state.is_login_start.load(Ordering::SeqCst) {
        return;
    }
    let is_main_window_open = !state.is_window_closed.load(Ordering::SeqCst)
        || window::main_window(app).is_none_or(|main| main.is_visible().unwrap_or(true));
    let scene = Scene {
        hides_in_background: state.hides_in_background.load(Ordering::SeqCst),
        is_main_window_open,
        has_other_windows: app.webview_windows().into_iter().any(|(label, other)| {
            label != window::MAIN && !voice::is_capsule(&label) && is_open(&other)
        }),
        has_menu_bar_extra: tray::is_shown(app),
    };
    let hides = !policy::shows_icon(scene);
    tracing::debug!(?scene, hides, "the Dock icon looks at the screen");
    if hides
        && !state.is_hidden.load(Ordering::SeqCst)
        && let Some(wait) = policy::wait_before_hiding(Instant::now(), state.held_until())
    {
        recheck_after(app, &state, wait);
        return;
    }
    set_hidden(app, &state, hides);
}

/// Shown, or minimized into the Dock; open when unsure, which keeps the icon.
fn is_open<R: Runtime>(window: &WebviewWindow<R>) -> bool {
    window.is_visible().unwrap_or(true) || window.is_minimized().unwrap_or(true)
}

fn set_hidden<R: Runtime>(app: &AppHandle<R>, state: &DockIcon, hides: bool) {
    if state.is_hidden.load(Ordering::SeqCst) == hides {
        return;
    }
    let policy = if hides {
        ActivationPolicy::Accessory
    } else {
        ActivationPolicy::Regular
    };
    if let Err(error) = app.set_activation_policy(policy) {
        tracing::warn!(%error, "could not change the Dock icon");
        return;
    }
    state.is_hidden.store(hides, Ordering::SeqCst);
    if !hides {
        state.hold();
    }
    tracing::info!(is_hidden = hides, "the Dock icon follows the main window");
    // What the Dock icon showed moves to the menu bar extra, or back.
    native::refresh_menu_bar_extra(app);
}

/// Looks again once the hold is over; the window may well be back by then.
fn recheck_after<R: Runtime>(app: &AppHandle<R>, state: &DockIcon, delay: Duration) {
    if state.is_rechecking.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(delay).await;
        if let Some(state) = app.try_state::<DockIcon>() {
            state.is_rechecking.store(false, Ordering::SeqCst);
        }
        refresh(&app);
    });
}
