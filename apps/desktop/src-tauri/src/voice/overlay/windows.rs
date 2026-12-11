//! Windows: where the focus is, and showing the capsule on top without activating it. tao makes
//! a window that may not take the focus `WS_EX_NOACTIVATE`, but Tauri's `show` still activates
//! it. Coordinates are physical pixels of the virtual screen (the app is per-monitor aware).
#![allow(unsafe_code)]

use tauri::WebviewWindow;
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromWindow,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetCursorPos, GetForegroundWindow, HWND_TOPMOST, IsIconic, SW_SHOWNOACTIVATE,
    SWP_NOACTIVATE, SWP_NOOWNERZORDER, SetWindowPos, ShowWindow,
};

use super::place::{Point, Rect};

/// The desktop's own windows: clicking the wallpaper makes them the foreground, and they span
/// every monitor, so they say nothing of which one has the focus.
const DESKTOP_CLASSES: [&str; 2] = ["Progman", "WorkerW"];

/// The centre of the monitor with the foreground window. `None` when the desktop or nothing has
/// the focus, so the pointer decides. Any thread; never waits on another app.
pub(super) fn focus_point() -> Option<Point> {
    // SAFETY: takes nothing; the handle may be null.
    let front = unsafe { GetForegroundWindow() };
    // SAFETY: IsIconic takes any window handle.
    if front.is_null() || unsafe { IsIconic(front) } != 0 || is_desktop(front) {
        return None;
    }
    // SAFETY: a window handle; a gone window gives a null monitor.
    let monitor = unsafe { MonitorFromWindow(front, MONITOR_DEFAULTTONULL) };
    if monitor.is_null() {
        return None;
    }
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        rcMonitor: empty_rect(),
        rcWork: empty_rect(),
        dwFlags: 0,
    };
    // SAFETY: a monitor handle and a MONITORINFO with its size set.
    if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
        return None;
    }
    let bounds = info.rcMonitor;
    let monitor = Rect {
        x: f64::from(bounds.left),
        y: f64::from(bounds.top),
        width: f64::from(bounds.right - bounds.left),
        height: f64::from(bounds.bottom - bounds.top),
    };
    Some(monitor.centre())
}

/// Where the pointer is. Any thread.
pub(super) fn pointer() -> Option<Point> {
    let mut point = POINT { x: 0, y: 0 };
    // SAFETY: a valid out pointer.
    if unsafe { GetCursorPos(&mut point) } == 0 {
        return None;
    }
    Some(Point {
        x: f64::from(point.x),
        y: f64::from(point.y),
    })
}

/// On the main thread: the window at `frame`, topmost, shown without activating it. Moving it
/// onto a monitor of another scale makes tao resize it for that scale, so the frame is set
/// again once it is there, and once more after showing in case the move waited for that.
pub(super) fn show_at(window: &WebviewWindow, frame: Rect) {
    let Ok(handle) = window.hwnd() else {
        return;
    };
    let hwnd = handle.0;
    let place = || {
        // SAFETY: this window's handle, alive while `window` is; nothing here activates it.
        unsafe {
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                frame.x as i32,
                frame.y as i32,
                frame.width as i32,
                frame.height as i32,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            );
        }
    };
    place();
    place();
    // SAFETY: as above.
    unsafe {
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    place();
}

fn is_desktop(window: HWND) -> bool {
    let mut name = [0u16; 32];
    // SAFETY: a buffer and its length in characters.
    let length = unsafe { GetClassNameW(window, name.as_mut_ptr(), name.len() as i32) };
    let Ok(length) = usize::try_from(length) else {
        return false;
    };
    let class = String::from_utf16_lossy(&name[..length.min(name.len())]);
    DESKTOP_CLASSES.contains(&class.as_str())
}

fn empty_rect() -> RECT {
    RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    }
}
