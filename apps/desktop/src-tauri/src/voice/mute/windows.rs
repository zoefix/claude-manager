//! Windows: the default playback endpoint's mute through `IAudioEndpointVolume`, as OpenLess
//! mutes it. The endpoint is kept by its id, so the one muted is the one put back even if the
//! default changed in between.
#![allow(unsafe_code)]

use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize,
};
use windows::core::HSTRING;

use super::control::{Applied, Output};
use super::record::Record;

#[derive(Default)]
pub(super) struct Endpoint;

impl Output for Endpoint {
    fn plan(&self) -> Result<Option<Record>, String> {
        with_com(|| {
            let enumerator = enumerator()?;
            // SAFETY: a live enumerator and plain values.
            let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
                .map_err(|error| format!("no default output device: {error}"))?;
            // SAFETY: a live device; the string it gives is freed below, once read.
            let id = unsafe { device.GetId() }
                .map_err(|error| format!("the output device has no id: {error}"))?;
            // SAFETY: GetId's nul-terminated string, alive until freed right after.
            let read = unsafe { id.to_string() };
            // SAFETY: GetId's allocation, ours to free once.
            unsafe { CoTaskMemFree(Some(id.0.cast_const().cast())) };
            let device_id = read.map_err(|error| format!("unreadable device id: {error}"))?;
            // SAFETY: a live device and a standard interface.
            let volume: IAudioEndpointVolume = unsafe { device.Activate(CLSCTX_ALL, None) }
                .map_err(|error| format!("no volume control: {error}"))?;
            // SAFETY: a live volume control.
            let is_muted = unsafe { volume.GetMute() }
                .map_err(|error| format!("could not read the mute: {error}"))?
                .as_bool();
            Ok((!is_muted).then(|| Record {
                device: device_id,
                elements: Vec::new(),
            }))
        })
    }

    fn set(&self, record: &Record, is_muted: bool) -> Result<Applied, String> {
        with_com(|| {
            let enumerator = enumerator()?;
            // SAFETY: a live enumerator and a nul-terminated id.
            let Ok(device) = (unsafe { enumerator.GetDevice(&HSTRING::from(&*record.device)) })
            else {
                return Ok(Applied::Gone);
            };
            // An endpoint unplugged since cannot be activated.
            // SAFETY: a live device and a standard interface.
            let Ok(volume) = (unsafe { device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) })
            else {
                return Ok(Applied::Gone);
            };
            // SAFETY: a live volume control; no event context.
            unsafe { volume.SetMute(is_muted, std::ptr::null()) }
                .map_err(|error| format!("could not set the mute: {error}"))?;
            Ok(Applied::Done)
        })
    }
}

fn enumerator() -> Result<IMMDeviceEnumerator, String> {
    // SAFETY: COM is initialized on this thread by `with_com`.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
        .map_err(|error| format!("no audio device enumerator: {error}"))
}

/// Runs `work` with COM usable on this thread: the session's worker, the main thread at quit,
/// or whichever thread panicked. A thread already in another apartment keeps it.
fn with_com<T>(work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    // SAFETY: plain values; balanced below when it succeeded.
    let is_ours = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let result = work();
    if is_ours {
        // SAFETY: balances the successful CoInitializeEx; `work`'s interfaces are released.
        unsafe { CoUninitialize() };
    }
    result
}
