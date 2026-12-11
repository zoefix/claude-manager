//! Windows: low-level keyboard and mouse hooks on a thread with its own message loop. Windows
//! removes a hook that answers too slowly, so the procedures only interpret the event and post
//! the decision. Modifiers and repeats are read from the system's key state when deciding, not
//! only from what the hook heard: after Win+L, Ctrl+Alt+Del or a key let go over an elevated
//! window, the hook never hears the release.
#![allow(unsafe_code)]

use std::cell::RefCell;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::{self, JoinHandle};

use windows_sys::Win32::Foundation::{GetLastError, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetLastInputInfo, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS,
    KEYBDINPUT, KEYEVENTF_KEYUP, LASTINPUTINFO, SendInput,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT,
    LLKHF_INJECTED, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
    SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEHWHEEL, WM_MOUSEWHEEL, WM_QUIT, WM_RBUTTONDOWN,
    WM_SYSKEYDOWN, WM_USER, WM_XBUTTONDOWN,
};

use super::interpreter::KeyEvent;
use super::keys::{self, ModifierKind, Modifiers};
use super::{InstallError, Shared, Sink, lock, now_ms, posted};

/// Input the system saw this long after the hooks last heard anything means they are gone.
const DEAF_AFTER_MS: u32 = 5_000;

/// The time (the system's millisecond tick) of the last event either hook heard.
static LAST_HEARD: AtomicU32 = AtomicU32::new(0);

/// The hooks' thread; dropping this removes them and ends the thread.
pub(crate) struct Installed {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl Installed {
    /// Windows takes away a hook that answered too slowly, without a word: then the system
    /// keeps seeing input the hooks no longer hear.
    pub(crate) fn is_healthy(&self) -> bool {
        let mut info = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        // SAFETY: `info` is a LASTINPUTINFO with its size set.
        if unsafe { GetLastInputInfo(&mut info) } == 0 {
            return true;
        }
        let heard = LAST_HEARD.load(Ordering::Relaxed);
        // Tick counts wrap after 49 days; as a signed difference this stays right across the
        // wrap, and it is negative when the hooks heard something after the last input.
        let unheard = info.dwTime.wrapping_sub(heard) as i32;
        unheard <= DEAF_AFTER_MS as i32
    }
}

impl Drop for Installed {
    fn drop(&mut self) {
        // SAFETY: posts a plain message to the hook thread's queue, which exists by now.
        unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) };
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
    /// Keys the hook last heard go down, to tell Windows' repeats from new presses.
    down: [bool; 256],
}

thread_local! {
    /// The hook procedures run on the thread that installed them.
    static CONTEXT: RefCell<Option<Context>> = const { RefCell::new(None) };
}

pub(crate) fn install(interpreter: Shared, sink: Sink) -> Result<Installed, InstallError> {
    let (ready, started) = std::sync::mpsc::channel::<Result<u32, String>>();
    let thread = thread::Builder::new()
        .name("voice-hotkey".into())
        .spawn(move || run(interpreter, sink, &ready))
        .map_err(|error| InstallError::Failed(error.to_string()))?;
    match started.recv() {
        Ok(Ok(thread_id)) => Ok(Installed {
            thread_id,
            thread: Some(thread),
        }),
        Ok(Err(detail)) => {
            let _ = thread.join();
            Err(InstallError::Failed(detail))
        }
        Err(_) => Err(InstallError::Failed("the hotkey thread ended".into())),
    }
}

fn run(interpreter: Shared, sink: Sink, ready: &std::sync::mpsc::Sender<Result<u32, String>>) {
    // SAFETY: a zeroed MSG is a valid out value.
    let mut message: MSG = unsafe { std::mem::zeroed() };
    // Makes this thread's message queue, so the WM_QUIT of `Drop` has somewhere to go.
    // SAFETY: a valid out pointer; nothing is removed.
    unsafe {
        PeekMessageW(
            &mut message,
            std::ptr::null_mut(),
            WM_USER,
            WM_USER,
            PM_NOREMOVE,
        )
    };
    CONTEXT.with_borrow_mut(|context| {
        *context = Some(Context {
            interpreter,
            sink,
            down: [false; 256],
        });
    });
    let keyboard = hook(WH_KEYBOARD_LL, on_key);
    let mouse = hook(WH_MOUSE_LL, on_mouse);
    let (Some(keyboard), Some(mouse)) = (keyboard, mouse) else {
        // SAFETY: takes nothing; read right after the failed call.
        let code = unsafe { GetLastError() };
        for installed in [keyboard, mouse].into_iter().flatten() {
            // SAFETY: installed above, removed once.
            unsafe { UnhookWindowsHookEx(installed) };
        }
        let _ = ready.send(Err(format!(
            "Windows refused the input hooks (error {code})"
        )));
        return;
    };
    // A fresh install counts as having heard now.
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `info` is a LASTINPUTINFO with its size set.
    if unsafe { GetLastInputInfo(&mut info) } != 0 {
        LAST_HEARD.store(info.dwTime, Ordering::Relaxed);
    }
    // SAFETY: takes nothing.
    let _ = ready.send(Ok(unsafe { GetCurrentThreadId() }));
    // SAFETY: a valid MSG; ends on WM_QUIT (0) or an error (-1).
    while unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) } > 0 {
        // SAFETY: the message GetMessageW just filled.
        unsafe { DispatchMessageW(&message) };
    }
    for installed in [keyboard, mouse] {
        // SAFETY: installed above, removed once.
        unsafe { UnhookWindowsHookEx(installed) };
    }
    CONTEXT.with_borrow_mut(|context| *context = None);
}

type Procedure = unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT;

fn hook(kind: i32, procedure: Procedure) -> Option<HHOOK> {
    // SAFETY: a low-level hook runs in this process, on this thread, for as long as it pumps
    // messages; the module handle is this program's.
    let hook =
        unsafe { SetWindowsHookExW(kind, Some(procedure), GetModuleHandleW(std::ptr::null()), 0) };
    (!hook.is_null()).then_some(hook)
}

unsafe extern "system" fn on_key(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, `data` points at the event's KBDLLHOOKSTRUCT.
        let info = unsafe { &*(data as *const KBDLLHOOKSTRUCT) };
        LAST_HEARD.store(info.time, Ordering::Relaxed);
        let is_down = matches!(message as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        let swallow = std::panic::catch_unwind(|| handle_key(info, is_down)).unwrap_or(false);
        if swallow {
            return 1;
        }
    }
    // SAFETY: passes the event on unchanged, as every hook must.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, message, data) }
}

unsafe extern "system" fn on_mouse(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, `data` points at the event's MSLLHOOKSTRUCT.
        let info = unsafe { &*(data as *const MSLLHOOKSTRUCT) };
        LAST_HEARD.store(info.time, Ordering::Relaxed);
        let is_pointer = matches!(
            message as u32,
            WM_LBUTTONDOWN
                | WM_RBUTTONDOWN
                | WM_MBUTTONDOWN
                | WM_XBUTTONDOWN
                | WM_MOUSEWHEEL
                | WM_MOUSEHWHEEL
        );
        if is_pointer {
            let _ = std::panic::catch_unwind(handle_pointer);
        }
    }
    // SAFETY: passes the event on unchanged; the mouse is never swallowed.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, message, data) }
}

fn handle_pointer() {
    CONTEXT.with_borrow(|context| {
        if let Some(context) = context
            && let Some(action) = lock(&context.interpreter).on_pointer(now_ms())
        {
            (context.sink)(action);
        }
    });
}

fn handle_key(info: &KBDLLHOOKSTRUCT, is_down: bool) -> bool {
    let Ok(code) = u8::try_from(info.vkCode) else {
        return false;
    };
    if info.flags & LLKHF_INJECTED != 0 && is_own(u16::from(code), is_down) {
        return false;
    }
    CONTEXT.with_borrow_mut(|context| {
        let Some(context) = context.as_mut() else {
            return false;
        };
        let key = keys::windows::key(u16::from(code));
        let was_down = std::mem::replace(&mut context.down[usize::from(code)], is_down);
        // A down the hook heard before is a repeat only while the system still has the key
        // down; otherwise its release went unheard and this is a new press.
        let is_repeat = is_down && was_down && is_down_now(u16::from(code));
        let event = KeyEvent {
            key,
            is_down,
            is_repeat,
            modifiers: held_modifiers(u16::from(code), is_down),
        };
        let (verdict, trigger) = {
            let mut interpreter = lock(&context.interpreter);
            (interpreter.on_key(event, now_ms()), interpreter.trigger())
        };
        let needs_mask = trigger
            .is_some_and(|trigger| trigger.needs_menu_mask(key, verdict.swallow, event.modifiers));
        if is_down && !is_repeat && needs_mask {
            mask_menu();
        }
        if let Some(action) = verdict.action {
            (context.sink)(action);
        }
        verdict.swallow
    })
}

/// A key this app sent (they carry no mark): the menu mask, which no keyboard has, or the
/// paste's next announced key. The hook may report the paste's Ctrl as the left one.
fn is_own(code: u16, is_down: bool) -> bool {
    let code = match code {
        0xA2 => keys::windows::CONTROL,
        other => other,
    };
    code == keys::windows::MENU_MASK || posted::take(code, is_down)
}

/// The modifiers down now: the system's key state, except for the key of this very event,
/// whose state the system updates only after the hook.
fn held_modifiers(current: u16, is_down: bool) -> Modifiers {
    const SIDES: [(ModifierKind, [u16; 2]); 4] = [
        (ModifierKind::Shift, [0xA0, 0xA1]),
        (ModifierKind::Control, [0xA2, 0xA3]),
        (ModifierKind::Alt, [0xA4, 0xA5]),
        (ModifierKind::Meta, [0x5B, 0x5C]),
    ];
    SIDES
        .iter()
        .filter(|(_, codes)| {
            codes.iter().any(|&code| {
                if code == current {
                    is_down
                } else {
                    is_down_now(code)
                }
            })
        })
        .fold(Modifiers::NONE, |held, (kind, _)| held.with(*kind))
}

fn is_down_now(code: u16) -> bool {
    // SAFETY: takes a virtual-key code; the high bit says whether it is down.
    unsafe { GetAsyncKeyState(i32::from(code)) < 0 }
}

/// A key press nothing uses, under the held Alt or Windows key: its release then opens neither
/// the app's menu bar nor the Start menu.
fn mask_menu() {
    let key = |flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: keys::windows::MENU_MASK,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs = [key(0), key(KEYEVENTF_KEYUP)];
    // SAFETY: initialized INPUTs, their count and size.
    unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    };
}
