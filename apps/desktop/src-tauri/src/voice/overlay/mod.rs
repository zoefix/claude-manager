//! The capsule: a floating window at the bottom of the screen with the focus, showing a
//! recording to the app the person dictates into. It never takes the focus and holds no
//! capability, so its page can call nothing and cannot `listen` (`docs/voice-input.md`
//! 〈膠囊視窗〉):
//!
//! - State goes in through `eval`: `window.__cmVoiceState` and a `cm-voice-state` DOM event.
//! - Its two buttons navigate to `https://voice-capsule.invalid/copy` or `/dismiss`; the
//!   window's own navigation handler turns those into [`CapsuleAction`]s and cancels them. The
//!   page sends no data: copying uses the text the shell holds.
//!
//! - Its address carries the app's language and chosen appearance (`look`); the page loads
//!   again when they change.
//! - Each session picks its screen once, when it first shows (`place`, `focus`): the one with
//!   the frontmost app's focused window, else the one with the pointer. The window keeps one
//!   size with room for the halo; it lets every click through, but for the failure card's while
//!   the pointer is over it.
//!
//! macOS asks the system to bring the app forward whenever it creates a webview window (wry),
//! so the window is made once, hidden, when voice input turns on, not when a recording starts
//! in another app.

mod appear;
mod look;
#[cfg(target_os = "macos")]
mod mac;
mod place;
#[cfg(windows)]
mod windows;

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};

use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindow};

use self::appear::{Shown, announce, appear, find_place};
pub(crate) use self::look::Look;
use self::place::WINDOW;
use super::state::VoiceState;

pub(crate) const LABEL: &str = "voice-capsule";
const PAGE: &str = "capsule.html";
const ACTION_HOST: &str = "voice-capsule.invalid";

pub(crate) fn is_capsule(label: &str) -> bool {
    label == LABEL
}

/// What the page shows, for what the window does with the pointer; the window's size is the
/// same for both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Size {
    /// Recording to done: the pointer passes through it.
    Compact,
    /// A failure with the text to copy: it takes clicks while the pointer is over the card.
    Card,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CapsuleAction {
    Copy,
    Dismiss,
}

impl CapsuleAction {
    /// The action a navigation of the capsule's page stands for.
    fn of(url: &Url) -> Option<Self> {
        if url.scheme() != "https" || url.host_str() != Some(ACTION_HOST) {
            return None;
        }
        match url.path() {
            "/copy" => Some(Self::Copy),
            "/dismiss" => Some(Self::Dismiss),
            _ => None,
        }
    }
}

/// The capsule's window and the last state it was given.
#[derive(Default)]
pub(crate) struct Capsule {
    /// JSON of the last state, for a page that loads after it.
    last: Arc<Mutex<Option<String>>>,
    look: Mutex<Look>,
    /// The session of the last state.
    session: Mutex<Option<String>>,
    shown: Arc<Shown>,
}

impl Capsule {
    /// Makes the hidden window if there is none. Off the main thread.
    pub(crate) fn prepare(
        &self,
        app: &AppHandle,
        on_action: impl Fn(CapsuleAction) + Send + 'static,
    ) {
        if app.get_webview_window(LABEL).is_some() {
            return;
        }
        let last = Arc::clone(&self.last);
        let shown = Arc::clone(&self.shown);
        let page = format!("{PAGE}?{}", lock(&self.look).query());
        let built = tauri::WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App(page.into()))
            .title("Claude Manager")
            .inner_size(WINDOW.0, WINDOW.1)
            .visible(false)
            .focused(false)
            .focusable(false)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .resizable(false)
            .minimizable(false)
            .maximizable(false)
            .closable(false)
            .always_on_top(true)
            .visible_on_all_workspaces(true)
            .skip_taskbar(true)
            .disable_drag_drop_handler()
            .accept_first_mouse(true)
            .background_throttling(BackgroundThrottlingPolicy::Disabled)
            .on_navigation(move |url| match CapsuleAction::of(url) {
                Some(action) => {
                    on_action(action);
                    false
                }
                None => true,
            })
            .on_page_load(move |window, payload| {
                if payload.event() != PageLoadEvent::Finished {
                    return;
                }
                if let Some(json) = lock(&last).clone() {
                    deliver(&window, &json);
                }
                announce(&window, shown.is_on_screen.load(Ordering::SeqCst));
            })
            .build();
        if let Err(error) = built {
            tracing::warn!(%error, "could not make the voice capsule");
        }
    }

    /// The app's language or appearance changed: the page loads again with the new ones.
    pub(crate) fn set_look(&self, app: &AppHandle, look: Look) {
        if std::mem::replace(&mut *lock(&self.look), look) == look {
            return;
        }
        let Some(window) = app.get_webview_window(LABEL) else {
            return;
        };
        let reloaded = window
            .url()
            .and_then(|url| window.navigate(look.applied_to(&url)));
        if let Err(error) = reloaded {
            tracing::debug!(%error, "could not restyle the voice capsule");
        }
    }

    /// Voice input is off: the window goes.
    pub(crate) fn close(&self, app: &AppHandle) {
        self.shown.next();
        self.shown.is_on_screen.store(false, Ordering::SeqCst);
        if let Some(window) = app.get_webview_window(LABEL)
            && let Err(error) = window.destroy()
        {
            tracing::debug!(%error, "could not close the voice capsule");
        }
    }

    /// Gives the page `state`, now if it is loaded and again once it loads.
    pub(crate) fn push(&self, app: &AppHandle, state: &VoiceState) {
        let Ok(json) = serde_json::to_string(state) else {
            return;
        };
        *lock(&self.last) = Some(json.clone());
        lock(&self.session).clone_from(&state.session);
        if let Some(window) = app.get_webview_window(LABEL) {
            deliver(&window, &json);
        }
    }

    /// Shows the window for `size` without activating the app. A session's first show finds the
    /// screen with the focus off the main thread (Accessibility may wait on a busy app); later
    /// ones keep that screen.
    pub(crate) fn show(&self, app: &AppHandle, size: Size) {
        let Some(window) = app.get_webview_window(LABEL) else {
            return;
        };
        let generation = self.shown.next();
        let session = lock(&self.session).clone();
        let kept = lock(&self.shown.placement)
            .as_ref()
            .filter(|(placed_for, _)| *placed_for == session)
            .map(|(_, placed)| *placed);
        let app = app.clone();
        let shown = Arc::clone(&self.shown);
        let work = move || {
            let Some(placed) = kept.or_else(|| find_place(&app)) else {
                tracing::debug!("found no screen for the voice capsule");
                return;
            };
            *lock(&shown.placement) = Some((session, placed));
            appear(&app, window, &shown, generation, placed, size);
        };
        if kept.is_some() {
            work();
        } else if let Err(error) = std::thread::Builder::new()
            .name("voice-capsule-place".into())
            .spawn(work)
        {
            tracing::warn!(%error, "could not place the voice capsule");
        }
    }

    pub(crate) fn hide(&self, app: &AppHandle) {
        self.shown.next();
        let Some(window) = app.get_webview_window(LABEL) else {
            return;
        };
        if self.shown.is_on_screen.swap(false, Ordering::SeqCst) {
            announce(&window, false);
        }
        if window.is_visible().unwrap_or(true)
            && let Err(error) = window.hide()
        {
            tracing::debug!(%error, "could not hide the voice capsule");
        }
    }
}

fn deliver(window: &WebviewWindow, json: &str) {
    // JSON is a JavaScript expression; serde_json escapes every quote and backslash.
    let script = format!(
        "window.__cmVoiceState = {json}; window.dispatchEvent(new CustomEvent('cm-voice-state', {{ detail: window.__cmVoiceState }}));"
    );
    if let Err(error) = window.eval(script) {
        tracing::debug!(%error, "could not update the voice capsule");
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_two_action_addresses_are_actions() {
        let action = |text: &str| CapsuleAction::of(&Url::parse(text).unwrap());
        assert_eq!(
            action("https://voice-capsule.invalid/copy"),
            Some(CapsuleAction::Copy)
        );
        assert_eq!(
            action("https://voice-capsule.invalid/dismiss"),
            Some(CapsuleAction::Dismiss)
        );
        for other in [
            "https://voice-capsule.invalid/",
            "https://voice-capsule.invalid/copy/more",
            "http://voice-capsule.invalid/copy",
            "https://voice-capsule.invalid.example.com/copy",
            "https://example.com/copy",
            "tauri://localhost/capsule.html",
        ] {
            assert_eq!(action(other), None, "{other}");
        }
    }

    #[test]
    fn the_capsule_label_is_no_other_windows() {
        assert!(is_capsule(LABEL));
        assert!(!is_capsule(crate::window::MAIN));
        assert!(!crate::desktop::is_desktop_window(LABEL));
        assert!(!crate::navigation::is_app_window(LABEL));
    }
}
