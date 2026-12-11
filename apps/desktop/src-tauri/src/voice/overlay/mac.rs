//! macOS: ordering the capsule in front without activating the app. tao's `show` calls
//! `makeKeyAndOrderFront:`, which orders an inactive app's window behind the active app's.
#![allow(unsafe_code)]

use objc2_app_kit::{NSStatusWindowLevel, NSWindow, NSWindowCollectionBehavior};
use tauri::WebviewWindow;

/// On the main thread.
pub(super) fn show_without_activating(window: &WebviewWindow) {
    let Ok(pointer) = window.ns_window() else {
        return;
    };
    // SAFETY: tao's NSWindow for this window, alive while `window` is; on the main thread.
    let ns_window: &NSWindow = unsafe { &*pointer.cast::<NSWindow>() };
    ns_window.setLevel(NSStatusWindowLevel);
    // Over full-screen apps and on every Space, outside ⌘` cycling.
    ns_window.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
    ns_window.setHidesOnDeactivate(false);
    ns_window.orderFrontRegardless();
}
