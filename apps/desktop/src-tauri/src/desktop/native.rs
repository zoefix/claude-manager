//! The native window of each Linux toplevel, made to look like the app on this system.
//! macOS: a hidden title bar whose traffic lights sit in a strip of [`TOP_INSET`] above Linux's
//! window, which the page draws as a drag region (Linux hides its own window buttons).
//! Windows: no frame, a shadow and resizable edges, Linux's own buttons.
//!
//! Sizes here are Linux's, in logical pixels; only this module adds or takes off the strip.

mod appearance;
mod geometry;
#[cfg(windows)]
mod show;
pub(super) mod taskbar;

use std::path::PathBuf;

use cm_desktop_wire::{
    Edge, MAX_BUFFER_SIDE, MAX_SCALE, MAX_TRANSFER_FILES, SCALE_DENOMINATOR, WindowAction,
    WindowId, whole_scale,
};
use cm_model::DesktopApp;
#[cfg(target_os = "macos")]
use tauri::TitleBarStyle;
use tauri::window::Color;
use tauri::{
    DragDropEvent, LogicalSize, Monitor, Theme, UserAttentionType, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};
use tauri_runtime::ResizeDirection;
use tokio::sync::mpsc;

pub(super) use self::appearance::system_theme;
use self::geometry::{area_of, centered, fit, window_limits};
use super::engine::{NativeState, Screen, Size};

/// The strip above Linux's window that holds the traffic lights, in logical pixels: the height
/// of a standard title bar, where macOS centres them on its own.
#[cfg(target_os = "macos")]
pub(super) const TOP_INSET: u32 = 28;
#[cfg(not(target_os = "macos"))]
pub(super) const TOP_INSET: u32 = 0;
/// What shows before the page draws, as the app's own background in each appearance.
const LIGHT_BACKGROUND: Color = Color(0xfa, 0xf9, 0xf5, 0xff);
const DARK_BACKGROUND: Color = Color(0x26, 0x26, 0x24, 0xff);
/// Google Chrome's tab strip.
const BROWSER_LIGHT_BACKGROUND: Color = Color(0xde, 0xe1, 0xe6, 0xff);
const BROWSER_DARK_BACKGROUND: Color = Color(0x20, 0x21, 0x24, 0xff);
const PAGE: &str = "desktop.html";
/// Labels are this and a number; the capability `desktop` grants windows named so.
pub(super) const LABEL_PREFIX: &str = "desktop-";
/// The title until Linux names the window.
const FIRST_TITLE: &str = "Claude";
const BROWSER_FIRST_TITLE: &str = "Chrome";
/// The smallest side a window opens with, in logical pixels.
const MIN_SIDE: f64 = 200.0;
/// The screen assumed when none can be found: its scale factor and work area.
const FALLBACK_OUTPUT: (f64, (u32, u32)) = (1.0, (1280, 800));
/// Windows draws apps at its own exact scale, and Linux renders at it (`scale_120`); macOS
/// shows whole scales only.
const EXACT_SCALES: bool = cfg!(windows);

pub(super) struct NativeEvent {
    pub(super) toplevel: WindowId,
    /// Which native window of the toplevel: one the session no longer keeps says nothing.
    pub(super) generation: u64,
    pub(super) kind: NativeEventKind,
}

#[derive(Debug)]
pub(super) enum NativeEventKind {
    /// Files dragged over the window, with their position in physical pixels of its content.
    Drag(Drag),
    Resized,
    /// The scale changed, perhaps on another screen.
    Rescaled,
    Moved,
    Focused(bool),
    CloseRequested,
    Theme(Theme),
    Destroyed,
}

#[derive(Debug)]
pub(super) enum Drag {
    Enter { has_files: bool, at: (f64, f64) },
    Over { at: (f64, f64) },
    Drop { paths: Vec<PathBuf>, at: (f64, f64) },
    Leave,
}

/// What a new window needs before it shows (Windows: its taskbar group and icon). Runs on the
/// main thread.
pub(super) type BeforeShowing = Box<dyn FnOnce(&WebviewWindow) + Send>;

/// A window [`create`] opened.
pub(super) struct Made {
    pub(super) window: WebviewWindow,
    /// It has the focus already, perhaps taken before any of its events were heard.
    pub(super) is_focused: bool,
}

/// Opens the window of `toplevel` at `size` (Linux's, fitted to the screen of `near` or of the
/// main window) with the focus when `focus`, otherwise shown behind and asking for attention;
/// its events go to `events`. It closes only through [`destroy`]: a close request goes to
/// Linux instead.
#[allow(clippy::too_many_arguments)]
pub(super) fn create(
    app: &tauri::AppHandle,
    kind: DesktopApp,
    label: &str,
    (toplevel, generation): (WindowId, u64),
    (width, height): Size,
    near: Option<&WebviewWindow>,
    focus: bool,
    events: mpsc::UnboundedSender<NativeEvent>,
    before_showing: BeforeShowing,
) -> tauri::Result<Made> {
    let main = crate::window::main_window(app);
    let monitor = monitor_near(app, near.or(main.as_ref()));
    let (width, height) = fit(monitor.as_ref(), width, height.saturating_add(TOP_INSET));
    // The window follows the system (`theme(None)`), and so does Linux (`system_theme`).
    let theme = system_theme();
    let mut builder = WebviewWindowBuilder::new(app, label, WebviewUrl::App(PAGE.into()))
        .title(first_title(kind))
        .inner_size(width, height)
        // macOS: shown as it is made, since showing later would take the focus. Windows: shown
        // once it is in its own taskbar group, so it never flashes under Claude Manager's.
        .visible(cfg!(not(windows)))
        .focused(focus)
        .resizable(true)
        .theme(None)
        .background_color(background(kind, theme))
        // A press on an inactive window reaches Linux, so its top bar drags in one go.
        .accept_first_mouse(true);
    if let Some(monitor) = &monitor {
        let (x, y) = centered(monitor, width, height);
        builder = builder.position(x, y);
    }
    #[cfg(target_os = "macos")]
    let builder = builder
        .title_bar_style(TitleBarStyle::Overlay)
        .hidden_title(true)
        .allow_link_preview(false);
    #[cfg(windows)]
    let builder = builder.decorations(false).shadow(true);
    let window = builder.build()?;
    window.on_window_event(move |event| {
        let kind = match event {
            WindowEvent::DragDrop(drop) => NativeEventKind::Drag(match drop {
                DragDropEvent::Enter { paths, position } => Drag::Enter {
                    has_files: !paths.is_empty(),
                    at: (position.x, position.y),
                },
                DragDropEvent::Over { position } => Drag::Over {
                    at: (position.x, position.y),
                },
                DragDropEvent::Drop { paths, position } => Drag::Drop {
                    paths: paths.iter().take(MAX_TRANSFER_FILES + 1).cloned().collect(),
                    at: (position.x, position.y),
                },
                DragDropEvent::Leave => Drag::Leave,
                _ => return,
            }),
            WindowEvent::Resized(_) => NativeEventKind::Resized,
            WindowEvent::ScaleFactorChanged { .. } => NativeEventKind::Rescaled,
            WindowEvent::Moved(_) => NativeEventKind::Moved,
            WindowEvent::Focused(focused) => NativeEventKind::Focused(*focused),
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                NativeEventKind::CloseRequested
            }
            WindowEvent::ThemeChanged(theme) => NativeEventKind::Theme(*theme),
            WindowEvent::Destroyed => NativeEventKind::Destroyed,
            _ => return,
        };
        // The session is gone once nobody reads these.
        let _ = events.send(NativeEvent {
            toplevel,
            generation,
            kind,
        });
    });
    crate::browser_chrome::tame(&window);
    #[cfg(windows)]
    {
        keep_on_screen(&window);
        let target = window.clone();
        app.run_on_main_thread(move || {
            crate::system_menu::keep_keys_out(&target);
            before_showing(&target);
            if focus {
                let shown = target.show().and_then(|()| target.set_focus());
                if let Err(error) = shown {
                    tracing::debug!(%error, "could not show a desktop window");
                }
            } else {
                show::show_inactive(&target);
                ask_for_attention(&target);
            }
        })?;
    }
    #[cfg(not(windows))]
    {
        before_showing(&window);
        // Claude Manager's own Dock icon comes back for a desktop window in its process (no
        // helper app), even one shown without the keyboard.
        crate::dock::refresh(app);
        if focus {
            window.set_focus()?;
        } else {
            ask_for_attention(&window);
        }
    }
    let is_focused = is_focused_as_made(&window);
    Ok(Made { window, is_focused })
}

/// macOS shows a window as it makes it and, while this app is the active one, gives it the
/// focus there and then, before the listener [`create`] adds is in place on the main thread:
/// that focus event may reach nobody. The main thread answers this after adding the listener,
/// taking both in the order sent, so a focus taken before shows here and any change after
/// reaches the listener, which may hear that same focus too: the engine takes it as no change.
/// Windows shows the window only once the listener is there.
fn is_focused_as_made(window: &WebviewWindow) -> bool {
    cfg!(not(windows)) && crate::focus::has_focus(&window.as_ref().window())
}

/// The frame's invisible resize borders lie outside Linux's size: a window as wide or tall as
/// the work area shrinks by them and is centred again, so none of Claude sits off the screen.
#[cfg(windows)]
fn keep_on_screen(window: &WebviewWindow) {
    use tauri::{PhysicalPosition, PhysicalSize};
    let (Ok(Some(monitor)), Ok(outer), Ok(inner)) = (
        window.current_monitor(),
        window.outer_size(),
        window.inner_size(),
    ) else {
        return;
    };
    let area = monitor.work_area();
    if outer.width <= area.size.width && outer.height <= area.size.height {
        return;
    }
    let border = (
        outer.width.saturating_sub(inner.width),
        outer.height.saturating_sub(inner.height),
    );
    let width = inner.width.min(area.size.width.saturating_sub(border.0));
    let height = inner.height.min(area.size.height.saturating_sub(border.1));
    let offset = |origin: i32, side: u32, used: u32| {
        origin.saturating_add(i32::try_from(side.saturating_sub(used) / 2).unwrap_or(0))
    };
    let placed = window
        .set_size(PhysicalSize::new(width, height))
        .and_then(|()| {
            window.set_position(PhysicalPosition::new(
                offset(area.position.x, area.size.width, width + border.0),
                offset(area.position.y, area.size.height, height + border.1),
            ))
        });
    if let Err(error) = placed {
        tracing::debug!(%error, "could not keep a desktop window on the screen");
    }
}

/// A bounce in the Dock, a flash in the taskbar: nothing that takes the keyboard.
pub(super) fn ask_for_attention(window: &WebviewWindow) {
    if let Err(error) = window.request_user_attention(Some(UserAttentionType::Informational)) {
        tracing::debug!(%error, "could not ask for attention");
    }
}

pub(super) fn destroy(window: &WebviewWindow) {
    // The shell asks for a window's taskbar properties to go before the window does; both run
    // on the main thread, in this order.
    #[cfg(windows)]
    {
        let target = window.clone();
        if let Err(error) = window.run_on_main_thread(move || taskbar::clear(&target)) {
            tracing::debug!(%error, "could not clear a desktop window's taskbar group");
        }
    }
    if let Err(error) = window.destroy() {
        tracing::debug!(%error, "could not close a desktop window");
    }
}

/// The strip as it is now: full screen hides the traffic lights, and the strip goes with them.
fn inset(is_fullscreen: bool) -> u32 {
    if is_fullscreen { 0 } else { TOP_INSET }
}

/// The size and state of Linux's part of the window, in logical pixels; none while it is
/// minimized.
pub(super) fn read_state(window: &WebviewWindow) -> Option<NativeState> {
    if window.is_minimized().unwrap_or(false) {
        return None;
    }
    let scale = window.scale_factor().ok()?;
    let size = window.inner_size().ok()?.to_logical::<f64>(scale);
    let fullscreen = window.is_fullscreen().unwrap_or(false);
    let top_inset = inset(fullscreen);
    let side = |value: f64| (value.round() as u32).min(MAX_BUFFER_SIDE);
    let (width, height) = (
        side(size.width),
        side(size.height).saturating_sub(top_inset),
    );
    if width == 0 || height == 0 {
        return None;
    }
    Some(NativeState {
        width,
        height,
        activated: crate::focus::has_focus(&window.as_ref().window()),
        maximized: window.is_maximized().unwrap_or(false),
        fullscreen,
        top_inset,
    })
}

/// A position in the window's content, from physical to logical pixels.
pub(super) fn logical(window: &WebviewWindow, (x, y): (f64, f64)) -> Option<(f64, f64)> {
    let scale = window.scale_factor().ok().filter(|scale| *scale > 0.0)?;
    Some((x / scale, y / scale))
}

/// Neither maximized, full screen nor minimized: only then does a size or a limit from Linux
/// apply. On Windows, setting limits re-applies the size and takes the window out of those.
pub(super) fn is_normal(window: &WebviewWindow) -> bool {
    !(window.is_maximized().unwrap_or(false)
        || window.is_fullscreen().unwrap_or(false)
        || window.is_minimized().unwrap_or(false))
}

/// A size Linux chose, fitted to the window's screen.
pub(super) fn resize(window: &WebviewWindow, width: u32, height: u32) {
    let monitor = window.current_monitor().ok().flatten();
    let top_inset = inset(window.is_fullscreen().unwrap_or(false));
    let (width, height) = fit(monitor.as_ref(), width, height.saturating_add(top_inset));
    if let Err(error) = window.set_size(LogicalSize::new(width, height)) {
        tracing::debug!(%error, "could not resize a desktop window");
    }
}

pub(super) fn set_title(window: &WebviewWindow, title: &str) {
    if let Err(error) = window.set_title(title) {
        tracing::debug!(%error, "could not name a desktop window");
    }
}

/// Linux's limits, with the strip, a minimum no larger than the screen's work area and a
/// maximum no smaller than the minimum.
pub(super) fn set_limits(window: &WebviewWindow, min: Option<Size>, max: Option<Size>) {
    let monitor = window.current_monitor().ok().flatten();
    let (min, max) = window_limits(area_of(monitor.as_ref()), min, max);
    let size = |(width, height): (f64, f64)| LogicalSize::new(width, height);
    let applied = window
        .set_min_size(min.map(size))
        .and_then(|()| window.set_max_size(max.map(size)));
    if let Err(error) = applied {
        tracing::debug!(%error, "could not limit a desktop window's size");
    }
}

/// What Linux asked of the window's frame.
pub(super) fn act(window: &WebviewWindow, action: WindowAction) {
    let done = match action {
        WindowAction::Move => window.start_dragging(),
        // macOS resizes at the window's own edges and has no such call.
        WindowAction::Resize { edge } => window
            .as_ref()
            .window()
            .start_resize_dragging(direction(edge)),
        WindowAction::Minimize => window.minimize(),
        WindowAction::Maximize => window.maximize(),
        WindowAction::Unmaximize => window.unmaximize(),
        WindowAction::Fullscreen => window.set_fullscreen(true),
        WindowAction::Unfullscreen => window.set_fullscreen(false),
        // The engine sends it only when the window may take the focus.
        WindowAction::Activate => {
            bring_to_front(window);
            Ok(())
        }
    };
    if let Err(error) = done {
        tracing::debug!(%error, ?action, "a desktop window could not do what Linux asked");
    }
}

/// Brings the window up again, as opening the desktop app does.
pub(super) fn bring_to_front(window: &WebviewWindow) {
    let shown = window
        .unminimize()
        .and_then(|()| window.show())
        .and_then(|()| window.set_focus());
    if let Err(error) = shown {
        tracing::debug!(%error, "could not bring a desktop window to the front");
    }
}

pub(super) fn follow_theme(window: &WebviewWindow, kind: DesktopApp, theme: Theme) {
    if let Err(error) = window.set_background_color(Some(background(kind, theme))) {
        tracing::debug!(%error, "could not follow the appearance");
    }
}

/// The screen for `hello` and `output`: scale, logical work area.
pub(super) fn output_near(app: &tauri::AppHandle, window: Option<&WebviewWindow>) -> Screen {
    let main = crate::window::main_window(app);
    let (factor, area) =
        monitor_near(app, window.or(main.as_ref())).map_or(FALLBACK_OUTPUT, |monitor| {
            let area = monitor.work_area().size;
            (monitor.scale_factor(), (area.width, area.height))
        });
    screen_of(factor, area, EXACT_SCALES)
}

/// A screen of `factor` whose work area is `width` × `height` physical pixels.
fn screen_of(factor: f64, (width, height): (u32, u32), exact: bool) -> Screen {
    let side =
        |pixels: u32| ((f64::from(pixels) / factor).round() as u32).clamp(1, MAX_BUFFER_SIDE);
    let (scale, scale_120) = scales_of(factor, exact);
    Screen {
        scale,
        scale_120,
        width: side(width),
        height: side(height),
    }
}

/// The whole scale Linux is told, and with `exact` the exact one in 120ths it renders at
/// instead, the whole scale being the next one up from it.
fn scales_of(factor: f64, exact: bool) -> (u32, Option<u32>) {
    if exact {
        let scale_120 = scale_120_of(factor);
        (whole_scale(scale_120), Some(scale_120))
    } else {
        (scale_of(factor), None)
    }
}

/// Linux renders at whole scales; 125 % renders at 2 and is drawn smaller here.
fn scale_of(factor: f64) -> u32 {
    if factor.is_finite() {
        (factor.ceil() as u32).clamp(1, MAX_SCALE)
    } else {
        1
    }
}

/// `factor` in 120ths, to the nearest, within the scales Linux renders at.
fn scale_120_of(factor: f64) -> u32 {
    if factor.is_finite() {
        ((factor * f64::from(SCALE_DENOMINATOR)).round() as u32)
            .clamp(SCALE_DENOMINATOR, MAX_SCALE * SCALE_DENOMINATOR)
    } else {
        SCALE_DENOMINATOR
    }
}

fn monitor_near(app: &tauri::AppHandle, window: Option<&WebviewWindow>) -> Option<Monitor> {
    window
        .and_then(|window| window.current_monitor().ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten())
}

fn first_title(kind: DesktopApp) -> &'static str {
    match kind {
        DesktopApp::Claude => FIRST_TITLE,
        DesktopApp::Chrome => BROWSER_FIRST_TITLE,
    }
}

fn background(kind: DesktopApp, theme: Theme) -> Color {
    match (kind, theme) {
        (DesktopApp::Claude, Theme::Dark) => DARK_BACKGROUND,
        (DesktopApp::Claude, _) => LIGHT_BACKGROUND,
        (DesktopApp::Chrome, Theme::Dark) => BROWSER_DARK_BACKGROUND,
        (DesktopApp::Chrome, _) => BROWSER_LIGHT_BACKGROUND,
    }
}

fn direction(edge: Edge) -> ResizeDirection {
    match edge {
        Edge::Top => ResizeDirection::North,
        Edge::Bottom => ResizeDirection::South,
        Edge::Left => ResizeDirection::West,
        Edge::Right => ResizeDirection::East,
        Edge::TopLeft => ResizeDirection::NorthWest,
        Edge::TopRight => ResizeDirection::NorthEast,
        Edge::BottomLeft => ResizeDirection::SouthWest,
        Edge::BottomRight => ResizeDirection::SouthEast,
    }
}

pub(crate) fn is_desktop_window(label: &str) -> bool {
    label.starts_with(LABEL_PREFIX)
}

#[cfg(test)]
mod tests {
    use cm_desktop_wire::VERSION;

    use super::*;
    use crate::desktop::engine::{Effect, Engine};

    #[test]
    fn renders_fractional_scales_at_the_next_whole_one() {
        assert_eq!(scale_of(1.0), 1);
        assert_eq!(scale_of(1.25), 2);
        assert_eq!(scale_of(2.0), 2);
        assert_eq!(scale_of(9.0), MAX_SCALE);
        assert_eq!(scale_of(f64::NAN), 1);
    }

    #[test]
    fn tells_windows_scales_exactly_with_their_whole_scale() {
        for (factor, scale_120, scale) in [
            (1.0, 120, 1),
            (1.25, 150, 2),
            (1.5, 180, 2),
            (1.75, 210, 2),
            (2.0, 240, 2),
            (2.25, 270, 3),
            (5.0, 480, 4),
            (0.5, 120, 1),
            (f64::NAN, 120, 1),
            (f64::INFINITY, 120, 1),
        ] {
            assert_eq!(
                scales_of(factor, true),
                (scale, Some(scale_120)),
                "{factor}"
            );
        }
        assert_eq!(
            scale_120_of(1.0 + 1.0 / 240.0 + 1e-9),
            121,
            "to the nearest"
        );
    }

    #[test]
    fn tells_macos_whole_scales_only_as_before() {
        for factor in [1.0, 1.25, 1.5, 2.0, 3.0, 9.0, f64::NAN] {
            assert_eq!(
                scales_of(factor, false),
                (scale_of(factor), None),
                "{factor}"
            );
        }
        assert_eq!(
            screen_of(2.0, (2880, 1750), false),
            Screen {
                scale: 2,
                scale_120: None,
                width: 1440,
                height: 875
            }
        );
    }

    #[test]
    fn measures_the_work_area_at_the_exact_scale() {
        assert_eq!(
            screen_of(1.25, (2560, 1550), true),
            Screen {
                scale: 2,
                scale_120: Some(150),
                width: 2048,
                height: 1240
            }
        );
        let (factor, area) = FALLBACK_OUTPUT;
        assert_eq!(screen_of(factor, area, true).scale_120, Some(120));
        assert_eq!(screen_of(factor, area, false).scale_120, None);
    }

    /// What Linux hears from a Mac is what it heard before exact scales, to the byte.
    #[test]
    fn greets_linux_from_a_mac_as_before() {
        let mut engine = Engine::new();
        engine.hello(screen_of(2.0, (2880, 1750), false), false);
        let Some(Effect::Guest(hello)) = engine.take_effects().into_iter().next() else {
            panic!("no hello");
        };
        assert_eq!(
            serde_json::to_string(&hello).unwrap(),
            format!(
                r#"{{"type":"hello","version":{VERSION},"scale":2,"output_width":1440,"output_height":875,"dark":false,"frames_in_flight":2}}"#
            )
        );
    }

    #[test]
    fn labels_desktop_windows_apart_from_the_main_window() {
        assert!(is_desktop_window("desktop-3"));
        assert!(!is_desktop_window("main"));
        assert!(!is_desktop_window("desktop"));
    }
}
