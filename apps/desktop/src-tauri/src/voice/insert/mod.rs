//! Filling in the result. The app's own composer gets it as an event (`voice://insert`);
//! another app gets it pasted: brought back to the front if it left, then the clipboard
//! saved, the text written marked transient, Cmd+V or Ctrl+V posted, and about 750 ms later
//! the clipboard put back if nobody changed it since and it could be copied whole. Nothing is
//! pasted into a password field (macOS Secure Input) or an elevated window (Windows UIPI): the
//! capsule shows the text. The paste runs off the session's task; the session gives up on it
//! after [`INSERT_LIMIT`], and from then on it writes and posts nothing.
//!
//! Touches the clipboard and posts keys, so only the decisions (`restore`, `formats`, the
//! macOS key lookup and markers) have automatic tests; see `docs/voice-input.md` 〈驗證〉 for
//! the checks on a real computer.

#[cfg(any(windows, test))]
mod formats;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod windows;

use std::time::Duration;

use super::state::Reason;

#[cfg(target_os = "macos")]
pub(crate) use self::mac::{AppTarget, frontmost, give_focus_back, paste};
#[cfg(windows)]
pub(crate) use self::windows::{AppTarget, frontmost, give_focus_back, paste};

/// How long the target app gets to read the clipboard before it is put back.
pub(crate) const RESTORE_AFTER: Duration = Duration::from_millis(750);
/// How long the target app gets to come back to the front.
pub(crate) const BRING_BACK_WAIT: Duration = Duration::from_millis(500);
/// How long a paste may take before the session shows the text to copy instead.
pub(crate) const INSERT_LIMIT: Duration = Duration::from_secs(5);

/// Where a recording's text goes.
#[derive(Debug)]
pub(crate) enum Target {
    /// The chat composer in the main window; `tab` from `voice_toggle`.
    Composer { tab: Option<String> },
    /// `None` when no app was in front.
    App(Option<AppTarget>),
}

/// What to do with the clipboard after the paste.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Restore {
    /// The person keeps the result there (`restoreClipboard` off).
    Keep,
    /// Something else wrote the clipboard since: theirs, not ours to replace.
    Leave,
    Put,
}

/// `written`: the clipboard's change count (macOS) or sequence number (Windows) right after
/// writing the result; `now`: the same after the wait.
pub(crate) fn restore(restores: bool, written: i64, now: i64) -> Restore {
    if !restores {
        Restore::Keep
    } else if written == now {
        Restore::Put
    } else {
        Restore::Leave
    }
}

/// Why a paste did not happen, for the capsule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    SecureInput,
    #[cfg_attr(not(windows), allow(dead_code))]
    Elevated,
    Gone,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    NoAccessibility,
    Failed,
}

impl Refusal {
    pub(crate) fn reason(self) -> Reason {
        match self {
            Self::SecureInput => Reason::SecureInput,
            Self::Elevated => Reason::ElevatedTarget,
            Self::Gone => Reason::TargetGone,
            Self::NoAccessibility => Reason::AccessibilityDenied,
            Self::Failed => Reason::PasteFailed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puts_the_clipboard_back_only_if_it_is_still_ours() {
        assert_eq!(restore(true, 41, 41), Restore::Put);
        // A clipboard manager or the person copied something in between.
        assert_eq!(restore(true, 41, 42), Restore::Leave);
        assert_eq!(restore(false, 41, 41), Restore::Keep);
        assert_eq!(restore(false, 41, 42), Restore::Keep);
    }

    #[test]
    fn every_refusal_has_its_reason() {
        assert_eq!(Refusal::SecureInput.reason(), Reason::SecureInput);
        assert_eq!(Refusal::Elevated.reason(), Reason::ElevatedTarget);
        assert_eq!(Refusal::Gone.reason(), Reason::TargetGone);
        assert_eq!(
            Refusal::NoAccessibility.reason(),
            Reason::AccessibilityDenied
        );
        assert_eq!(Refusal::Failed.reason(), Reason::PasteFailed);
    }
}
