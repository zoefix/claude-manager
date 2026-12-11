//! Putting the capsule on screen: which screen, where on it, showing it without activating the
//! app, telling the page, and letting clicks through all but the failure card.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::{AppHandle, WebviewWindow};

use super::Size;
use super::place::{self, Placed, Rect, Screen};

/// How often the pointer is looked at while the failure card is up.
const POINTER_POLL: Duration = Duration::from_millis(33);

#[cfg(target_os = "macos")]
use super::mac as platform;
#[cfg(windows)]
use super::windows as platform;

/// Elsewhere the capsule goes to the first screen.
#[cfg(not(any(target_os = "macos", windows)))]
mod platform {
    use super::place::Point;

    pub(super) fn focus_point() -> Option<Point> {
        None
    }

    pub(super) fn pointer() -> Option<Point> {
        None
    }
}

/// Which show or hide is the latest, where the window went for which session, and whether it
/// is on screen (the page draws only then).
#[derive(Default)]
pub(super) struct Shown {
    generation: AtomicU64,
    pub(super) placement: Mutex<Option<(Option<String>, Placed)>>,
    pub(super) is_on_screen: AtomicBool,
}

impl Shown {
    pub(super) fn next(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub(super) fn is_current(&self, generation: u64) -> bool {
        self.generation.load(Ordering::SeqCst) == generation
    }
}

/// Tells the page whether its window is on screen.
pub(super) fn announce(window: &WebviewWindow, is_on_screen: bool) {
    let script = format!(
        "window.__cmCapsuleShown = {is_on_screen}; window.dispatchEvent(new CustomEvent('cm-capsule-shown', {{ detail: {is_on_screen} }}));"
    );
    if let Err(error) = window.eval(script) {
        tracing::debug!(%error, "could not tell the voice capsule it shows");
    }
}

/// The screen with the frontmost app's focused window, else the one with the pointer, and the
/// window at the bottom centre of it. Blocks for as long as Accessibility may wait.
pub(super) fn find_place(app: &AppHandle) -> Option<Placed> {
    let anchor = platform::focus_point().or_else(platform::pointer);
    let screens = screens(app);
    anchor
        .and_then(|point| place::pick(&screens, point))
        .or_else(|| screens.first())
        .map(place::bottom_centre)
}

/// The displays in global coordinates.
fn screens(app: &AppHandle) -> Vec<Screen> {
    let monitors = match app.available_monitors() {
        Ok(monitors) => monitors,
        Err(error) => {
            tracing::debug!(%error, "could not list the screens");
            return Vec::new();
        }
    };
    monitors
        .iter()
        .map(|monitor| {
            let rect = |x: i32, y: i32, width: u32, height: u32| Rect {
                x: f64::from(x),
                y: f64::from(y),
                width: f64::from(width),
                height: f64::from(height),
            };
            let (position, size, area) = (monitor.position(), monitor.size(), monitor.work_area());
            place::screen(
                rect(position.x, position.y, size.width, size.height),
                rect(
                    area.position.x,
                    area.position.y,
                    area.size.width,
                    area.size.height,
                ),
                monitor.scale_factor(),
                cfg!(target_os = "macos"),
            )
        })
        .collect()
}

/// On the main thread, unless a newer show or a hide came first: the window goes to `placed`,
/// in front without activating the app, and takes clicks as `size` says.
pub(super) fn appear(
    app: &AppHandle,
    window: WebviewWindow,
    shown: &Arc<Shown>,
    generation: u64,
    placed: Placed,
    size: Size,
) {
    let shown = Arc::clone(shown);
    let scheduled = app.run_on_main_thread(move || {
        if !shown.is_current(generation) {
            return;
        }
        if let Err(error) = window.set_ignore_cursor_events(true) {
            tracing::debug!(%error, "could not let clicks through the capsule");
        }
        #[cfg(any(target_os = "macos", windows))]
        platform::show_at(&window, placed.frame);
        if !shown.is_on_screen.swap(true, Ordering::SeqCst) {
            announce(&window, true);
        }
        // After the window lets clicks through, so the pointer's first answer is the last word.
        if size == Size::Card {
            follow_pointer(window, shown, generation, placed.card());
        }
    });
    if let Err(error) = scheduled {
        tracing::warn!(%error, "could not show the voice capsule");
    }
}

/// While the card is up, the window takes clicks only with the pointer over the card, so its
/// see-through margin never blocks the app beneath.
fn follow_pointer(window: WebviewWindow, shown: Arc<Shown>, generation: u64, card: Rect) {
    tauri::async_runtime::spawn(async move {
        let mut tick = tokio::time::interval(POINTER_POLL);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut takes_clicks = false;
        while shown.is_current(generation) {
            tick.tick().await;
            let is_over = platform::pointer().is_some_and(|pointer| card.contains(pointer));
            if is_over != takes_clicks && shown.is_current(generation) {
                takes_clicks = is_over;
                if let Err(error) = window.set_ignore_cursor_events(!is_over) {
                    tracing::debug!(%error, "could not change whether the capsule takes clicks");
                }
            }
        }
    });
}
