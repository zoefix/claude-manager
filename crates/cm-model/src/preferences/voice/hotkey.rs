//! The voice input hotkey, in names the desktop shell maps to the platform's keys
//! (`docs/voice-input.md`, 〈快捷鍵的鍵名〉). Validation accepts both platforms' names so
//! settings restored from the other platform still load; the shell treats a key it has no
//! mapping for as the platform default.

use serde::{Deserialize, Serialize};

use crate::validation::ValidationError;

/// Modifier keys that can be the whole hotkey on their own, told apart by side. The Mac's,
/// then Windows'.
pub const VOICE_SINGLE_MODIFIER_KEYS: &[&str] = &[
    "LeftOption",
    "RightOption",
    "LeftCommand",
    "RightCommand",
    "LeftControl",
    "RightControl",
    "LeftShift",
    "RightShift",
    "Fn",
    "RightAlt",
];

/// Named keys that are not modifiers. Letters `A`–`Z`, digits `0`–`9` and `F1`–`F24` count
/// too. `Escape` is missing on purpose: it cancels a recording.
pub const VOICE_NAMED_KEYS: &[&str] = &[
    "Space",
    "Tab",
    "Enter",
    "Backspace",
    "Delete",
    "Insert",
    "Home",
    "End",
    "PageUp",
    "PageDown",
    "ArrowUp",
    "ArrowDown",
    "ArrowLeft",
    "ArrowRight",
    "Minus",
    "Equal",
    "LeftBracket",
    "RightBracket",
    "Backslash",
    "Semicolon",
    "Quote",
    "Comma",
    "Period",
    "Slash",
    "Backquote",
    "PrintScreen",
    "ScrollLock",
    "Pause",
];

/// Modifiers of a combination on the Mac.
pub const VOICE_MAC_MODIFIERS: &[&str] = &["command", "option", "control", "shift"];
/// Modifiers of a combination on Windows.
pub const VOICE_WINDOWS_MODIFIERS: &[&str] = &["ctrl", "alt", "shift", "win"];

/// A single key, or one or more modifiers held with a key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct VoiceHotkey {
    pub kind: VoiceHotkeyKind,
    /// A name from [`VOICE_SINGLE_MODIFIER_KEYS`] (single keys only), [`VOICE_NAMED_KEYS`],
    /// `A`–`Z`, `0`–`9` or `F1`–`F24`.
    pub key: String,
    /// Empty for a single key; one platform's names for a combination.
    #[serde(default)]
    pub modifiers: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum VoiceHotkeyKind {
    Single,
    Combo,
}

impl Default for VoiceHotkey {
    /// Right Option on the Mac, right Ctrl on Windows.
    fn default() -> Self {
        let key = if cfg!(windows) {
            "RightControl"
        } else {
            "RightOption"
        };
        Self {
            kind: VoiceHotkeyKind::Single,
            key: key.to_owned(),
            modifiers: Vec::new(),
        }
    }
}

impl VoiceHotkey {
    pub fn validate(&self) -> Result<(), ValidationError> {
        let is_valid = match self.kind {
            VoiceHotkeyKind::Single => {
                self.modifiers.is_empty()
                    && (VOICE_SINGLE_MODIFIER_KEYS.contains(&self.key.as_str())
                        || is_plain_key(&self.key))
            }
            VoiceHotkeyKind::Combo => is_plain_key(&self.key) && are_modifiers(&self.modifiers),
        };
        if is_valid {
            Ok(())
        } else {
            Err(ValidationError::Preference("voice.hotkey"))
        }
    }
}

/// A key that is not a modifier.
pub fn is_plain_key(name: &str) -> bool {
    if VOICE_NAMED_KEYS.contains(&name) {
        return true;
    }
    match name.as_bytes() {
        [byte] => byte.is_ascii_uppercase() || byte.is_ascii_digit(),
        [b'F', digits @ ..] if (1..=2).contains(&digits.len()) && digits[0] != b'0' => {
            std::str::from_utf8(digits)
                .ok()
                .and_then(|digits| digits.parse::<u8>().ok())
                .is_some_and(|number| (1..=24).contains(&number))
        }
        _ => false,
    }
}

/// One to four modifiers of one platform, none twice.
fn are_modifiers(modifiers: &[String]) -> bool {
    let is_all_of = |names: &[&str]| {
        modifiers
            .iter()
            .all(|modifier| names.contains(&modifier.as_str()))
    };
    let is_unique = modifiers
        .iter()
        .enumerate()
        .all(|(index, modifier)| !modifiers[..index].contains(modifier));
    (1..=4).contains(&modifiers.len())
        && is_unique
        && (is_all_of(VOICE_MAC_MODIFIERS) || is_all_of(VOICE_WINDOWS_MODIFIERS))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hotkey(kind: VoiceHotkeyKind, key: &str, modifiers: &[&str]) -> VoiceHotkey {
        VoiceHotkey {
            kind,
            key: key.to_owned(),
            modifiers: modifiers.iter().map(|&name| name.to_owned()).collect(),
        }
    }

    #[test]
    fn defaults_to_the_right_modifier_of_the_platform() {
        let default = VoiceHotkey::default();
        assert_eq!(default.kind, VoiceHotkeyKind::Single);
        let expected = if cfg!(windows) {
            "RightControl"
        } else {
            "RightOption"
        };
        assert_eq!(default.key, expected);
        assert!(default.validate().is_ok());
        assert_eq!(
            serde_json::to_value(hotkey(VoiceHotkeyKind::Combo, "Space", &["option"])).unwrap(),
            serde_json::json!({"kind": "combo", "key": "Space", "modifiers": ["option"]})
        );
    }

    #[test]
    fn accepts_single_keys_and_combinations_of_either_platform() {
        for valid in [
            hotkey(VoiceHotkeyKind::Single, "Fn", &[]),
            hotkey(VoiceHotkeyKind::Single, "RightAlt", &[]),
            hotkey(VoiceHotkeyKind::Single, "F13", &[]),
            hotkey(VoiceHotkeyKind::Single, "F24", &[]),
            hotkey(VoiceHotkeyKind::Combo, "Space", &["command", "shift"]),
            hotkey(
                VoiceHotkeyKind::Combo,
                "D",
                &["ctrl", "alt", "shift", "win"],
            ),
            hotkey(VoiceHotkeyKind::Combo, "9", &["option"]),
        ] {
            assert!(valid.validate().is_ok(), "{valid:?}");
        }
    }

    #[test]
    fn refuses_keys_outside_the_vocabulary() {
        for invalid in [
            hotkey(VoiceHotkeyKind::Single, "Escape", &[]),
            hotkey(VoiceHotkeyKind::Single, "F25", &[]),
            hotkey(VoiceHotkeyKind::Single, "F0", &[]),
            hotkey(VoiceHotkeyKind::Single, "F01", &[]),
            hotkey(VoiceHotkeyKind::Single, "a", &[]),
            hotkey(VoiceHotkeyKind::Single, "", &[]),
            hotkey(VoiceHotkeyKind::Single, "RightOption", &["shift"]),
            hotkey(VoiceHotkeyKind::Combo, "Space", &[]),
            hotkey(VoiceHotkeyKind::Combo, "RightOption", &["command"]),
            hotkey(VoiceHotkeyKind::Combo, "Space", &["command", "ctrl"]),
            hotkey(VoiceHotkeyKind::Combo, "Space", &["shift", "shift"]),
            hotkey(VoiceHotkeyKind::Combo, "Space", &["Command"]),
        ] {
            assert!(invalid.validate().is_err(), "{invalid:?}");
        }
    }
}
