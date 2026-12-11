//! The system's own short sounds when recording starts and ends (`sounds`).

use std::time::Duration;

use tauri::{AppHandle, Runtime};

/// How long the start sound is heard: muting other sound waits this long, or it would mute
/// the start sound too. macOS's Tink is silent after about 80 ms; Windows' default beep is
/// longer.
#[cfg(target_os = "macos")]
pub(crate) const START_LENGTH: Duration = Duration::from_millis(300);
#[cfg(not(target_os = "macos"))]
pub(crate) const START_LENGTH: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cue {
    Start,
    Stop,
}

pub(crate) fn play<R: Runtime>(app: &AppHandle<R>, cue: Cue) {
    let scheduled = app.run_on_main_thread(move || system::play(cue));
    if let Err(error) = scheduled {
        tracing::debug!(%error, "could not play a voice sound");
    }
}

#[cfg(target_os = "macos")]
mod system {
    use objc2_app_kit::NSSound;
    use objc2_foundation::NSString;

    use super::Cue;

    pub(super) fn play(cue: Cue) {
        let name = match cue {
            Cue::Start => "Tink",
            Cue::Stop => "Pop",
        };
        if let Some(sound) = NSSound::soundNamed(&NSString::from_str(name)) {
            sound.play();
        }
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod system {
    use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONASTERISK, MB_OK};

    use super::Cue;

    pub(super) fn play(cue: Cue) {
        let sound = match cue {
            Cue::Start => MB_OK,
            Cue::Stop => MB_ICONASTERISK,
        };
        // SAFETY: plays a system sound asynchronously; takes a plain value.
        unsafe { MessageBeep(sound) };
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod system {
    use super::Cue;

    pub(super) fn play(_cue: Cue) {}
}
