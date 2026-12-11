//! The capsule: a small floating window at the bottom of the screen with the pointer, showing
//! a recording to the app the person dictates into. It never takes the focus and holds no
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
//!
//! macOS asks the system to bring the app forward whenever it creates a webview window (wry),
//! so the window is made once, hidden, when voice input turns on, not when a recording starts
//! in another app.

mod look;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod windows;

use std::sync::{Arc, Mutex, PoisonError};

use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, Url, WebviewUrl, WebviewWindow};

pub(crate) use self::look::Look;
use super::state::VoiceState;

pub(crate) const LABEL: &str = "voice-capsule";
const PAGE: &str = "capsule.html";
const ACTION_HOST: &str = "voice-capsule.invalid";
/// Logical pixels.
const COMPACT: (f64, f64) = (360.0, 64.0);
const CARD: (f64, f64) = (420.0, 220.0);
/// Logical pixels between the capsule and the bottom of the work area.
const BOTTOM_MARGIN: f64 = 72.0;

pub(crate) fn is_capsule(label: &str) -> bool {
    label == LABEL
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Size {
    /// Recording to done: the pointer passes through it.
    Compact,
    /// A failure with the text to copy: it takes clicks.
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
        let page = format!("{PAGE}?{}", lock(&self.look).query());
        let built = tauri::WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App(page.into()))
            .title("Claude Manager")
            .inner_size(COMPACT.0, COMPACT.1)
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
                if payload.event() == PageLoadEvent::Finished
                    && let Some(json) = lock(&last).clone()
                {
                    deliver(&window, &json);
                }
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
        if let Some(window) = app.get_webview_window(LABEL) {
            deliver(&window, &json);
        }
    }

    /// Shows the window at `size` under the pointer, without activating the app.
    pub(crate) fn show(&self, app: &AppHandle, size: Size) {
        let Some(window) = app.get_webview_window(LABEL) else {
            return;
        };
        place(app, &window, size);
        if let Err(error) = window.set_ignore_cursor_events(size == Size::Compact) {
            tracing::debug!(%error, "could not set whether the capsule takes clicks");
        }
        let shown = window.clone();
        let scheduled = app.run_on_main_thread(move || {
            #[cfg(target_os = "macos")]
            mac::show_without_activating(&shown);
            #[cfg(windows)]
            windows::show_without_activating(&shown);
            #[cfg(not(any(target_os = "macos", windows)))]
            let _ = shown;
        });
        if let Err(error) = scheduled {
            tracing::warn!(%error, "could not show the voice capsule");
        }
    }

    pub(crate) fn hide(&self, app: &AppHandle) {
        if let Some(window) = app.get_webview_window(LABEL)
            && window.is_visible().unwrap_or(true)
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

/// Bottom centre of the work area of the screen with the pointer.
fn place(app: &AppHandle, window: &WebviewWindow, size: Size) {
    let monitor = app
        .cursor_position()
        .ok()
        .and_then(|pointer| app.monitor_from_point(pointer.x, pointer.y).ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten());
    let Some(monitor) = monitor else {
        return;
    };
    let (width, height) = match size {
        Size::Compact => COMPACT,
        Size::Card => CARD,
    };
    let scale = monitor.scale_factor();
    let area = monitor.work_area();
    let (position, physical) = bottom_centre(
        (area.position.x, area.position.y),
        (area.size.width, area.size.height),
        (width, height),
        scale,
    );
    // Position first: on a screen of another scale, the size is then taken at that scale.
    let placed = window
        .set_position(PhysicalPosition::new(position.0, position.1))
        .and_then(|()| window.set_size(PhysicalSize::new(physical.0, physical.1)));
    if let Err(error) = placed {
        tracing::debug!(%error, "could not place the voice capsule");
    }
}

/// The window's position and physical size, for a logical size at the bottom centre of a
/// work area given in physical pixels.
fn bottom_centre(
    origin: (i32, i32),
    area: (u32, u32),
    logical: (f64, f64),
    scale: f64,
) -> ((i32, i32), (u32, u32)) {
    let width = (logical.0 * scale).round().min(f64::from(area.0)) as u32;
    let height = (logical.1 * scale).round().min(f64::from(area.1)) as u32;
    let margin = (BOTTOM_MARGIN * scale).round() as i64;
    let x = i64::from(origin.0) + (i64::from(area.0) - i64::from(width)) / 2;
    let bottom = i64::from(origin.1) + i64::from(area.1) - i64::from(height) - margin;
    let y = bottom.max(i64::from(origin.1));
    let clamp = |value: i64| value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    ((clamp(x), clamp(y)), (width, height))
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
    fn sits_at_the_bottom_centre_of_the_work_area() {
        // A 1440×900 point display at 2×, with a 25 point menu bar.
        let (position, size) = bottom_centre((0, 50), (2880, 1750), COMPACT, 2.0);
        assert_eq!(size, (720, 128));
        assert_eq!(position, ((2880 - 720) / 2, 50 + 1750 - 128 - 144));
        // A second display to the left, at 1×.
        let (position, size) = bottom_centre((-1920, 0), (1920, 1040), CARD, 1.0);
        assert_eq!(size, (420, 220));
        assert_eq!(position, (-1920 + 750, 1040 - 220 - 72));
    }

    #[test]
    fn never_leaves_a_tiny_work_area() {
        let (position, size) = bottom_centre((100, 100), (300, 80), CARD, 1.0);
        assert_eq!(size, (300, 80));
        assert_eq!(position, (100, 100));
    }

    #[test]
    fn the_capsule_label_is_no_other_windows() {
        assert!(is_capsule(LABEL));
        assert!(!is_capsule(crate::window::MAIN));
        assert!(!crate::desktop::is_desktop_window(LABEL));
        assert!(!crate::navigation::is_app_window(LABEL));
    }
}
