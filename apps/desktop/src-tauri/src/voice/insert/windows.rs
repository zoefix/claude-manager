//! Windows: the window in front, bringing it back, and Ctrl+V. The clipboard is `clipboard`'s.
//! Ctrl+V goes out as OpenLess sends it: one `SendInput` of Ctrl down, V down, V up, Ctrl up,
//! each with its scan code and nothing in `dwExtraInfo`.
#![allow(unsafe_code)]

mod clipboard;

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use tauri::AppHandle;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, GetLastError, HANDLE, HWND,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use windows_sys::Win32::System::Threading::{
    AttachThreadInput, GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, OpenProcess,
    OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
    MAPVK_VK_TO_VSC, MapVirtualKeyW, SendInput,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, IsWindow, SetForegroundWindow,
};

use super::{BRING_BACK_WAIT, RESTORE_AFTER, Refusal, Restore, new_token, restore};
use crate::voice::hotkey::{keys, posted};

const POLL: Duration = Duration::from_millis(20);

/// The top-level window in front when the recording started.
#[derive(Debug)]
pub(crate) struct AppTarget {
    window: isize,
    pid: u32,
}

impl AppTarget {
    pub(crate) fn pid(&self) -> i32 {
        self.pid as i32
    }

    /// One of this app's own windows: a desktop window, which takes a paste like any app.
    pub(crate) fn is_own(&self) -> bool {
        // SAFETY: takes nothing.
        self.pid == unsafe { GetCurrentProcessId() }
    }

    fn handle(&self) -> HWND {
        self.window as HWND
    }
}

pub(crate) fn frontmost() -> Option<AppTarget> {
    // SAFETY: takes nothing; null while no window is in front.
    let window = unsafe { GetForegroundWindow() };
    if window.is_null() {
        return None;
    }
    let mut pid = 0u32;
    // SAFETY: a window handle and a valid out pointer.
    unsafe { GetWindowThreadProcessId(window, &mut pid) };
    Some(AppTarget {
        window: window as isize,
        pid,
    })
}

/// The capsule never activates on Windows, so the focus never left.
pub(crate) fn give_focus_back(_pid: i32) {}

/// Pastes `text` into `target`. Blocks; once `abandoned` is set (the session gave up waiting)
/// it neither writes the clipboard nor posts Ctrl+V any more.
pub(crate) fn paste(
    _app: &AppHandle,
    target: &AppTarget,
    text: &str,
    restores: bool,
    abandoned: &AtomicBool,
) -> Result<(), Refusal> {
    if is_more_privileged(target.pid) {
        return Err(Refusal::Elevated);
    }
    bring_back(target)?;
    // Not put back unless it could be copied whole: a clipboard emptied for nothing is worse
    // than one left holding the text.
    let saved = if restores {
        clipboard::save(abandoned)
    } else {
        None
    };
    if abandoned.load(Ordering::SeqCst) {
        return Err(Refusal::Failed);
    }
    let token = new_token();
    let written = clipboard::write(text, &token).ok_or(Refusal::Failed)?;
    if abandoned.load(Ordering::SeqCst) || !post_paste() {
        if let Some(saved) = &saved
            && clipboard::is_ours(written, text, &token)
        {
            clipboard::put_back(saved);
        }
        return Err(Refusal::Failed);
    }
    thread::sleep(RESTORE_AFTER);
    let Some(saved) = saved else {
        return Ok(());
    };
    match restore(true, clipboard::is_ours(written, text, &token)) {
        Restore::Put => clipboard::put_back(&saved),
        Restore::Keep => {}
        Restore::Leave => tracing::debug!("the clipboard changed after the paste; left as is"),
    }
    Ok(())
}

fn bring_back(target: &AppTarget) -> Result<(), Refusal> {
    let window = target.handle();
    // SAFETY: takes nothing.
    if unsafe { GetForegroundWindow() } == window {
        return Ok(());
    }
    // SAFETY: any value is accepted; false for a window that is gone.
    if unsafe { IsWindow(window) } == 0 {
        return Err(Refusal::Gone);
    }
    // SAFETY: a live window; it may refuse.
    if unsafe { SetForegroundWindow(window) } == 0 {
        // A background process may not take the foreground; sharing the input state of the
        // thread in front lets it.
        // SAFETY: plain calls on the window in front and this thread, detached again below.
        unsafe {
            let front = GetForegroundWindow();
            let front_thread = GetWindowThreadProcessId(front, std::ptr::null_mut());
            let own_thread = GetCurrentThreadId();
            let attached =
                front_thread != own_thread && AttachThreadInput(own_thread, front_thread, 1) != 0;
            BringWindowToTop(window);
            SetForegroundWindow(window);
            if attached {
                AttachThreadInput(own_thread, front_thread, 0);
            }
        }
    }
    let deadline = Instant::now() + BRING_BACK_WAIT;
    while Instant::now() < deadline {
        // SAFETY: takes nothing.
        if unsafe { GetForegroundWindow() } == window {
            return Ok(());
        }
        thread::sleep(POLL);
    }
    Err(Refusal::Gone)
}

/// Whether `pid` runs with more rights than this process, when UIPI drops our input to it.
fn is_more_privileged(pid: u32) -> bool {
    // SAFETY: takes nothing.
    if pid == unsafe { GetCurrentProcessId() } {
        return false;
    }
    // SAFETY: the pseudo handle needs no closing.
    if matches!(
        elevation(unsafe { GetCurrentProcess() }),
        Elevation::Elevated
    ) {
        return false;
    }
    // SAFETY: plain values; the handle is closed below.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return false;
    }
    let elevation = elevation(process);
    // SAFETY: opened above, closed once.
    unsafe { CloseHandle(process) };
    match elevation {
        Elevation::Elevated => true,
        Elevation::Normal => false,
        // A medium-integrity process may not read an elevated process's token.
        Elevation::Unreadable(code) => code == ERROR_ACCESS_DENIED,
    }
}

enum Elevation {
    Elevated,
    Normal,
    /// The token could not be read; the system's error code.
    Unreadable(u32),
}

fn elevation(process: HANDLE) -> Elevation {
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: `token` receives a handle closed below.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        // SAFETY: takes nothing; read right after the failed call.
        return Elevation::Unreadable(unsafe { GetLastError() });
    }
    let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut written = 0u32;
    // SAFETY: `elevation` is the TOKEN_ELEVATION TokenElevation fills, sized below.
    let read = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            (&raw mut elevation).cast::<c_void>(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut written,
        )
    };
    // SAFETY: takes nothing; read before CloseHandle can change it.
    let error = unsafe { GetLastError() };
    // SAFETY: opened above, closed once.
    unsafe { CloseHandle(token) };
    match (read != 0, elevation.TokenIsElevated != 0) {
        (true, true) => Elevation::Elevated,
        (true, false) => Elevation::Normal,
        (false, _) => Elevation::Unreadable(error),
    }
}

/// Ctrl+V. The hotkey's hook knows it as ours by the announcement, so the events carry no
/// mark of their own.
fn post_paste() -> bool {
    let key = |code: u16, flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: code,
                wScan: scan_code(code),
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let (control, v) = (keys::windows::CONTROL, keys::windows::V);
    let inputs = [
        key(control, 0),
        key(v, 0),
        key(v, KEYEVENTF_KEYUP),
        key(control, KEYEVENTF_KEYUP),
    ];
    posted::expect(&[(control, true), (v, true), (v, false), (control, false)]);
    // SAFETY: an array of initialized INPUTs and its length and element size.
    let sent = unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    };
    if sent == inputs.len() as u32 {
        return true;
    }
    posted::forget();
    if sent > 0 {
        // Part went out: Ctrl must not stay down.
        posted::expect(&[(control, false)]);
        let release = [key(control, KEYEVENTF_KEYUP)];
        // SAFETY: as above.
        unsafe { SendInput(1, release.as_ptr(), size_of::<INPUT>() as i32) };
    }
    false
}

/// The key's scan code in the current layout, as a real keyboard would send it.
fn scan_code(code: u16) -> u16 {
    // SAFETY: takes plain values; 0 when the key has none.
    let scan = unsafe { MapVirtualKeyW(u32::from(code), MAPVK_VK_TO_VSC) };
    u16::try_from(scan).unwrap_or(0)
}
