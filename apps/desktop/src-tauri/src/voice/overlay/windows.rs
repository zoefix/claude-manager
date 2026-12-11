//! Windows: showing the capsule on top without activating it. tao makes a window that may not
//! take the focus `WS_EX_NOACTIVATE`, but Tauri's `show` still activates it.
#![allow(unsafe_code)]

use tauri::WebviewWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    HWND_TOPMOST, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
    ShowWindow,
};

/// On the main thread.
pub(super) fn show_without_activating(window: &WebviewWindow) {
    let Ok(handle) = window.hwnd() else {
        return;
    };
    // SAFETY: this window's handle, alive while `window` is; neither call activates it.
    unsafe {
        ShowWindow(handle.0, SW_SHOWNOACTIVATE);
        SetWindowPos(
            handle.0,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}
