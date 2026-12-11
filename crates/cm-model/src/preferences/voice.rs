//! Voice input settings (`docs/voice-input.md`, 〈設定〉). The API keys are not here: they
//! live in the keychain under `voice:asr` and `voice:llm`.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::validation::{ParseEnumError, ValidationError};

mod hotkey;
mod services;
mod styles;

pub use hotkey::{
    VOICE_MAC_MODIFIERS, VOICE_NAMED_KEYS, VOICE_SINGLE_MODIFIER_KEYS, VOICE_WINDOWS_MODIFIERS,
    VoiceHotkey, VoiceHotkeyKind,
};
pub use services::{
    VOICE_ANTHROPIC_BASE_URL, VOICE_ASR_ENDPOINT, VOICE_ASR_RESOURCE_ID, VOICE_ASR_RESOURCE_IDS,
    VOICE_OPENAI_BASE_URL, VoiceAsr, VoiceLlm, VoiceLlmProtocol, VoiceProxy, VoiceTemperature,
};
pub use styles::{VOICE_STYLE_LIGHT, VOICE_STYLE_PROMPT, VOICE_STYLE_RAW, VoiceStyle};

pub const MAX_GLOSSARY_TERMS: usize = 200;
const MAX_TERM_CHARS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct VoicePreferences {
    /// Off: no hotkey and no microphone button.
    pub enabled: bool,
    pub hotkey: VoiceHotkey,
    pub mode: VoiceMode,
    pub asr: VoiceAsr,
    pub llm: VoiceLlm,
    /// The built-in styles first unless moved; 1–30, ids unique.
    pub styles: Vec<VoiceStyle>,
    /// The id of the style `voice.finish` uses when it names none.
    pub active_style: String,
    /// Terms to recognize and keep as written: recognition hot words and words the polish
    /// must spell this way. At most 200, each 1–64 characters on one line.
    pub glossary: Vec<String>,
    pub output_language: VoiceOutputLanguage,
    pub proxy: VoiceProxy,
    /// Put back what the clipboard held after pasting into another app.
    pub restore_clipboard: bool,
    /// Sounds when recording starts and ends.
    pub sounds: bool,
    /// The floating capsule showing what is heard.
    pub show_capsule: bool,
    /// Other sound muted while the microphone records: the default output device's mute
    /// switch, put back as it was when recording stops.
    pub mute_while_recording: bool,
}

impl Default for VoicePreferences {
    fn default() -> Self {
        Self {
            enabled: false,
            hotkey: VoiceHotkey::default(),
            mode: VoiceMode::Auto,
            asr: VoiceAsr::default(),
            llm: VoiceLlm::default(),
            styles: VoiceStyle::builtin(),
            active_style: VOICE_STYLE_PROMPT.to_owned(),
            glossary: Vec::new(),
            output_language: VoiceOutputLanguage::App,
            proxy: VoiceProxy::Direct,
            restore_clipboard: true,
            sounds: true,
            show_capsule: true,
            mute_while_recording: true,
        }
    }
}

impl VoicePreferences {
    /// What a client sent, tidied before it is checked: missing built-in styles back, an
    /// emptied built-in prompt restored, glossary terms trimmed with blanks and repeats gone,
    /// and a vanished active style replaced by 「程式提示詞」.
    #[must_use]
    pub fn normalized(mut self) -> Self {
        styles::normalize(&mut self.styles);
        let mut terms: Vec<String> = Vec::with_capacity(self.glossary.len());
        for term in self.glossary.drain(..) {
            let term = term.trim();
            if !term.is_empty() && !terms.iter().any(|kept| kept == term) {
                terms.push(term.to_owned());
            }
        }
        self.glossary = terms;
        if !self
            .styles
            .iter()
            .any(|style| style.id == self.active_style)
        {
            VOICE_STYLE_PROMPT.clone_into(&mut self.active_style);
        }
        self
    }

    pub fn validate(&self) -> Result<(), ValidationError> {
        self.hotkey.validate()?;
        self.asr.validate()?;
        self.llm.validate()?;
        styles::validate(&self.styles, &self.active_style)?;
        let is_glossary_valid = self.glossary.len() <= MAX_GLOSSARY_TERMS
            && self.glossary.iter().enumerate().all(|(index, term)| {
                (1..=MAX_TERM_CHARS).contains(&term.chars().count())
                    && term.trim() == term
                    && !term.chars().any(char::is_control)
                    && !self.glossary[..index].contains(term)
            });
        if !is_glossary_valid {
            return Err(ValidationError::Preference("voice.glossary"));
        }
        Ok(())
    }

    /// The style `id` names, or the active one.
    pub fn style(&self, id: Option<&str>) -> Option<&VoiceStyle> {
        let id = id.unwrap_or(&self.active_style);
        self.styles.iter().find(|style| style.id == id)
    }
}

string_enum!(
    /// How the hotkey records: by itself (a quick press toggles, holding talks), toggling,
    /// or only while held.
    VoiceMode("voice mode") {
        Auto => "auto",
        Toggle => "toggle",
        Hold => "hold",
    }
);

string_enum!(
    /// The language and script polished text is written in; `app` follows the app's language.
    VoiceOutputLanguage("voice output language") {
        App => "app",
        En => "en",
        ZhTw => "zh-TW",
        ZhCn => "zh-CN",
        Ja => "ja",
    }
);

string_enum!(
    /// Which service a voice key is for.
    VoicePart("voice part") {
        Asr => "asr",
        Llm => "llm",
    }
);

impl VoicePart {
    /// The keychain account holding the key.
    pub fn keychain_account(self) -> &'static str {
        match self {
            Self::Asr => "voice:asr",
            Self::Llm => "voice:llm",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Preferences;

    #[test]
    fn starts_off_with_the_products_defaults() {
        let voice = Preferences::default().voice;
        assert!(!voice.enabled);
        assert_eq!(voice.mode, VoiceMode::Auto);
        assert_eq!(voice.active_style, VOICE_STYLE_PROMPT);
        assert_eq!(voice.styles.len(), 3);
        assert_eq!(voice.asr.resource_id, VOICE_ASR_RESOURCE_ID);
        assert_eq!(voice.asr.endpoint, VOICE_ASR_ENDPOINT);
        assert_eq!(voice.llm.protocol, VoiceLlmProtocol::Openai);
        assert_eq!(voice.llm.max_tokens, 4096);
        assert_eq!(voice.llm.timeout_secs, 30);
        assert_eq!(voice.proxy, VoiceProxy::Direct);
        assert_eq!(voice.output_language, VoiceOutputLanguage::App);
        assert!(voice.restore_clipboard && voice.sounds && voice.show_capsule);
        assert!(voice.mute_while_recording);
        assert!(voice.validate().is_ok());
        assert_eq!(voice.clone().normalized(), voice);
        let wire = serde_json::to_value(&voice).unwrap();
        assert_eq!(wire["llm"]["temperature"], serde_json::json!(0.3_f32));
        assert_eq!(wire["outputLanguage"], "app");
        assert_eq!(wire["muteWhileRecording"], true);
        assert_eq!(wire["styles"][0]["isBuiltin"], true);
    }

    #[test]
    fn preferences_saved_before_voice_input_take_the_defaults() {
        let saved: Preferences = serde_json::from_str(r#"{"menuBar":false}"#).unwrap();
        assert_eq!(saved.voice, VoicePreferences::default());
        let partial: Preferences =
            serde_json::from_str(r#"{"voice":{"enabled":true,"llm":{"model":"m1"}}}"#).unwrap();
        assert!(partial.voice.enabled);
        assert_eq!(partial.voice.llm.model, "m1");
        assert_eq!(partial.voice.llm.max_tokens, 4096);
        assert_eq!(partial.voice.styles.len(), 3);
        assert!(partial.validate().is_ok());
        // Saved before the mute switch existed: it is on, as for a new install.
        let before_mute: Preferences = serde_json::from_str(
            r#"{"voice":{"enabled":true,"restoreClipboard":false,"sounds":false}}"#,
        )
        .unwrap();
        assert!(before_mute.voice.mute_while_recording);
        assert!(!before_mute.voice.restore_clipboard && !before_mute.voice.sounds);
        let off: Preferences =
            serde_json::from_str(r#"{"voice":{"muteWhileRecording":false}}"#).unwrap();
        assert!(!off.voice.mute_while_recording);
        assert!(
            serde_json::from_str::<Preferences>(r#"{"voice":{"muteWhileRecording":"yes"}}"#)
                .is_err()
        );
    }

    #[test]
    fn tidies_the_glossary_and_the_active_style() {
        let voice = VoicePreferences {
            glossary: vec![
                " Tauri ".into(),
                String::new(),
                "Tauri".into(),
                "火山引擎".into(),
            ],
            active_style: "gone".into(),
            styles: Vec::new(),
            ..VoicePreferences::default()
        }
        .normalized();
        assert_eq!(voice.glossary, ["Tauri", "火山引擎"]);
        assert_eq!(voice.active_style, VOICE_STYLE_PROMPT);
        assert_eq!(voice.styles, VoiceStyle::builtin());
        assert!(voice.validate().is_ok());
    }

    #[test]
    fn refuses_a_glossary_too_long_or_with_odd_terms() {
        let with = |glossary: Vec<String>| VoicePreferences {
            glossary,
            ..VoicePreferences::default()
        };
        let many: Vec<String> = (0..=MAX_GLOSSARY_TERMS)
            .map(|index| format!("t{index}"))
            .collect();
        assert!(with(many[..MAX_GLOSSARY_TERMS].to_vec()).validate().is_ok());
        assert!(with(many).validate().is_err());
        assert!(
            with(vec!["x".repeat(MAX_TERM_CHARS + 1)])
                .validate()
                .is_err()
        );
        assert!(with(vec!["two\nlines".into()]).validate().is_err());
        assert!(with(vec![" padded".into()]).validate().is_err());
        assert!(with(vec!["same".into(), "same".into()]).validate().is_err());
    }

    #[test]
    fn finds_the_named_style_or_the_active_one() {
        let voice = VoicePreferences {
            active_style: VOICE_STYLE_LIGHT.into(),
            ..VoicePreferences::default()
        };
        assert_eq!(voice.style(None).unwrap().id, VOICE_STYLE_LIGHT);
        assert!(voice.style(Some(VOICE_STYLE_RAW)).unwrap().is_raw());
        assert!(voice.style(Some("nope")).is_none());
    }

    #[test]
    fn keys_live_in_their_own_keychain_accounts() {
        assert_eq!(VoicePart::Asr.keychain_account(), "voice:asr");
        assert_eq!(VoicePart::Llm.keychain_account(), "voice:llm");
        assert_eq!(serde_json::to_value(VoicePart::Llm).unwrap(), "llm");
    }
}
