//! Windows: copying the clipboard to put it back, writing the result, telling whether the
//! clipboard still holds it, and putting the copy back.
//!
//! The result goes in as OpenLess writes it: `CF_UNICODETEXT` and our registered marker
//! format, nothing else. No `ExcludeClipboardContentFromMonitorProcessing`,
//! `CanIncludeInClipboardHistory` or `CanUploadToCloudClipboard`: the target app sees an
//! ordinary text copy. (Clipboard history can therefore keep it.)
//!
//! Copying a format the app that copied it renders on demand (Excel, a remote desktop) can take
//! seconds; a hung owner would block forever. So an owner that does not answer at once is not
//! read at all, the copy stops after [`SAVE_BUDGET`], and anything not copied whole is not put
//! back. The session gives up on the whole paste after a few seconds anyway.
#![allow(unsafe_code)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData,
    GetClipboardFormatNameW, GetClipboardOwner, GetClipboardSequenceNumber, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, SMTO_ABORTIFHUNG, SMTO_BLOCK,
    SendMessageTimeoutW, WM_NULL,
};

use crate::voice::insert::formats::{self, Offered};
use crate::voice::insert::{self, MARKER};

const CF_UNICODETEXT: u32 = 13;
/// Registered formats start here.
const FIRST_REGISTERED: u32 = 0xC000;
/// The clipboard is copied for putting back only up to this much, and this long.
const MAX_SAVED_BYTES: usize = 64 << 20;
const SAVE_BUDGET: Duration = Duration::from_millis(1_500);
/// The most read back when telling whether the clipboard still holds our text.
const MAX_COMPARED_BYTES: usize = 16 << 20;
/// How long the clipboard's owner may take to show it is not hung.
const OWNER_ANSWER_MS: u32 = 250;
const OPEN_ATTEMPTS: u32 = 20;
const OPEN_PAUSE: Duration = Duration::from_millis(15);

/// The formats copied, with their bytes.
pub(super) type Saved = Vec<(u32, Vec<u8>)>;

pub(super) fn sequence() -> u32 {
    // SAFETY: takes nothing.
    unsafe { GetClipboardSequenceNumber() }
}

/// The clipboard to put back after the paste; `None` when it must not or could not be copied
/// whole.
pub(super) fn save(abandoned: &AtomicBool) -> Option<Saved> {
    if !is_owner_answering() {
        tracing::info!("the clipboard's owner does not answer; it will not be put back");
        return None;
    }
    let started = Instant::now();
    let _open = Open::acquire(std::ptr::null_mut())?;
    let keep = formats::to_save(&offered())?;
    let mut saved = Vec::with_capacity(keep.len());
    let mut total = 0usize;
    for format in keep {
        if abandoned.load(Ordering::SeqCst) || started.elapsed() > SAVE_BUDGET {
            tracing::info!("copying the clipboard took too long; it will not be put back");
            return None;
        }
        // SAFETY: the clipboard is open; the handle stays the clipboard's and is only read.
        let handle = unsafe { GetClipboardData(format) };
        if handle.is_null() {
            continue;
        }
        let bytes = global_bytes(handle, MAX_SAVED_BYTES - total)?;
        total += bytes.len();
        saved.push((format, bytes));
    }
    Some(saved)
}

/// Whether the app that owns the clipboard answers messages: one that does not would hold
/// every read of a format it renders on demand.
fn is_owner_answering() -> bool {
    // SAFETY: takes nothing; null when nobody owns the clipboard.
    let owner = unsafe { GetClipboardOwner() };
    if owner.is_null() {
        return true;
    }
    let mut answer = 0usize;
    // SAFETY: a window handle, a message without data, and a valid out pointer.
    let sent = unsafe {
        SendMessageTimeoutW(
            owner,
            WM_NULL,
            0,
            0,
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            OWNER_ANSWER_MS,
            &mut answer,
        )
    };
    sent != 0
}

/// Every format on the clipboard, with the names of registered ones. The clipboard is open.
fn offered() -> Vec<Offered> {
    let mut offered = Vec::new();
    let mut format = 0u32;
    loop {
        // SAFETY: the clipboard is open; 0 starts and ends the enumeration.
        format = unsafe { EnumClipboardFormats(format) };
        if format == 0 {
            break;
        }
        offered.push(Offered {
            format,
            name: (format >= FIRST_REGISTERED)
                .then(|| format_name(format))
                .flatten(),
        });
    }
    offered
}

fn format_name(format: u32) -> Option<String> {
    let mut buffer = [0u16; 128];
    // SAFETY: the buffer holds the length given.
    let length =
        unsafe { GetClipboardFormatNameW(format, buffer.as_mut_ptr(), buffer.len() as i32) };
    let length = usize::try_from(length).ok().filter(|&length| length > 0)?;
    Some(String::from_utf16_lossy(
        &buffer[..length.min(buffer.len())],
    ))
}

/// The bytes of a global memory block, if it is no larger than `room`.
fn global_bytes(handle: HANDLE, room: usize) -> Option<Vec<u8>> {
    // SAFETY: the size of a clipboard format's global memory block; 0 for anything else.
    let size = unsafe { GlobalSize(handle) };
    if size > room {
        tracing::info!("the clipboard is too large to put back after pasting");
        return None;
    }
    // SAFETY: the block; locking pins it until unlocked.
    let pointer = unsafe { GlobalLock(handle) };
    if pointer.is_null() {
        return Some(Vec::new());
    }
    // SAFETY: the locked block is `size` bytes long.
    let bytes = unsafe { std::slice::from_raw_parts(pointer.cast::<u8>(), size).to_vec() };
    // SAFETY: balances the GlobalLock above.
    unsafe { GlobalUnlock(handle) };
    Some(bytes)
}

/// Writes the text with our marker holding `token`; the sequence number after.
pub(super) fn write(text: &str, token: &str) -> Option<u32> {
    let text_bytes = nul_terminated(&plain(text));
    let token_bytes = nul_terminated(token);
    let marker = marker_format()?;
    let owner = Owner::create()?;
    let open = Open::acquire(owner.0)?;
    // SAFETY: the clipboard is open, with our window as its owner.
    if unsafe { EmptyClipboard() } == 0 {
        return None;
    }
    if !set(CF_UNICODETEXT, &text_bytes) || !set(marker, &token_bytes) {
        return None;
    }
    drop(open);
    Some(sequence())
}

/// Whether the clipboard still holds exactly what [`write`] put there.
pub(super) fn is_ours(written: u32, text: &str, token: &str) -> bool {
    let Some(marker) = marker_format() else {
        return false;
    };
    let now = sequence();
    // Someone else's copy may render on demand: not read at all once the number moved.
    if now != written {
        return false;
    }
    let Some(_open) = Open::acquire(std::ptr::null_mut()) else {
        return false;
    };
    let held_marker = read_text(marker);
    if held_marker.as_deref() != Some(token) {
        return false;
    }
    let held_text = read_text(CF_UNICODETEXT);
    insert::is_ours(
        i64::from(written),
        i64::from(now),
        token,
        held_marker.as_deref(),
        &plain(text),
        held_text.as_deref(),
    )
}

/// The text as `CF_UNICODETEXT` can hold it: up to the first nul, so without any.
fn plain(text: &str) -> String {
    text.chars()
        .filter(|&character| character != '\0')
        .collect()
}

fn nul_terminated(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

fn marker_format() -> Option<u32> {
    let wide: Vec<u16> = MARKER.encode_utf16().chain([0]).collect();
    // SAFETY: a nul-terminated name.
    let format = unsafe { RegisterClipboardFormatW(wide.as_ptr()) };
    (format != 0).then_some(format)
}

/// A UTF-16 text format of the open clipboard, up to its nul; `None` when absent or too large.
fn read_text(format: u32) -> Option<String> {
    // SAFETY: the clipboard is open; the handle stays the clipboard's and is only read.
    let handle = unsafe { GetClipboardData(format) };
    if handle.is_null() {
        return None;
    }
    let bytes = global_bytes(handle, MAX_COMPARED_BYTES)?;
    let (pairs, _) = bytes.as_chunks::<2>();
    let units: Vec<u16> = pairs
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .take_while(|&unit| unit != 0)
        .collect();
    String::from_utf16(&units).ok()
}

pub(super) fn put_back(saved: &Saved) {
    let Some(owner) = Owner::create() else {
        return;
    };
    let Some(_open) = Open::acquire(owner.0) else {
        return;
    };
    // SAFETY: the clipboard is open, with our window as its owner.
    if unsafe { EmptyClipboard() } == 0 {
        return;
    }
    for (format, bytes) in saved {
        set(*format, bytes);
    }
}

/// Hands a copy of `bytes` to the open clipboard as `format`.
fn set(format: u32, bytes: &[u8]) -> bool {
    // SAFETY: allocates a movable block; freed below unless the clipboard takes it.
    let memory = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)) };
    if memory.is_null() {
        return false;
    }
    // SAFETY: locking the block just allocated.
    let pointer = unsafe { GlobalLock(memory) };
    if pointer.is_null() {
        // SAFETY: ours, not handed over.
        unsafe { GlobalFree(memory) };
        return false;
    }
    // SAFETY: the block holds at least `bytes.len()` bytes and does not overlap `bytes`.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), pointer.cast::<u8>(), bytes.len());
        GlobalUnlock(memory);
    }
    // SAFETY: the clipboard is open and owned; on success it takes the block.
    if unsafe { SetClipboardData(format, memory) }.is_null() {
        // SAFETY: refused, so still ours.
        unsafe { GlobalFree(memory) };
        return false;
    }
    true
}

/// The open clipboard, closed on drop.
struct Open;

impl Open {
    fn acquire(owner: HWND) -> Option<Self> {
        for attempt in 0..OPEN_ATTEMPTS {
            if attempt > 0 {
                thread::sleep(OPEN_PAUSE);
            }
            // SAFETY: `owner` is null or our live message window.
            if unsafe { OpenClipboard(owner) } != 0 {
                return Some(Self);
            }
        }
        tracing::info!("another app is holding the clipboard open");
        None
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: balances the successful OpenClipboard.
        unsafe { CloseClipboard() };
    }
}

/// A message-only window to own the clipboard while we write it: EmptyClipboard makes the
/// opener the owner, and SetClipboardData fails without one.
struct Owner(HWND);

impl Owner {
    fn create() -> Option<Self> {
        let class: Vec<u16> = "STATIC".encode_utf16().chain([0]).collect();
        // SAFETY: the predefined STATIC class needs no registration; the window is
        // message-only and destroyed on drop.
        let window = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        (!window.is_null()).then_some(Self(window))
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        // SAFETY: our own window, destroyed once on the thread that made it.
        unsafe { DestroyWindow(self.0) };
    }
}
