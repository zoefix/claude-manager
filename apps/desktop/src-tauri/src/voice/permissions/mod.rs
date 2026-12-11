//! The microphone and Accessibility permissions voice input needs. Nothing here asks the
//! person at launch: only a recording or a press of 「授權」 does (`docs/voice-input.md`
//! 〈權限〉).

#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "macos")]
pub(crate) use self::mac::{
    accessibility, is_accessibility_trusted, microphone, request_accessibility, request_microphone,
};
#[cfg(windows)]
pub(crate) use self::windows::{
    accessibility, is_accessibility_trusted, microphone, request_accessibility, request_microphone,
};
