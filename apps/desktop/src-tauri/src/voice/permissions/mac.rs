//! macOS: AVCaptureDevice for the microphone, the Accessibility trust for the hotkey's event
//! tap and the posted Cmd+V.
#![allow(unsafe_code)]

use block2::RcBlock;
use objc2::runtime::Bool;
use objc2_application_services::{
    AXIsProcessTrusted, AXIsProcessTrustedWithOptions, kAXTrustedCheckOptionPrompt,
};
use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeAudio};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFString};
use tauri::{AppHandle, Runtime};
use tokio::sync::oneshot;

use crate::voice::state::Permission;

pub(crate) fn microphone() -> Permission {
    // SAFETY: an extern static of AVFoundation, set whenever the framework is loaded.
    let Some(audio) = (unsafe { AVMediaTypeAudio }) else {
        return Permission::Unknown;
    };
    // SAFETY: audio is one of the two media types the method accepts.
    match unsafe { AVCaptureDevice::authorizationStatusForMediaType(audio) } {
        AVAuthorizationStatus::Authorized => Permission::Granted,
        AVAuthorizationStatus::Denied => Permission::Denied,
        AVAuthorizationStatus::Restricted => Permission::Restricted,
        AVAuthorizationStatus::NotDetermined => Permission::NotDetermined,
        _ => Permission::Unknown,
    }
}

/// Asks macOS to ask the person, when nobody has decided yet; what holds afterwards.
pub(crate) async fn request_microphone<R: Runtime>(app: &AppHandle<R>) -> Permission {
    if microphone() != Permission::NotDetermined {
        return microphone();
    }
    let (answer, answered) = oneshot::channel::<bool>();
    let asked = app.run_on_main_thread(move || {
        // SAFETY: as in `microphone`.
        let Some(audio) = (unsafe { AVMediaTypeAudio }) else {
            return;
        };
        let answer = std::sync::Mutex::new(Some(answer));
        let handler = RcBlock::new(move |granted: Bool| {
            let sender = answer
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take();
            if let Some(sender) = sender {
                let _ = sender.send(granted.as_bool());
            }
        });
        // SAFETY: audio is an accepted media type; AVFoundation copies the block and calls
        // it once, on a queue of its own.
        unsafe { AVCaptureDevice::requestAccessForMediaType_completionHandler(audio, &handler) };
    });
    if asked.is_err() {
        return microphone();
    }
    let _ = answered.await;
    microphone()
}

pub(crate) fn is_accessibility_trusted() -> bool {
    // SAFETY: takes nothing and never prompts.
    unsafe { AXIsProcessTrusted() }
}

pub(crate) fn accessibility() -> Permission {
    if is_accessibility_trusted() {
        Permission::Granted
    } else {
        Permission::Denied
    }
}

/// Shows the system's request to allow Claude Manager in Accessibility, when not allowed yet.
pub(crate) fn request_accessibility() -> Permission {
    // SAFETY: an extern static of ApplicationServices.
    let prompt: &CFString = unsafe { kAXTrustedCheckOptionPrompt };
    let options =
        CFDictionary::<CFString, CFBoolean>::from_slices(&[prompt], &[CFBoolean::new(true)]);
    // SAFETY: the option dictionary maps the documented key to a CFBoolean.
    let is_trusted = unsafe { AXIsProcessTrustedWithOptions(Some(options.as_opaque())) };
    if is_trusted {
        Permission::Granted
    } else {
        Permission::Denied
    }
}
