//! The part of `Preferences.voice` the shell acts on.

use cm_model::{VoiceMode, VoicePreferences};

use super::hotkey::Trigger;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Settings {
    pub(crate) is_enabled: bool,
    pub(crate) trigger: Trigger,
    pub(crate) mode: VoiceMode,
    pub(crate) restores_clipboard: bool,
    pub(crate) has_sounds: bool,
    pub(crate) shows_capsule: bool,
    pub(crate) mutes_output: bool,
}

impl Settings {
    pub(crate) fn of(preferences: &VoicePreferences) -> Self {
        let trigger = Trigger::of(&preferences.hotkey).unwrap_or_else(|| {
            // cm-model accepts both platforms' keys, so a restored backup may name one this
            // computer lacks.
            tracing::warn!(
                key = %preferences.hotkey.key,
                "this computer has no such voice hotkey; using the default"
            );
            Trigger::platform_default()
        });
        Self {
            is_enabled: preferences.enabled,
            trigger,
            mode: preferences.mode,
            restores_clipboard: preferences.restore_clipboard,
            has_sounds: preferences.sounds,
            shows_capsule: preferences.show_capsule,
            mutes_output: preferences.mute_while_recording,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self::of(&VoicePreferences::default())
    }
}

#[cfg(test)]
mod tests {
    use cm_model::{VoiceHotkey, VoiceHotkeyKind};

    use super::*;

    #[test]
    fn starts_off_with_the_platform_default() {
        let settings = Settings::default();
        assert!(!settings.is_enabled);
        assert_eq!(settings.trigger, Trigger::platform_default());
        assert_eq!(settings.mode, VoiceMode::Auto);
        assert!(settings.restores_clipboard && settings.has_sounds && settings.shows_capsule);
        assert!(settings.mutes_output);
    }

    #[test]
    fn a_key_this_computer_lacks_falls_back_to_the_default() {
        let mut preferences = VoicePreferences::default();
        let missing = if cfg!(windows) { "Fn" } else { "F24" };
        preferences.hotkey = VoiceHotkey {
            kind: VoiceHotkeyKind::Single,
            key: missing.to_owned(),
            modifiers: Vec::new(),
        };
        assert_eq!(
            Settings::of(&preferences).trigger,
            Trigger::platform_default()
        );
    }
}
