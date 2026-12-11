//! macOS: the key that types Command+V in the current keyboard layout. Shortcuts follow the
//! layout (on Dvorak, V sits where US has `.`), so the US key code 9 is Cmd+K there and
//! Cmd+C on Workman. Layouts such as 「Dvorak – QWERTY ⌘」 switch to QWERTY while Command is
//! held, so the lookup asks with Command down. Without a Latin layout (no key types `v`)
//! apps match shortcuts by position, so the US key is right.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::sync::mpsc;
use std::time::Duration;

use tauri::AppHandle;

use crate::voice::hotkey::keys;

/// Text Input Sources may only be asked on the main thread; this long at most.
const LOOKUP_WAIT: Duration = Duration::from_millis(500);
/// `kUCKeyActionDown`.
const KEY_ACTION_DOWN: u16 = 0;
/// `(cmdKey >> 8) & 0xFF`: Command held, as UCKeyTranslate takes modifiers.
const COMMAND_HELD: u32 = 1;
/// `1 << kUCKeyTranslateNoDeadKeysBit`.
const NO_DEAD_KEYS: u32 = 1;
/// Key codes of the main keyboard; the keypad and function keys come after.
const KEY_CODES: std::ops::Range<u16> = 0..0x60;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn TISCopyCurrentKeyboardLayoutInputSource() -> *mut c_void;
    fn TISGetInputSourceProperty(source: *mut c_void, key: *const c_void) -> *const c_void;
    #[allow(non_upper_case_globals)]
    static kTISPropertyUnicodeKeyLayoutData: *const c_void;
    fn LMGetKbdType() -> u8;
    fn UCKeyTranslate(
        layout: *const c_void,
        virtual_key_code: u16,
        key_action: u16,
        modifier_key_state: u32,
        keyboard_type: u32,
        key_translate_options: u32,
        dead_key_state: *mut u32,
        max_string_length: usize,
        actual_string_length: *mut usize,
        unicode_string: *mut u16,
    ) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
    fn CFRelease(object: *const c_void);
}

/// The key code for Command+V now; the US one when the layout cannot say.
pub(super) fn paste_key(app: &AppHandle) -> u16 {
    let (answer, answered) = mpsc::sync_channel(1);
    let asked = app.run_on_main_thread(move || {
        let _ = answer.send(command_key_typing('v'));
    });
    let found = asked
        .ok()
        .and_then(|()| answered.recv_timeout(LOOKUP_WAIT).ok())
        .flatten();
    found.unwrap_or(keys::mac::V)
}

/// The key that types `wanted` with Command held; the US key first when it does.
pub(super) fn key_typing(wanted: char, typed: impl Fn(u16) -> Option<char>) -> Option<u16> {
    let types_wanted = |code: u16| typed(code).is_some_and(|c| c.to_lowercase().eq([wanted]));
    if types_wanted(keys::mac::V) {
        return Some(keys::mac::V);
    }
    KEY_CODES.into_iter().find(|&code| types_wanted(code))
}

/// On the main thread.
fn command_key_typing(wanted: char) -> Option<u16> {
    // SAFETY: returns a +1 reference or null; released below.
    let source = unsafe { TISCopyCurrentKeyboardLayoutInputSource() };
    if source.is_null() {
        return None;
    }
    // SAFETY: a live input source and the documented property key; the data is the source's.
    let data = unsafe { TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData) };
    let found = if data.is_null() {
        None
    } else {
        // SAFETY: the property is a CFData holding a UCKeyboardLayout.
        let layout = unsafe { CFDataGetBytePtr(data) }.cast::<c_void>();
        // SAFETY: takes nothing.
        let keyboard = u32::from(unsafe { LMGetKbdType() });
        key_typing(wanted, |code| typed(layout, keyboard, code))
    };
    // SAFETY: the reference TISCopyCurrentKeyboardLayoutInputSource gave, released once.
    unsafe { CFRelease(source) };
    found
}

fn typed(layout: *const c_void, keyboard: u32, code: u16) -> Option<char> {
    let mut dead_keys = 0u32;
    let mut length = 0usize;
    let mut units = [0u16; 4];
    // SAFETY: a layout from the current input source, which lives while it does; the buffers
    // hold what the lengths say.
    let status = unsafe {
        UCKeyTranslate(
            layout,
            code,
            KEY_ACTION_DOWN,
            COMMAND_HELD,
            keyboard,
            NO_DEAD_KEYS,
            &mut dead_keys,
            units.len(),
            &mut length,
            units.as_mut_ptr(),
        )
    };
    if status != 0 || length != 1 {
        return None;
    }
    char::from_u32(u32::from(units[0]))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A layout as the characters its keys type, by US key code.
    fn layout(pairs: &[(u16, char)]) -> impl Fn(u16) -> Option<char> {
        let pairs = pairs.to_vec();
        move |code| pairs.iter().find(|(key, _)| *key == code).map(|(_, c)| *c)
    }

    #[test]
    fn finds_the_key_that_types_v_in_the_layout() {
        // US and every layout that keeps V in place.
        assert_eq!(key_typing('v', layout(&[(9, 'v'), (8, 'c')])), Some(9));
        // Dvorak: V is on the US `.` key, and the US V key types K.
        assert_eq!(
            key_typing('v', layout(&[(9, 'k'), (0x2F, 'v')])),
            Some(0x2F)
        );
        // Workman: the US V key types C, V sits on the US B key.
        assert_eq!(
            key_typing('v', layout(&[(9, 'c'), (0x0B, 'v')])),
            Some(0x0B)
        );
        // Upper case (Caps Lock) counts the same.
        assert_eq!(key_typing('v', layout(&[(0x2F, 'V')])), Some(0x2F));
    }

    #[test]
    fn a_layout_without_v_leaves_the_decision_to_the_caller() {
        // Russian: no key types a Latin v.
        assert_eq!(key_typing('v', layout(&[(9, 'м'), (8, 'с')])), None);
        assert_eq!(key_typing('v', |_| None), None);
    }
}
