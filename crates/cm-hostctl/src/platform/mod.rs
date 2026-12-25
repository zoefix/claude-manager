//! The desktop behind the tools: one implementation per platform, all behind [`Desktop`].

#[cfg(any(target_os = "macos", windows))]
mod element_cache;
mod executor;
mod keys;
#[cfg(not(windows))]
mod stub;
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
mod types;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", windows)))]
mod unsupported;
#[cfg(windows)]
mod windows;

use std::sync::mpsc;

#[cfg(any(target_os = "macos", windows))]
pub(crate) use element_cache::{CAPACITY as ELEMENT_CAPACITY, ElementCache};
pub(crate) use executor::{DesktopGone, DesktopHandle, run_desktop};
pub(crate) use keys::parse_key_combo;
pub(crate) use types::*;
#[cfg(windows)]
pub(crate) use windows::lower_priority;

/// Everything the tools need from the operating system.
///
/// Calls arrive one at a time on the process's main thread (AppKit wants it on macOS), so an
/// implementation may keep native handles and per-thread state such as a COM apartment. A call
/// may block; the async side never waits on the main thread.
pub(crate) trait Desktop {
    fn system(&mut self) -> SystemInfo;
    fn permissions(&mut self) -> Permissions;
    /// Whether the screen can be seen and controlled right now; the error says why not.
    fn ensure_screen(&mut self) -> Result<(), PlatformError>;
    fn displays(&mut self) -> Result<Vec<Display>, PlatformError>;
    /// Normal application windows, front to back.
    fn windows(&mut self) -> Result<Vec<WindowInfo>, PlatformError>;
    /// Running applications that have a user interface.
    fn apps(&mut self) -> Result<Vec<AppInfo>, PlatformError>;
    fn capture(&mut self, target: &CaptureTarget) -> Result<Frame, PlatformError>;
    fn cursor(&mut self) -> Result<Point, PlatformError>;
    /// The process whose window or element is topmost at `point`, so a click there reaches
    /// it; `None` where that can't be told.
    fn owner_at(&mut self, point: Point) -> Result<Option<u32>, PlatformError>;
    fn ui_tree(
        &mut self,
        target: &UiTarget,
        limits: TreeLimits,
    ) -> Result<Vec<UiNode>, PlatformError>;
    fn ui_find(
        &mut self,
        target: &UiTarget,
        query: &UiQuery,
        limit: usize,
    ) -> Result<Vec<UiNode>, PlatformError>;
    fn ui_act(&mut self, element: ElementRef, action: &UiAction) -> Result<(), PlatformError>;
    fn pointer(&mut self, action: &PointerAction) -> Result<(), PlatformError>;
    /// Unicode text, independent of the keyboard layout and input method.
    fn type_text(&mut self, text: &str) -> Result<(), PlatformError>;
    fn press_keys(&mut self, combo: &KeyCombo, repeat: u32) -> Result<(), PlatformError>;
    fn clipboard_text(&mut self) -> Result<Option<String>, PlatformError>;
    fn set_clipboard_text(&mut self, text: &str) -> Result<(), PlatformError>;
    /// Starts an application outside this process's group or job, so it outlives the
    /// connection, and returns its process id.
    fn launch(&mut self, request: &LaunchRequest) -> Result<u32, PlatformError>;
    fn activate(&mut self, target: &AppTarget) -> Result<(), PlatformError>;
    fn quit(&mut self, target: &AppTarget, force: bool) -> Result<(), PlatformError>;
}

/// What `cm-hostctl check` reports. It never starts a desktop: on macOS that registers with
/// the window server, which aborts a process the window server turns away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CheckAnswer {
    /// This process outlived the login at the screen it started in; see
    /// [`PlatformError::GuiSessionLost`].
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    GuiSessionLost,
    Active(Permissions),
}

pub(crate) fn check() -> CheckAnswer {
    #[cfg(target_os = "macos")]
    return macos::check();
    #[cfg(not(target_os = "macos"))]
    CheckAnswer::Active(Permissions::default())
}

/// The desktop of this computer.
pub(crate) fn native() -> Box<dyn Desktop> {
    #[cfg(target_os = "macos")]
    return macos::desktop();
    #[cfg(windows)]
    return Box::new(windows::WindowsDesktop::new());
    #[cfg(not(any(target_os = "macos", windows)))]
    return Box::new(unsupported::Unsupported::new());
}

/// What the guard shows while accounts control this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GuardView {
    /// Menu bar or tray tooltip, e.g. "Claude is controlling this computer (Test1)".
    pub(crate) status: String,
    pub(crate) stop_label: String,
}

/// Runs the guard on the main thread: a menu bar item (macOS) or tray icon (Windows) showing
/// the latest [`GuardView`], with a "stop all" item, and the global stop shortcut
/// (Ctrl+Option+Cmd+. on macOS, Ctrl+Alt+Shift+. on Windows). Both call `stop`. Returns once
/// `views` is disconnected, removing the icon and the shortcut.
pub(crate) fn run_guard(
    views: mpsc::Receiver<GuardView>,
    stop: Box<dyn Fn() + Send>,
) -> Result<(), PlatformError> {
    #[cfg(target_os = "macos")]
    return macos::run_guard(views, stop);
    #[cfg(windows)]
    return windows::run_guard(views, stop);
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        drop((views, stop));
        Err(PlatformError::Unsupported("the guard"))
    }
}
