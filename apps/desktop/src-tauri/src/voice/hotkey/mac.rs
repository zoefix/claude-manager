//! macOS: an active event tap at the session level, on a thread with its own run loop. It
//! needs Accessibility; without it nothing is created (and macOS is not asked), and the status
//! says so. When macOS disables the tap for being slow or for secure input, it is enabled
//! again and the trigger's state is read from the system, so a hold whose release went missing
//! still ends. Mouse buttons and the scroll wheel are heard too (never swallowed): with a
//! single modifier held they make a shortcut such as Command+click.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::thread::{self, JoinHandle};

use objc2_core_foundation::{
    CFMachPort, CFRetained, CFRunLoop, kCFRunLoopCommonModes, kCFRunLoopDefaultMode,
};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
    CGEventTapOptions, CGEventTapPlacement, CGEventTapProxy, CGEventType,
};

use super::interpreter::KeyEvent;
use super::keys::{self, Key, ModifierKind, Modifiers, Side, Trigger};
use super::{InstallError, Shared, Sink, lock, now_ms, posted};
use crate::voice::permissions;

/// How often the run loop looks at whether it should end, if a stop raced its start.
const RUN_SLICE_SECONDS: f64 = 0.5;

/// `NX_DEVICE*KEYMASK`: which side of a modifier is down, in the low bits of the flags.
const DEVICE_LEFT_CONTROL: u64 = 0x0000_0001;
const DEVICE_LEFT_SHIFT: u64 = 0x0000_0002;
const DEVICE_RIGHT_SHIFT: u64 = 0x0000_0004;
const DEVICE_LEFT_COMMAND: u64 = 0x0000_0008;
const DEVICE_RIGHT_COMMAND: u64 = 0x0000_0010;
const DEVICE_LEFT_OPTION: u64 = 0x0000_0020;
const DEVICE_RIGHT_OPTION: u64 = 0x0000_0040;
const DEVICE_RIGHT_CONTROL: u64 = 0x0000_2000;

/// The tap's thread; dropping this removes the tap and ends the thread.
pub(crate) struct Installed {
    run_loop: RunLoop,
    tap: Tap,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Installed {
    /// The tap still hears the keyboard: macOS has not disabled it for good, as it does when
    /// Accessibility is taken away.
    pub(crate) fn is_healthy(&self) -> bool {
        permissions::is_accessibility_trusted() && CGEvent::tap_is_enabled(&self.tap.0)
    }
}

struct RunLoop(CFRetained<CFRunLoop>);

// SAFETY: only `CFRunLoopStop` is called on it from another thread, which Core Foundation
// documents as safe.
unsafe impl Send for RunLoop {}

struct Tap(CFRetained<CFMachPort>);

// SAFETY: only `CGEventTapIsEnabled` is called on it from another thread, a read of the
// tap's state in the window server.
unsafe impl Send for Tap {}

impl Drop for Installed {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.run_loop.0.stop();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::warn!("the voice hotkey thread panicked");
        }
    }
}

struct Context {
    interpreter: Shared,
    sink: Sink,
    /// The tap, for enabling it again; set once it exists.
    tap: AtomicPtr<CFMachPort>,
}

pub(crate) fn install(interpreter: Shared, sink: Sink) -> Result<Installed, InstallError> {
    // Creating a tap without the permission would have macOS ask; asking is the person's call.
    if !permissions::is_accessibility_trusted() {
        return Err(InstallError::NeedsAccessibility);
    }
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = Arc::clone(&stop);
    let (ready, started) = std::sync::mpsc::channel::<Result<(RunLoop, Tap), String>>();
    let thread = thread::Builder::new()
        .name("voice-hotkey".into())
        .spawn(move || run(interpreter, sink, &stopping, &ready))
        .map_err(|error| InstallError::Failed(error.to_string()))?;
    match started.recv() {
        Ok(Ok((run_loop, tap))) => Ok(Installed {
            run_loop,
            tap,
            stop,
            thread: Some(thread),
        }),
        Ok(Err(detail)) => {
            let _ = thread.join();
            Err(InstallError::Failed(detail))
        }
        Err(_) => Err(InstallError::Failed("the hotkey thread ended".into())),
    }
}

fn run(
    interpreter: Shared,
    sink: Sink,
    stop: &AtomicBool,
    ready: &std::sync::mpsc::Sender<Result<(RunLoop, Tap), String>>,
) {
    let context = Box::into_raw(Box::new(Context {
        interpreter,
        sink,
        tap: AtomicPtr::new(ptr::null_mut()),
    }));
    let mask = [
        CGEventType::KeyDown,
        CGEventType::KeyUp,
        CGEventType::FlagsChanged,
        CGEventType::LeftMouseDown,
        CGEventType::RightMouseDown,
        CGEventType::OtherMouseDown,
        CGEventType::ScrollWheel,
    ]
    .iter()
    .fold(0u64, |mask, kind| mask | (1u64 << kind.0));
    // SAFETY: the callback matches the signature CGEventTapCallBack wants and never unwinds
    // into Core Graphics; `context` stays alive until the tap is invalidated below.
    let tap = unsafe {
        CGEvent::tap_create(
            CGEventTapLocation::SessionEventTap,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::Default,
            mask,
            Some(on_event),
            context.cast::<c_void>(),
        )
    };
    let Some(tap) = tap else {
        // SAFETY: the tap was never made, so nothing else holds `context`.
        drop(unsafe { Box::from_raw(context) });
        let _ = ready.send(Err("macOS refused the keyboard event tap".into()));
        return;
    };
    // SAFETY: `context` is live; the tap outlives every callback that reads this pointer.
    unsafe { &*context }
        .tap
        .store(CFRetained::as_ptr(&tap).as_ptr(), Ordering::SeqCst);
    let source = CFMachPort::new_run_loop_source(None, Some(&tap), 0);
    let Some(run_loop) = CFRunLoop::current() else {
        tap.invalidate();
        // SAFETY: invalidated, so no callback reads `context` any more.
        drop(unsafe { Box::from_raw(context) });
        let _ = ready.send(Err("no run loop for the event tap".into()));
        return;
    };
    // SAFETY: an extern static of Core Foundation.
    let common = unsafe { kCFRunLoopCommonModes };
    run_loop.add_source(source.as_deref(), common);
    CGEvent::tap_enable(&tap, true);
    let _ = ready.send(Ok((RunLoop(run_loop.clone()), Tap(tap.clone()))));
    // SAFETY: as above.
    let default_mode = unsafe { kCFRunLoopDefaultMode };
    while !stop.load(Ordering::SeqCst) {
        CFRunLoop::run_in_mode(default_mode, RUN_SLICE_SECONDS, false);
    }
    CGEvent::tap_enable(&tap, false);
    tap.invalidate();
    if let Some(source) = &source {
        source.invalidate();
    }
    // SAFETY: the tap is invalidated, so its callback can no longer run with `context`.
    drop(unsafe { Box::from_raw(context) });
}

/// Called by Core Graphics for every key and click of the session; must return fast.
unsafe extern "C-unwind" fn on_event(
    _proxy: CGEventTapProxy,
    kind: CGEventType,
    event: NonNull<CGEvent>,
    user_info: *mut c_void,
) -> *mut CGEvent {
    let pass = event.as_ptr();
    // SAFETY: `user_info` is the Context `run` keeps alive while the tap exists.
    let context = unsafe { &*user_info.cast::<Context>() };
    // SAFETY: Core Graphics hands a valid event for the duration of the call.
    let event_ref = unsafe { event.as_ref() };
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        handle(context, kind, event_ref)
    }));
    match outcome {
        Ok(true) => ptr::null_mut(),
        Ok(false) => pass,
        Err(_) => pass,
    }
}

/// Whether to swallow the event.
fn handle(context: &Context, kind: CGEventType, event: &CGEvent) -> bool {
    if kind == CGEventType::TapDisabledByTimeout || kind == CGEventType::TapDisabledByUserInput {
        let tap = context.tap.load(Ordering::SeqCst);
        if let Some(tap) = NonNull::new(tap) {
            // SAFETY: the tap stays alive while its callback runs.
            CGEvent::tap_enable(unsafe { tap.as_ref() }, true);
        }
        let action = {
            let mut interpreter = lock(&context.interpreter);
            let is_held = interpreter.trigger().is_some_and(is_held_now);
            interpreter.resync(is_held, now_ms())
        };
        if let Some(action) = action {
            (context.sink)(action);
        }
        return false;
    }
    if is_own_paste(kind, event) {
        return false;
    }
    if is_pointer(kind, event) {
        let action = lock(&context.interpreter).on_pointer(now_ms());
        if let Some(action) = action {
            (context.sink)(action);
        }
        return false;
    }
    let code = CGEvent::integer_value_field(Some(event), CGEventField::KeyboardEventKeycode);
    let Ok(code) = u16::try_from(code) else {
        return false;
    };
    let flags = CGEvent::flags(Some(event)).0;
    let key_event = match kind {
        CGEventType::KeyDown | CGEventType::KeyUp => KeyEvent {
            key: keys::mac::key(code),
            is_down: kind == CGEventType::KeyDown,
            is_repeat: CGEvent::integer_value_field(
                Some(event),
                CGEventField::KeyboardEventAutorepeat,
            ) != 0,
            modifiers: modifiers(flags),
        },
        CGEventType::FlagsChanged => flags_changed(code, flags),
        _ => return false,
    };
    let verdict = lock(&context.interpreter).on_key(key_event, now_ms());
    if let Some(action) = verdict.action {
        (context.sink)(action);
    }
    verdict.swallow
}

/// The paste this app posts, which carries no mark: made by this process, or the next key the
/// paste announced.
fn is_own_paste(kind: CGEventType, event: &CGEvent) -> bool {
    if kind != CGEventType::KeyDown && kind != CGEventType::KeyUp {
        return false;
    }
    let code = CGEvent::integer_value_field(Some(event), CGEventField::KeyboardEventKeycode);
    let is_announced =
        u16::try_from(code).is_ok_and(|code| posted::take(code, kind == CGEventType::KeyDown));
    let source = CGEvent::integer_value_field(Some(event), CGEventField::EventSourceUnixProcessID);
    is_announced || source == i64::from(std::process::id())
}

/// A click, or a scroll the person makes (not the momentum that follows it).
fn is_pointer(kind: CGEventType, event: &CGEvent) -> bool {
    match kind {
        CGEventType::LeftMouseDown | CGEventType::RightMouseDown | CGEventType::OtherMouseDown => {
            true
        }
        CGEventType::ScrollWheel => {
            CGEvent::integer_value_field(Some(event), CGEventField::ScrollWheelEventMomentumPhase)
                == 0
        }
        _ => false,
    }
}

/// Whether the trigger's key is down now, as the system sees it.
fn is_held_now(trigger: Trigger) -> bool {
    let state = CGEventSourceStateID::CombinedSessionState;
    let key = match trigger {
        Trigger::Single(key) | Trigger::Combo { key, .. } => key,
    };
    match key {
        Key::Modifier(kind, side) => {
            CGEventSource::flags_state(state).0 & device_mask(kind, side) != 0
        }
        Key::Fn => CGEventSource::flags_state(state).contains(CGEventFlags::MaskSecondaryFn),
        Key::Code(code) => CGEventSource::key_state(state, code),
        Key::Escape => false,
    }
}

/// A modifier went down or up; which one and which way, by its side's flag.
fn flags_changed(code: u16, flags: u64) -> KeyEvent {
    let key = keys::mac::key(code);
    let is_down = match key {
        Key::Modifier(kind, side) => flags & device_mask(kind, side) != 0,
        Key::Fn => flags & CGEventFlags::MaskSecondaryFn.0 != 0,
        // Caps Lock and the like: count the change as a press.
        _ => true,
    };
    KeyEvent {
        key,
        is_down,
        is_repeat: false,
        modifiers: modifiers(flags),
    }
}

fn device_mask(kind: ModifierKind, side: Side) -> u64 {
    match (kind, side) {
        (ModifierKind::Control, Side::Left) => DEVICE_LEFT_CONTROL,
        (ModifierKind::Control, Side::Right) => DEVICE_RIGHT_CONTROL,
        (ModifierKind::Shift, Side::Left) => DEVICE_LEFT_SHIFT,
        (ModifierKind::Shift, Side::Right) => DEVICE_RIGHT_SHIFT,
        (ModifierKind::Meta, Side::Left) => DEVICE_LEFT_COMMAND,
        (ModifierKind::Meta, Side::Right) => DEVICE_RIGHT_COMMAND,
        (ModifierKind::Alt, Side::Left) => DEVICE_LEFT_OPTION,
        (ModifierKind::Alt, Side::Right) => DEVICE_RIGHT_OPTION,
    }
}

fn modifiers(flags: u64) -> Modifiers {
    [
        (CGEventFlags::MaskShift, ModifierKind::Shift),
        (CGEventFlags::MaskControl, ModifierKind::Control),
        (CGEventFlags::MaskAlternate, ModifierKind::Alt),
        (CGEventFlags::MaskCommand, ModifierKind::Meta),
    ]
    .into_iter()
    .filter(|(mask, _)| flags & mask.0 != 0)
    .fold(Modifiers::NONE, |held, (_, kind)| held.with(kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALTERNATE: u64 = CGEventFlags::MaskAlternate.0;

    #[test]
    fn tells_which_option_key_moved_by_its_side_flag() {
        // Right Option down while the left one is up.
        let down = flags_changed(61, ALTERNATE | DEVICE_RIGHT_OPTION);
        assert_eq!(down.key, Key::Modifier(ModifierKind::Alt, Side::Right));
        assert!(down.is_down);
        assert_eq!(down.modifiers, Modifiers::NONE.with(ModifierKind::Alt));
        // Right Option up while the left one stays down: Alternate is still set.
        let up = flags_changed(61, ALTERNATE | DEVICE_LEFT_OPTION);
        assert!(!up.is_down);
        // Left Option down while the right one is held.
        let left = flags_changed(58, ALTERNATE | DEVICE_LEFT_OPTION | DEVICE_RIGHT_OPTION);
        assert_eq!(left.key, Key::Modifier(ModifierKind::Alt, Side::Left));
        assert!(left.is_down);
    }

    #[test]
    fn reads_fn_and_the_held_modifiers() {
        assert!(flags_changed(63, CGEventFlags::MaskSecondaryFn.0).is_down);
        assert!(!flags_changed(63, 0).is_down);
        let held = modifiers(CGEventFlags::MaskCommand.0 | CGEventFlags::MaskShift.0);
        assert_eq!(
            held,
            Modifiers::NONE
                .with(ModifierKind::Meta)
                .with(ModifierKind::Shift)
        );
        // Fn and Caps Lock are not a combination's modifiers.
        assert_eq!(
            modifiers(CGEventFlags::MaskSecondaryFn.0 | CGEventFlags::MaskAlphaShift.0),
            Modifiers::NONE
        );
    }
}
