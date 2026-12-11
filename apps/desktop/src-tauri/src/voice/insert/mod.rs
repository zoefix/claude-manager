//! Filling in the result. The app's own composer gets it as an event (`voice://insert`);
//! another app gets it pasted the way OpenLess pastes (`docs/voice-input.md` 〈填入其他 App〉):
//! brought back to the front if it left, the clipboard saved, the text written as plain text
//! with our marker, a bare Cmd+V or Ctrl+V posted, and about 750 ms later the clipboard put
//! back if it still holds exactly what we wrote and could be copied whole. Nothing is pasted
//! into a password field (macOS Secure Input) or an elevated window (Windows UIPI): the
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
/// How long the target app gets to come back to the front (Windows; macOS asks again in
/// steps, see `mac::bring_back`).
#[cfg(windows)]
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

/// `is_ours`: the clipboard still holds exactly what we wrote: the same change count (macOS)
/// or sequence number (Windows) as right after writing, our marker's token and the text.
pub(crate) fn restore(restores: bool, is_ours: bool) -> Restore {
    if !restores {
        Restore::Keep
    } else if is_ours {
        Restore::Put
    } else {
        Restore::Leave
    }
}

/// Our own clipboard type, holding a token new for every paste: with the change count it tells
/// our write from anyone else's, as OpenLess's marker does for it.
pub(crate) const MARKER: &str = "dev.zoe.claude-manager.voice-paste";

/// A token for [`MARKER`], new for every paste.
pub(crate) fn new_token() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Whether the clipboard still holds exactly our write. `written`/`now`: the change count or
/// sequence number right after writing and now; `token`/`text`: what we wrote;
/// `marker`/`held`: what the clipboard holds now.
pub(crate) fn is_ours(
    written: i64,
    now: i64,
    token: &str,
    marker: Option<&str>,
    text: &str,
    held: Option<&str>,
) -> bool {
    written == now && marker == Some(token) && held == Some(text)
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
        assert_eq!(restore(true, true), Restore::Put);
        // A clipboard manager or the person copied something in between.
        assert_eq!(restore(true, false), Restore::Leave);
        assert_eq!(restore(false, true), Restore::Keep);
        assert_eq!(restore(false, false), Restore::Keep);
    }

    #[test]
    fn the_clipboard_is_ours_only_with_the_count_the_token_and_the_text() {
        let token = new_token();
        let ours = |written, now, marker: Option<&str>, held: Option<&str>| {
            is_ours(written, now, &token, marker, "hello", held)
        };
        assert!(ours(41, 41, Some(&token), Some("hello")));
        // Someone wrote since, even the same words.
        assert!(!ours(41, 42, Some(&token), Some("hello")));
        // Written between our write and our reading of the count: no marker, or another one.
        assert!(!ours(41, 41, None, Some("hello")));
        assert!(!ours(41, 41, Some(&new_token()), Some("hello")));
        assert!(!ours(41, 41, Some(&token), Some("other")));
        assert!(!ours(41, 41, Some(&token), None));
        assert_ne!(token, new_token());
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
