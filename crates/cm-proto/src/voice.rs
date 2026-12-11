//! Voice input (`docs/voice-input.md`): the app records, the daemon recognizes the speech and
//! polishes the text. Keys go only from clients to the daemon, never back.

use std::fmt;

pub use cm_model::VoicePart;
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The most PCM bytes one `voice.audio` carries, once decoded: about two seconds.
pub const MAX_VOICE_CHUNK_BYTES: usize = 64 * 1024;
/// The most text `voice.polish` takes, in bytes.
pub const MAX_VOICE_POLISH_BYTES: usize = 64 * 1024;

/// Parameters of `voice.start`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartVoice {
    /// A UUID the app made for this recording.
    pub session: String,
}

/// Parameters of `voice.audio`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VoiceAudio {
    pub session: String,
    /// 0 for the first chunk, then one more each time; no gaps, no repeats.
    pub seq: u32,
    /// Base64 of PCM16 little-endian, 16 kHz, mono; at most [`MAX_VOICE_CHUNK_BYTES`]
    /// decoded, an even number of bytes.
    pub pcm: String,
}

impl fmt::Debug for VoiceAudio {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("VoiceAudio")
            .field("session", &self.session)
            .field("seq", &self.seq)
            .field("pcm", &format_args!("<{} base64 bytes>", self.pcm.len()))
            .finish()
    }
}

/// Parameters of `voice.finish`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FinishVoice {
    pub session: String,
    /// A style's id; the active style when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub style: Option<String>,
}

/// Parameters of `voice.cancel`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VoiceTarget {
    pub session: String,
}

/// Parameters of `voice.polish`: text to polish as if it had been spoken.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PolishVoice {
    /// At most [`MAX_VOICE_POLISH_BYTES`].
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub style: Option<String>,
}

impl fmt::Debug for PolishVoice {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PolishVoice")
            .field("text", &format_args!("<{} bytes>", self.text.len()))
            .field("style", &self.style)
            .finish()
    }
}

/// Parameters of `voice.test`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TestVoice {
    pub part: VoicePart,
}

/// Parameters of `voice.setKey`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetVoiceKey {
    pub part: VoicePart,
    /// The new key, or `null` to delete the stored one. 1–4096 bytes without spaces or
    /// control characters, surrounding spaces dropped. Required, so that leaving it out
    /// never deletes a key.
    #[serde(deserialize_with = "Option::deserialize")]
    pub key: Option<VoiceKey>,
}

/// An API key on its way from a client to the daemon. Never sent the other way.
#[derive(Clone)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(type = "string"))]
pub struct VoiceKey(SecretString);

impl VoiceKey {
    pub fn new(value: impl Into<String>) -> Self {
        Self(SecretString::from(value.into()))
    }

    pub fn expose(&self) -> &str {
        self.0.expose_secret()
    }
}

impl fmt::Debug for VoiceKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("VoiceKey(..)")
    }
}

impl Serialize for VoiceKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0.expose_secret())
    }
}

impl<'de> Deserialize<'de> for VoiceKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::new)
    }
}

/// Result of `voice.finish` and `voice.polish`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct VoiceResult {
    /// What was recognized (for `voice.polish`, the text given).
    pub transcript: String,
    /// What to fill in: the polished text, or the transcript when not polished.
    pub text: String,
    pub is_polished: bool,
    /// Why polishing failed; absent when it worked or the style is 「原文」.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub polish_error: Option<VoicePolishError>,
    /// From `voice.finish` until the final transcript; 0 for `voice.polish`.
    pub asr_ms: u32,
    /// How long polishing took; 0 when it was skipped.
    pub polish_ms: u32,
}

/// Why the text came back unpolished.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum VoicePolishError {
    /// No model, or no key for the language model.
    NotConfigured,
    /// The keychain did not give out the key.
    KeychainFailed,
    /// The service refused the key (HTTP 401/403).
    AuthFailed,
    /// Rate limit, quota or balance (HTTP 402/429).
    QuotaExceeded,
    /// No connection: name lookup, connect, TLS, the proxy.
    Unreachable,
    /// No first words within `llm.timeoutSecs`, or 20 seconds without more.
    Timeout,
    /// Any other answer than text: an HTTP error, a malformed stream, a wrong model name.
    ServiceFailed,
    /// The model answered nothing usable once its thinking and lead-in were taken away.
    EmptyOutput,
}

/// Result of `voice.test`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct VoiceTest {
    #[serde(rename = "ok")]
    pub is_ok: bool,
    /// On failure, why, in the app's language; for `llm`, the polished sample once it worked.
    pub message: String,
    /// How long the attempt took, until it ended either way.
    pub latency_ms: u32,
}

/// Result of `voice.status` and `voice.setKey`: whether each key is stored, never the keys;
/// and the built-in styles' shipped texts in the app's current language, which an unedited
/// built-in style (stored `prompt: ""`) uses. The app shows them and tells an edited style
/// from one that follows them; sending `prompt: ""` restores one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct VoiceStatus {
    pub has_asr_key: bool,
    pub has_llm_key: bool,
    /// `prompt`, `light` and `raw` in their order; `raw`'s prompt is empty.
    pub builtin_styles: Vec<VoiceBuiltinStyle>,
}

impl VoiceStatus {
    pub fn new(has_asr_key: bool, has_llm_key: bool, language: cm_model::Language) -> Self {
        Self {
            has_asr_key,
            has_llm_key,
            builtin_styles: cm_model::VoiceStyle::builtin()
                .into_iter()
                .map(|style| VoiceBuiltinStyle {
                    prompt: cm_model::VoiceStyle::builtin_prompt(&style.id, language)
                        .unwrap_or_default()
                        .to_owned(),
                    id: style.id,
                })
                .collect(),
        }
    }
}

/// A built-in style's shipped text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct VoiceBuiltinStyle {
    pub id: String,
    pub prompt: String,
}

/// Parameters of `voice.models`: the form's protocol and address, which may not be saved yet.
/// The stored language model key is used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ListVoiceModels {
    pub protocol: cm_model::VoiceLlmProtocol,
    /// Empty means the protocol's own service, as in the settings.
    #[serde(default)]
    pub base_url: String,
}

/// Result of `voice.models`: the chat models the service lists, at most 2,000.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct VoiceModels {
    /// Newest first when the service dates them, then by id; embedding, speech, image and
    /// moderation models left out.
    pub models: Vec<VoiceModel>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct VoiceModel {
    /// What `llm.model` is set to.
    pub id: String,
    /// A display name when the service gives one other than the id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub owned_by: Option<String>,
    /// Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional, type = "number"))]
    pub created: Option<i64>,
}

/// Event `voice.partial`: the transcript so far.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct VoicePartial {
    pub session: String,
    /// Everything recognized so far, not only what is new.
    pub text: String,
    /// The final transcript, after the last audio.
    pub is_final: bool,
}

/// Event `voice.polishing`: the polished text so far, at most about ten a second.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct VoicePolishing {
    pub session: String,
    pub text: String,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn results_use_the_designed_field_names() {
        let result = VoiceResult {
            transcript: "嗯 修一下".into(),
            text: "修一下。".into(),
            is_polished: true,
            polish_error: None,
            asr_ms: 420,
            polish_ms: 900,
        };
        assert_eq!(
            serde_json::to_value(&result).unwrap(),
            json!({"transcript": "嗯 修一下", "text": "修一下。", "isPolished": true,
                   "asrMs": 420, "polishMs": 900})
        );
        let unpolished = VoiceResult {
            is_polished: false,
            polish_error: Some(VoicePolishError::Timeout),
            ..result
        };
        assert_eq!(
            serde_json::to_value(&unpolished).unwrap()["polishError"],
            "timeout"
        );
        let test = VoiceTest {
            is_ok: true,
            message: String::new(),
            latency_ms: 812,
        };
        assert_eq!(
            serde_json::to_value(&test).unwrap(),
            json!({"ok": true, "message": "", "latencyMs": 812})
        );
        let status =
            serde_json::to_value(VoiceStatus::new(true, false, cm_model::Language::En)).unwrap();
        assert_eq!(status["hasAsrKey"], true);
        assert_eq!(status["hasLlmKey"], false);
        let builtin = status["builtinStyles"].as_array().unwrap();
        let ids: Vec<&str> = builtin
            .iter()
            .map(|style| style["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["prompt", "light", "raw"]);
        assert!(
            builtin[0]["prompt"]
                .as_str()
                .unwrap()
                .contains("coding agent")
        );
        assert_eq!(builtin[2]["prompt"], "");
        let taiwan = VoiceStatus::new(false, false, cm_model::Language::ZhTw);
        assert!(taiwan.builtin_styles[0].prompt.contains("程式設計代理"));
    }

    #[test]
    fn model_lists_leave_out_what_is_unknown() {
        let params: ListVoiceModels =
            serde_json::from_value(json!({"protocol": "anthropic"})).unwrap();
        assert_eq!(params.base_url, "");
        let models = VoiceModels {
            models: vec![
                VoiceModel {
                    id: "deepseek-chat".into(),
                    name: None,
                    owned_by: Some("deepseek".into()),
                    created: None,
                },
                VoiceModel {
                    id: "claude-opus-5-5".into(),
                    name: Some("Claude Opus 5.5".into()),
                    owned_by: None,
                    created: Some(1_780_000_000),
                },
            ],
        };
        assert_eq!(
            serde_json::to_value(&models).unwrap(),
            json!({"models": [
                {"id": "deepseek-chat", "ownedBy": "deepseek"},
                {"id": "claude-opus-5-5", "name": "Claude Opus 5.5", "created": 1_780_000_000}
            ]})
        );
    }

    #[test]
    fn keys_and_audio_stay_out_of_debug_output() {
        let set: SetVoiceKey =
            serde_json::from_value(json!({"part": "llm", "key": "sk-secret"})).unwrap();
        assert_eq!(set.key.as_ref().map(VoiceKey::expose), Some("sk-secret"));
        assert!(!format!("{set:?}").contains("sk-secret"));
        let clear: SetVoiceKey =
            serde_json::from_value(json!({"part": "asr", "key": null})).unwrap();
        assert!(clear.key.is_none());
        assert!(serde_json::from_value::<SetVoiceKey>(json!({"part": "asr"})).is_err());
        let audio: VoiceAudio =
            serde_json::from_value(json!({"session": "s", "seq": 3, "pcm": "AAAA"})).unwrap();
        assert!(!format!("{audio:?}").contains("AAAA"));
        let polish: PolishVoice = serde_json::from_value(json!({"text": "私密"})).unwrap();
        assert!(!format!("{polish:?}").contains("私密"));
    }
}
