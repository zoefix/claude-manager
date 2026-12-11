//! Windows: the privacy settings that keep desktop apps from the microphone. Windows has no
//! Accessibility permission; a low-level keyboard hook and SendInput need none.
#![allow(unsafe_code)]

use tauri::{AppHandle, Runtime};
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
};

use crate::voice::state::Permission;

const CONSENT: &str =
    r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";

/// 「麥克風存取」 for the device, 「讓應用程式存取」 and 「讓桌面應用程式存取」: any of them off
/// keeps the microphone from this app.
pub(crate) fn microphone() -> Permission {
    let consents = [
        consent(HKEY_LOCAL_MACHINE, CONSENT),
        consent(HKEY_CURRENT_USER, CONSENT),
        consent(HKEY_CURRENT_USER, &format!(r"{CONSENT}\NonPackaged")),
    ];
    if consents
        .iter()
        .any(|value| value.as_deref() == Some("Deny"))
    {
        Permission::Denied
    } else if consents.iter().any(Option::is_some) {
        Permission::Granted
    } else {
        Permission::Unknown
    }
}

/// Windows cannot ask; the caller opens the privacy settings instead.
pub(crate) async fn request_microphone<R: Runtime>(_app: &AppHandle<R>) -> Permission {
    microphone()
}

pub(crate) fn is_accessibility_trusted() -> bool {
    true
}

pub(crate) fn accessibility() -> Permission {
    Permission::NotNeeded
}

pub(crate) fn request_accessibility() -> Permission {
    Permission::NotNeeded
}

/// The `Value` string under `path`, if there is one.
fn consent(root: HKEY, path: &str) -> Option<String> {
    let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let name: Vec<u16> = "Value".encode_utf16().chain([0]).collect();
    let mut buffer = [0u16; 32];
    let mut size = std::mem::size_of_val(&buffer) as u32;
    // SAFETY: nul-terminated names, a buffer of `size` bytes and its size.
    let status = unsafe {
        RegGetValueW(
            root,
            path.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let units = (size as usize / 2).min(buffer.len());
    let text = String::from_utf16_lossy(&buffer[..units]);
    Some(text.trim_end_matches('\0').to_owned())
}
