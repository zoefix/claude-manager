//! macOS: the default output device's mute through Core Audio, as OpenLess mutes it: the main
//! element's switch when it can be set, otherwise those of the first two channels. A device is
//! kept by its UID, which outlives the app and Core Audio restarting, unlike its object id.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::ptr::{self, NonNull};

use objc2_core_foundation::{CFRetained, CFString};

use super::control::{Applied, Output};
use super::record::Record;

type ObjectId = u32;
type Status = i32;

/// `AudioObjectPropertyAddress`.
#[repr(C)]
struct Address {
    selector: u32,
    scope: u32,
    element: u32,
}

const fn code(name: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*name)
}

const SYSTEM_OBJECT: ObjectId = 1;
const UNKNOWN_OBJECT: ObjectId = 0;
const DEFAULT_OUTPUT_DEVICE: u32 = code(b"dOut");
const DEVICE_UID: u32 = code(b"uid ");
const TRANSLATE_UID_TO_DEVICE: u32 = code(b"uidd");
const MUTE: u32 = code(b"mute");
const SCOPE_GLOBAL: u32 = code(b"glob");
const SCOPE_OUTPUT: u32 = code(b"outp");
const ELEMENT_MAIN: u32 = 0;
/// Without a main switch: the left and right channels'.
const CHANNELS: [u32; 2] = [1, 2];

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectHasProperty(object: ObjectId, address: *const Address) -> u8;
    fn AudioObjectIsPropertySettable(
        object: ObjectId,
        address: *const Address,
        is_settable: *mut u8,
    ) -> Status;
    fn AudioObjectGetPropertyData(
        object: ObjectId,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
        data: *mut c_void,
    ) -> Status;
    fn AudioObjectSetPropertyData(
        object: ObjectId,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: u32,
        data: *const c_void,
    ) -> Status;
}

#[derive(Default)]
pub(super) struct CoreAudio;

impl Output for CoreAudio {
    fn plan(&self) -> Result<Option<Record>, String> {
        let device = default_output()?;
        // HDMI and virtual devices may have no switch: nothing to mute.
        let mut elements = Vec::new();
        for element in mute_elements(device) {
            if !is_muted(device, element)? {
                elements.push(element);
            }
        }
        if elements.is_empty() {
            return Ok(None);
        }
        Ok(Some(Record {
            device: uid(device)?,
            elements,
        }))
    }

    fn set(&self, record: &Record, is_muted: bool) -> Result<Applied, String> {
        let Some(device) = device_by_uid(&record.device) else {
            return Ok(Applied::Gone);
        };
        let mut failure = None;
        for &element in &record.elements {
            if let Err(error) = set_muted(device, element, is_muted) {
                failure = Some(error);
            }
        }
        failure.map_or(Ok(Applied::Done), Err)
    }
}

fn global(selector: u32) -> Address {
    Address {
        selector,
        scope: SCOPE_GLOBAL,
        element: ELEMENT_MAIN,
    }
}

fn mute_address(element: u32) -> Address {
    Address {
        selector: MUTE,
        scope: SCOPE_OUTPUT,
        element,
    }
}

fn default_output() -> Result<ObjectId, String> {
    let mut device = UNKNOWN_OBJECT;
    let mut size = size_of::<ObjectId>() as u32;
    // SAFETY: the address names a property holding one object id, which `device` receives.
    let status = unsafe {
        AudioObjectGetPropertyData(
            SYSTEM_OBJECT,
            &global(DEFAULT_OUTPUT_DEVICE),
            0,
            ptr::null(),
            &mut size,
            (&raw mut device).cast(),
        )
    };
    if status != 0 || device == UNKNOWN_OBJECT {
        return Err(format!("no default output device (status {status})"));
    }
    Ok(device)
}

fn uid(device: ObjectId) -> Result<String, String> {
    let mut uid: *const CFString = ptr::null();
    let mut size = size_of::<*const CFString>() as u32;
    // SAFETY: the property is a CFString reference, which `uid` receives.
    let status = unsafe {
        AudioObjectGetPropertyData(
            device,
            &global(DEVICE_UID),
            0,
            ptr::null(),
            &mut size,
            (&raw mut uid).cast(),
        )
    };
    let uid = NonNull::new(uid.cast_mut())
        .filter(|_| status == 0)
        .ok_or_else(|| format!("the output device has no UID (status {status})"))?;
    // SAFETY: the property hands its caller a +1 reference, released by CFRetained.
    let uid = unsafe { CFRetained::from_raw(uid) };
    Ok(uid.to_string())
}

/// `None` when no device has the UID now.
fn device_by_uid(uid: &str) -> Option<ObjectId> {
    let uid = CFString::from_str(uid);
    let reference: *const CFString = CFRetained::as_ptr(&uid).as_ptr();
    let mut device = UNKNOWN_OBJECT;
    let mut size = size_of::<ObjectId>() as u32;
    // SAFETY: the qualifier is a CFString reference alive across the call, as the property
    // takes it; `device` receives one object id.
    let status = unsafe {
        AudioObjectGetPropertyData(
            SYSTEM_OBJECT,
            &global(TRANSLATE_UID_TO_DEVICE),
            size_of::<*const CFString>() as u32,
            (&raw const reference).cast(),
            &mut size,
            (&raw mut device).cast(),
        )
    };
    (status == 0 && device != UNKNOWN_OBJECT).then_some(device)
}

fn mute_elements(device: ObjectId) -> Vec<u32> {
    if is_settable(device, ELEMENT_MAIN) {
        return vec![ELEMENT_MAIN];
    }
    CHANNELS
        .into_iter()
        .filter(|&channel| is_settable(device, channel))
        .collect()
}

fn is_settable(device: ObjectId, element: u32) -> bool {
    let address = mute_address(element);
    // SAFETY: a valid address; a device that is gone answers no.
    if unsafe { AudioObjectHasProperty(device, &address) } == 0 {
        return false;
    }
    let mut is_settable = 0u8;
    // SAFETY: a valid address and out pointer.
    let status = unsafe { AudioObjectIsPropertySettable(device, &address, &mut is_settable) };
    status == 0 && is_settable != 0
}

fn is_muted(device: ObjectId, element: u32) -> Result<bool, String> {
    let mut is_muted = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: the mute property is one UInt32, which `is_muted` receives.
    let status = unsafe {
        AudioObjectGetPropertyData(
            device,
            &mute_address(element),
            0,
            ptr::null(),
            &mut size,
            (&raw mut is_muted).cast(),
        )
    };
    if status != 0 {
        return Err(format!(
            "could not read the mute of element {element} (status {status})"
        ));
    }
    Ok(is_muted != 0)
}

fn set_muted(device: ObjectId, element: u32, is_muted: bool) -> Result<(), String> {
    let value = u32::from(is_muted);
    // SAFETY: the mute property takes one UInt32, read from `value` during the call.
    let status = unsafe {
        AudioObjectSetPropertyData(
            device,
            &mute_address(element),
            0,
            ptr::null(),
            size_of::<u32>() as u32,
            (&raw const value).cast(),
        )
    };
    if status != 0 {
        return Err(format!(
            "could not set the mute of element {element} (status {status})"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn property_codes_are_core_audios() {
        assert_eq!(DEFAULT_OUTPUT_DEVICE, 0x644F_7574);
        assert_eq!(DEVICE_UID, 0x7569_6420);
        assert_eq!(TRANSLATE_UID_TO_DEVICE, 0x7569_6464);
        assert_eq!(MUTE, 0x6D75_7465);
        assert_eq!(SCOPE_GLOBAL, 0x676C_6F62);
        assert_eq!(SCOPE_OUTPUT, 0x6F75_7470);
    }

    /// Reads (never sets) the default output's mute. Run by hand on a Mac with
    /// `cargo test -p cm-desktop reads_the_default_output -- --ignored`.
    #[test]
    #[ignore = "reads the real audio hardware"]
    fn reads_the_default_output() {
        let device = default_output().unwrap();
        let uid = uid(device).unwrap();
        assert_eq!(device_by_uid(&uid), Some(device));
        for element in mute_elements(device) {
            is_muted(device, element).unwrap();
        }
    }
}
