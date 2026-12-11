//! macOS: where the focus is, and ordering the capsule in front without activating the app.
//! tao's `show` calls `makeKeyAndOrderFront:`, which orders an inactive app's window behind the
//! active app's, and its `set_position` converts physical pixels by the scale of the screen the
//! window is on now, not the one it goes to; the frame is set here in points instead.
//!
//! Coordinates are Quartz's: points from the main display's top left, y downwards, as the
//! Accessibility API, the window list and `CGEvent` give them.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::ptr::NonNull;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSStatusWindowLevel, NSWindow, NSWindowCollectionBehavior, NSWorkspace};
use objc2_application_services::{AXError, AXUIElement};
use objc2_core_foundation::{CFRetained, CFString, CFType, CGPoint, CGSize};
use objc2_core_graphics::CGEvent;
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSPoint, NSRect, NSSize, NSString};
use tauri::WebviewWindow;

use super::place::{Point, Rect};

/// An app that does not answer would hold each Accessibility call for six seconds.
const AX_TIMEOUT_SECONDS: f32 = 0.25;
/// `kAXValueCGPointType`, `kAXValueCGSizeType`.
const AX_POINT: u32 = 1;
const AX_SIZE: u32 = 2;
/// `kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements`.
const ON_SCREEN_WINDOWS: u32 = 1 | 1 << 4;
/// The normal window layer: not the menu bar, Dock, panels or overlays.
const NORMAL_LAYER: i64 = 0;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXValueGetValue(value: *const c_void, kind: u32, out: *mut c_void) -> u8;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    /// A `CFArrayRef` of window dictionaries, front to back, owned by the caller.
    fn CGWindowListCopyWindowInfo(option: u32, relative_to_window: u32) -> *mut c_void;
}

/// The centre of the frontmost app's focused window. `None` when the app has no focused window
/// (the desktop, say), so the pointer decides. Any thread; blocks on Accessibility for at most
/// about half a second.
pub(super) fn focus_point() -> Option<Point> {
    let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
    let pid = app.processIdentifier();
    match focused_window_frame(pid) {
        Ok(frame) => frame.map(|frame| frame.centre()),
        // Accessibility could not say (no permission, an app that does not answer it): the
        // window server still knows the app's frontmost window.
        Err(()) => front_window_frame(pid).map(|frame| frame.centre()),
    }
}

/// Where the pointer is. Any thread.
pub(super) fn pointer() -> Option<Point> {
    let event = CGEvent::new(None)?;
    let location = CGEvent::location(Some(&event));
    Some(Point {
        x: location.x,
        y: location.y,
    })
}

/// On the main thread: the window at `frame`, ordered in front of every app's windows without
/// activating this one.
pub(super) fn show_at(window: &WebviewWindow, frame: Rect) {
    let Ok(pointer) = window.ns_window() else {
        return;
    };
    // SAFETY: tao's NSWindow for this window, alive while `window` is; on the main thread.
    let ns_window: &NSWindow = unsafe { &*pointer.cast::<NSWindow>() };
    // Cocoa counts up from the bottom of the main display, the one at Quartz's origin.
    let main_height = main_display_height(window).unwrap_or(frame.y + frame.height);
    let cocoa = NSRect::new(
        NSPoint::new(frame.x, main_height - frame.y - frame.height),
        NSSize::new(frame.width, frame.height),
    );
    ns_window.setFrame_display(cocoa, false);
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

/// The height in points of the display at Quartz's origin.
fn main_display_height(window: &WebviewWindow) -> Option<f64> {
    let monitors = window.available_monitors().ok()?;
    monitors
        .iter()
        .find(|monitor| monitor.position().x == 0 && monitor.position().y == 0)
        .map(|monitor| f64::from(monitor.size().height) / monitor.scale_factor())
}

/// `Ok(None)`: the app answered that no window has its focus.
fn focused_window_frame(pid: i32) -> Result<Option<Rect>, ()> {
    // SAFETY: makes an element for a process id; a stale id gives an element that errs.
    let app = unsafe { AXUIElement::new_application(pid) };
    // SAFETY: a live element and a positive timeout.
    let _ = unsafe { app.set_messaging_timeout(AX_TIMEOUT_SECONDS) };
    let window = match copy_attribute(&app, "AXFocusedWindow") {
        Ok(value) => value.downcast::<AXUIElement>().map_err(|_| ())?,
        Err(AXError::NoValue) => return Ok(None),
        Err(_) => return Err(()),
    };
    // SAFETY: a live element and a positive timeout.
    let _ = unsafe { window.set_messaging_timeout(AX_TIMEOUT_SECONDS) };
    let mut origin = CGPoint { x: 0.0, y: 0.0 };
    let mut size = CGSize {
        width: 0.0,
        height: 0.0,
    };
    let position = copy_attribute(&window, "AXPosition").map_err(|_| ())?;
    let extent = copy_attribute(&window, "AXSize").map_err(|_| ())?;
    // SAFETY: AXPosition and AXSize are AXValues; each out pointer is the matching struct.
    let is_read = unsafe {
        AXValueGetValue(cf_pointer(&position), AX_POINT, (&raw mut origin).cast()) != 0
            && AXValueGetValue(cf_pointer(&extent), AX_SIZE, (&raw mut size).cast()) != 0
    };
    if !is_read || size.width < 1.0 || size.height < 1.0 {
        return Err(());
    }
    Ok(Some(Rect {
        x: origin.x,
        y: origin.y,
        width: size.width,
        height: size.height,
    }))
}

fn copy_attribute(
    element: &AXUIElement,
    name: &'static str,
) -> Result<CFRetained<CFType>, AXError> {
    let attribute = CFString::from_static_str(name);
    let mut value: *const CFType = std::ptr::null();
    // SAFETY: `value` is a valid out pointer; on success it holds a +1 reference we own.
    let error = unsafe { element.copy_attribute_value(&attribute, NonNull::from(&mut value)) };
    if error != AXError::Success {
        return Err(error);
    }
    let value = NonNull::new(value.cast_mut()).ok_or(AXError::NoValue)?;
    // SAFETY: the copied value is retained for us, released by CFRetained.
    Ok(unsafe { CFRetained::from_raw(value) })
}

fn cf_pointer(value: &CFType) -> *const c_void {
    std::ptr::from_ref(value).cast()
}

/// The frontmost normal window of `pid` on screen, as the window server lists them.
fn front_window_frame(pid: i32) -> Option<Rect> {
    // SAFETY: plain options and no relative window; the array returned is ours to release.
    let list = unsafe { CGWindowListCopyWindowInfo(ON_SCREEN_WINDOWS, 0) };
    // SAFETY: a CFArray of CFDictionaries is toll-free bridged to NSArray of NSDictionary, and
    // the +1 reference is handed to Retained.
    let windows: Retained<NSArray<NSDictionary<NSString, AnyObject>>> =
        unsafe { Retained::from_raw(list.cast())? };
    let number =
        |info: &NSDictionary<NSString, AnyObject>, key: &str| -> Option<Retained<NSNumber>> {
            info.objectForKey(&NSString::from_str(key))?
                .downcast::<NSNumber>()
                .ok()
        };
    windows.iter().find_map(|info| {
        let is_owned = number(&info, "kCGWindowOwnerPID")?.intValue() == pid;
        let is_normal = number(&info, "kCGWindowLayer")?.longLongValue() == NORMAL_LAYER;
        if !is_owned || !is_normal {
            return None;
        }
        let bounds = info
            .objectForKey(&NSString::from_str("kCGWindowBounds"))?
            .downcast::<NSDictionary>()
            .ok()?;
        let read = |key: &str| -> Option<f64> {
            bounds
                .objectForKey(&NSString::from_str(key))?
                .downcast::<NSNumber>()
                .ok()
                .map(|value| value.doubleValue())
        };
        let frame = Rect {
            x: read("X")?,
            y: read("Y")?,
            width: read("Width")?,
            height: read("Height")?,
        };
        (frame.width >= 1.0 && frame.height >= 1.0).then_some(frame)
    })
}
