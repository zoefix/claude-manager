//! macOS: the app in front, bringing it back, and Cmd+V. The pasteboard is `pasteboard`'s,
//! the key for Cmd+V `layout`'s.
#![allow(unsafe_code)]

mod layout;
mod pasteboard;

use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use objc2_app_kit::{
    NSApplicationActivationOptions, NSPasteboard, NSRunningApplication, NSWorkspace,
};
use objc2_application_services::{AXError, AXUIElement};
use objc2_core_foundation::{CFBoolean, CFRetained, CFString, CFType};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
};
use tauri::AppHandle;

use super::{BRING_BACK_WAIT, RESTORE_AFTER, Refusal, Restore, restore};
use crate::voice::hotkey::POSTED_MARK;
use crate::voice::permissions;

const POLL: Duration = Duration::from_millis(20);
/// An app that does not answer would hold each Accessibility call for six seconds.
const AX_TIMEOUT_SECONDS: f32 = 0.25;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    /// A password field (or anything else) asked for Secure Event Input: posted keys and
    /// event taps see nothing.
    fn IsSecureEventInputEnabled() -> u8;
}

/// The app in front when the recording started, and its focused window when Accessibility
/// lets us ask.
#[derive(Debug)]
pub(crate) struct AppTarget {
    pid: i32,
    window: Option<Window>,
}

impl AppTarget {
    pub(crate) fn pid(&self) -> i32 {
        self.pid
    }

    /// Claude Manager itself, though not its main window: a paste would land in this app.
    pub(crate) fn is_own(&self) -> bool {
        u32::try_from(self.pid).is_ok_and(|pid| pid == std::process::id())
    }
}

#[derive(Debug)]
struct Window(CFRetained<AXUIElement>);

// SAFETY: an AXUIElement only names another process's interface object; the Accessibility API
// takes it on any thread, and this one is used by one thread at a time.
unsafe impl Send for Window {}

/// `None` when no app is in front.
pub(crate) fn frontmost() -> Option<AppTarget> {
    let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
    let pid = app.processIdentifier();
    let window = permissions::is_accessibility_trusted()
        .then(|| focused_window(pid))
        .flatten();
    Some(AppTarget { pid, window })
}

/// Pastes `text` into `target`. Blocks; once `abandoned` is set (the session gave up waiting)
/// it neither writes the pasteboard nor posts Cmd+V any more.
pub(crate) fn paste(
    app: &AppHandle,
    target: &AppTarget,
    text: &str,
    restores: bool,
    abandoned: &AtomicBool,
) -> Result<(), Refusal> {
    if !permissions::is_accessibility_trusted() {
        return Err(Refusal::NoAccessibility);
    }
    bring_back(target)?;
    if is_secure_input() {
        return Err(Refusal::SecureInput);
    }
    let key = layout::paste_key(app);
    let board = NSPasteboard::generalPasteboard();
    // Not put back unless it could be copied whole.
    let saved = if restores {
        pasteboard::save(&board, abandoned)
    } else {
        None
    };
    if abandoned.load(Ordering::SeqCst) {
        return Err(Refusal::Failed);
    }
    let written = pasteboard::write_transient(&board, text);
    if abandoned.load(Ordering::SeqCst) || post_paste(key).is_none() {
        if let Some(saved) = &saved {
            pasteboard::put_back(&board, saved);
        }
        return Err(Refusal::Failed);
    }
    thread::sleep(RESTORE_AFTER);
    let Some(saved) = saved else {
        return Ok(());
    };
    match restore(true, written as i64, board.changeCount() as i64) {
        Restore::Put => pasteboard::put_back(&board, &saved),
        Restore::Keep => {}
        Restore::Leave => tracing::debug!("the clipboard changed after the paste; left as is"),
    }
    Ok(())
}

/// After a click on the capsule's card made Claude Manager the active app: back to `pid`.
pub(crate) fn give_focus_back(pid: i32) {
    if frontmost_pid() == Some(pid) {
        return;
    }
    if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) {
        app.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows);
    }
}

/// Makes `target` the app in front again, if something else came forward.
fn bring_back(target: &AppTarget) -> Result<(), Refusal> {
    if frontmost_pid() == Some(target.pid) {
        return Ok(());
    }
    let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(target.pid)
    else {
        return Err(Refusal::Gone);
    };
    if app.isTerminated() {
        return Err(Refusal::Gone);
    }
    app.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows);
    // Activation is cooperative since macOS 14 and may be declined; Accessibility asks the
    // app itself to come forward.
    let element = application(target.pid);
    let frontmost = CFString::from_static_str("AXFrontmost");
    // SAFETY: a live element, an attribute name and a CFBoolean.
    let _ = unsafe { element.set_attribute_value(&frontmost, CFBoolean::new(true)) };
    if let Some(window) = &target.window {
        let raise = CFString::from_static_str("AXRaise");
        // SAFETY: a window element from this app, and a standard action name.
        let _ = unsafe { window.0.perform_action(&raise) };
    }
    let deadline = Instant::now() + BRING_BACK_WAIT;
    while Instant::now() < deadline {
        if frontmost_pid() == Some(target.pid) {
            return Ok(());
        }
        thread::sleep(POLL);
    }
    Err(Refusal::Gone)
}

fn frontmost_pid() -> Option<i32> {
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .map(|app| app.processIdentifier())
}

fn application(pid: i32) -> CFRetained<AXUIElement> {
    // SAFETY: makes an element for a process id; a stale id gives an element that errs.
    let element = unsafe { AXUIElement::new_application(pid) };
    // SAFETY: a live element and a positive timeout.
    let _ = unsafe { element.set_messaging_timeout(AX_TIMEOUT_SECONDS) };
    element
}

fn focused_window(pid: i32) -> Option<Window> {
    let attribute = CFString::from_static_str("AXFocusedWindow");
    let mut value: *const CFType = std::ptr::null();
    // SAFETY: `value` is a valid out pointer; on success it holds a +1 reference we own.
    let error =
        unsafe { application(pid).copy_attribute_value(&attribute, NonNull::from(&mut value)) };
    if error != AXError::Success {
        return None;
    }
    let value = NonNull::new(value.cast_mut())?;
    // SAFETY: the copied value is retained for us, released by CFRetained.
    let value = unsafe { CFRetained::from_raw(value) };
    let window = value.downcast::<AXUIElement>().ok()?;
    // SAFETY: a live element and a positive timeout; AXRaise on it later waits no longer.
    let _ = unsafe { window.set_messaging_timeout(AX_TIMEOUT_SECONDS) };
    Some(Window(window))
}

fn is_secure_input() -> bool {
    // SAFETY: takes nothing, reads the session's state.
    unsafe { IsSecureEventInputEnabled() != 0 }
}

/// Cmd+V on `key`, marked so the hotkey's own tap lets it pass.
fn post_paste(key: u16) -> Option<()> {
    let source = CGEventSource::new(CGEventSourceStateID::CombinedSessionState)?;
    for is_down in [true, false] {
        let event = CGEvent::new_keyboard_event(Some(&source), key, is_down)?;
        CGEvent::set_flags(Some(&event), CGEventFlags::MaskCommand);
        CGEvent::set_integer_value_field(
            Some(&event),
            CGEventField::EventSourceUserData,
            POSTED_MARK,
        );
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event));
    }
    Some(())
}
