//! Where speech is recognized and polished, and the way there. Keys are in the keychain.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::id::ProxyId;
use crate::validation::{ParseEnumError, ValidationError};

/// Volcengine's streaming recognition, the optimized two-way mode.
pub const VOICE_ASR_ENDPOINT: &str = "wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async";
/// Doubao streaming recognition 2.0, billed by the hour: the default resource.
pub const VOICE_ASR_RESOURCE_ID: &str = "volc.seedasr.sauc.duration";
/// The resource ids the recognition documentation names: Doubao streaming recognition 2.0
/// and 1.0, each billed by the hour or by concurrency. Any other well-formed id is accepted
/// too, for resources added later.
pub const VOICE_ASR_RESOURCE_IDS: [&str; 4] = [
    "volc.seedasr.sauc.duration",
    "volc.seedasr.sauc.concurrent",
    "volc.bigasr.sauc.duration",
    "volc.bigasr.sauc.concurrent",
];
pub const VOICE_OPENAI_BASE_URL: &str = "https://api.openai.com/v1";
pub const VOICE_ANTHROPIC_BASE_URL: &str = "https://api.anthropic.com";

const MAX_URL_LEN: usize = 2048;
const MAX_RESOURCE_ID_LEN: usize = 128;
const MAX_MODEL_LEN: usize = 128;
const MAX_TOKENS: std::ops::RangeInclusive<u32> = 1..=65_536;
const TIMEOUT_SECS: std::ops::RangeInclusive<u32> = 5..=300;
const TEMPERATURES: std::ops::RangeInclusive<f32> = 0.0..=2.0;
/// Hosts plain `http`/`ws` may reach: a service on this computer.
const LOCAL_HOSTS: [&str; 3] = ["localhost", "127.0.0.1", "[::1]"];

/// Volcengine streaming speech recognition (`docs/voice-input.md`), with the console's API
/// key (in the keychain, sent as `X-Api-Key`). Fields older versions saved and this one no
/// longer has are dropped on load.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct VoiceAsr {
    /// One of [`VOICE_ASR_RESOURCE_IDS`], or another the console names.
    pub resource_id: String,
    /// `wss://`, or `ws://` to this computer; empty means [`VOICE_ASR_ENDPOINT`].
    pub endpoint: String,
}

impl Default for VoiceAsr {
    fn default() -> Self {
        Self {
            resource_id: VOICE_ASR_RESOURCE_ID.to_owned(),
            endpoint: VOICE_ASR_ENDPOINT.to_owned(),
        }
    }
}

impl VoiceAsr {
    pub fn endpoint(&self) -> &str {
        if self.endpoint.is_empty() {
            VOICE_ASR_ENDPOINT
        } else {
            &self.endpoint
        }
    }

    pub(super) fn validate(&self) -> Result<(), ValidationError> {
        let is_resource_valid = (1..=MAX_RESOURCE_ID_LEN).contains(&self.resource_id.len())
            && self
                .resource_id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'));
        if !is_resource_valid {
            return Err(ValidationError::Preference("voice.asr.resourceId"));
        }
        if !(self.endpoint.is_empty() || is_service_url(&self.endpoint, "wss", "ws")) {
            return Err(ValidationError::Preference("voice.asr.endpoint"));
        }
        Ok(())
    }
}

/// The language model that polishes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct VoiceLlm {
    pub protocol: VoiceLlmProtocol,
    /// `https://`, or `http://` to this computer; empty means the protocol's own service.
    pub base_url: String,
    pub model: String,
    pub temperature: VoiceTemperature,
    pub max_tokens: u32,
    /// Seconds to wait for the first words; after that, 20 seconds without more ends it.
    pub timeout_secs: u32,
}

impl Default for VoiceLlm {
    fn default() -> Self {
        Self {
            protocol: VoiceLlmProtocol::Openai,
            base_url: String::new(),
            model: String::new(),
            temperature: VoiceTemperature::default(),
            max_tokens: 4096,
            timeout_secs: 30,
        }
    }
}

impl VoiceLlm {
    pub fn base_url(&self) -> &str {
        match (self.base_url.is_empty(), self.protocol) {
            (false, _) => &self.base_url,
            (true, VoiceLlmProtocol::Openai) => VOICE_OPENAI_BASE_URL,
            (true, VoiceLlmProtocol::Anthropic) => VOICE_ANTHROPIC_BASE_URL,
        }
    }

    pub(super) fn validate(&self) -> Result<(), ValidationError> {
        if !(self.base_url.is_empty() || is_service_url(&self.base_url, "https", "http")) {
            return Err(ValidationError::Preference("voice.llm.baseUrl"));
        }
        let is_model_valid = self.model.len() <= MAX_MODEL_LEN
            && !self
                .model
                .chars()
                .any(|c| c.is_control() || c.is_whitespace());
        if !is_model_valid {
            return Err(ValidationError::Preference("voice.llm.model"));
        }
        if !TEMPERATURES.contains(&self.temperature.0) {
            return Err(ValidationError::Preference("voice.llm.temperature"));
        }
        if !MAX_TOKENS.contains(&self.max_tokens) {
            return Err(ValidationError::Preference("voice.llm.maxTokens"));
        }
        if !TIMEOUT_SECS.contains(&self.timeout_secs) {
            return Err(ValidationError::Preference("voice.llm.timeoutSecs"));
        }
        Ok(())
    }
}

string_enum!(
    /// How the language model is asked: OpenAI's chat completions, or Anthropic's Messages.
    VoiceLlmProtocol("voice protocol") {
        Openai => "openai",
        Anthropic => "anthropic",
    }
);

/// Sampling temperature, 0–2. JSON has no NaN, so comparing the bits is equality.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(type = "number"))]
#[serde(transparent)]
pub struct VoiceTemperature(pub f32);

impl Default for VoiceTemperature {
    fn default() -> Self {
        Self(0.3)
    }
}

impl PartialEq for VoiceTemperature {
    fn eq(&self, other: &Self) -> bool {
        self.0.to_bits() == other.0.to_bits()
    }
}

impl Eq for VoiceTemperature {}

/// The way to the services: straight out, the system's proxy settings, or a proxy server
/// registered in Claude Manager (its id). On the wire `"direct"`, `"system"` or the id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(type = "string"))]
pub enum VoiceProxy {
    #[default]
    Direct,
    System,
    Proxy(ProxyId),
}

impl fmt::Display for VoiceProxy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Direct => f.write_str("direct"),
            Self::System => f.write_str("system"),
            Self::Proxy(id) => fmt::Display::fmt(id, f),
        }
    }
}

impl FromStr for VoiceProxy {
    type Err = ParseEnumError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "direct" => Ok(Self::Direct),
            "system" => Ok(Self::System),
            other => other.parse().map(Self::Proxy).map_err(|_| ParseEnumError {
                kind: "voice proxy",
                value: other.to_owned(),
            }),
        }
    }
}

impl Serialize for VoiceProxy {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for VoiceProxy {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// An address of a service: `secure://host[:port][/path]`, or `insecure://` to this
/// computer. No user name, query or fragment; ASCII only (international names in punycode).
pub(super) fn is_service_url(text: &str, secure: &str, insecure: &str) -> bool {
    if text.len() > MAX_URL_LEN || !text.bytes().all(|byte| byte.is_ascii_graphic()) {
        return false;
    }
    let Some((scheme, rest)) = text.split_once("://") else {
        return false;
    };
    if rest.contains(['?', '#']) {
        return false;
    }
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let (host, port) = match authority.rfind(':') {
        Some(colon) if !authority[colon..].contains(']') => {
            (&authority[..colon], Some(&authority[colon + 1..]))
        }
        _ => (authority, None),
    };
    let is_port_valid = port.is_none_or(|port| {
        !port.is_empty() && port.len() <= 5 && port.bytes().all(|byte| byte.is_ascii_digit())
    });
    let is_host_valid = !host.is_empty()
        && host.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'[' | b']' | b':')
        });
    let is_scheme_allowed = scheme == secure
        || (scheme == insecure && LOCAL_HOSTS.contains(&host.to_ascii_lowercase().as_str()));
    is_port_valid && is_host_valid && is_scheme_allowed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_urls_are_secure_unless_they_stay_on_this_computer() {
        for valid in [
            "https://api.openai.com/v1",
            "https://ark.cn-beijing.volces.com/api/v3",
            "https://example.com:8443/",
            "http://localhost:11434/v1",
            "http://127.0.0.1:8080",
            "http://[::1]:9000/v1",
        ] {
            assert!(is_service_url(valid, "https", "http"), "{valid}");
        }
        for invalid in [
            "http://api.openai.com/v1",
            "ftp://example.com",
            "https://user:pass@example.com",
            "https://example.com/v1?key=1",
            "https://example.com/#x",
            "https://exa mple.com",
            "https://",
            "https://example.com:",
            "https://example.com:123456",
            "api.openai.com",
            "https://例子.com",
        ] {
            assert!(!is_service_url(invalid, "https", "http"), "{invalid}");
        }
        assert!(is_service_url(VOICE_ASR_ENDPOINT, "wss", "ws"));
        assert!(is_service_url("ws://127.0.0.1:9", "wss", "ws"));
        assert!(!is_service_url(
            "ws://openspeech.bytedance.com",
            "wss",
            "ws"
        ));
    }

    #[test]
    fn an_empty_address_means_the_official_one() {
        let mut llm = VoiceLlm::default();
        assert_eq!(llm.base_url(), VOICE_OPENAI_BASE_URL);
        llm.protocol = VoiceLlmProtocol::Anthropic;
        assert_eq!(llm.base_url(), VOICE_ANTHROPIC_BASE_URL);
        llm.base_url = "https://proxy.example/v1".to_owned();
        assert_eq!(llm.base_url(), "https://proxy.example/v1");
        let asr = VoiceAsr {
            endpoint: String::new(),
            ..VoiceAsr::default()
        };
        assert_eq!(asr.endpoint(), VOICE_ASR_ENDPOINT);
        assert!(asr.validate().is_ok());
    }

    #[test]
    fn settings_saved_with_the_retired_app_id_load_without_it() {
        let saved: VoiceAsr = serde_json::from_value(serde_json::json!({
            "appId": "123456789",
            "resourceId": "volc.bigasr.sauc.duration",
            "endpoint": ""
        }))
        .unwrap();
        assert_eq!(saved.resource_id, "volc.bigasr.sauc.duration");
        assert!(saved.validate().is_ok());
        let wire = serde_json::to_value(&saved).unwrap();
        assert!(wire.get("appId").is_none(), "{wire}");
        assert_eq!(
            VoiceAsr::default().resource_id,
            "volc.seedasr.sauc.duration"
        );
        assert!(VOICE_ASR_RESOURCE_IDS.contains(&VOICE_ASR_RESOURCE_ID));
    }

    #[test]
    fn the_proxy_is_a_word_or_a_registered_proxy() {
        let id = ProxyId::generate();
        for (proxy, wire) in [
            (VoiceProxy::Direct, serde_json::json!("direct")),
            (VoiceProxy::System, serde_json::json!("system")),
            (VoiceProxy::Proxy(id), serde_json::json!(id.to_string())),
        ] {
            assert_eq!(serde_json::to_value(proxy).unwrap(), wire);
            assert_eq!(serde_json::from_value::<VoiceProxy>(wire).unwrap(), proxy);
        }
        assert!(serde_json::from_value::<VoiceProxy>(serde_json::json!("socks")).is_err());
    }

    #[test]
    fn refuses_values_out_of_range() {
        let llm = |change: fn(&mut VoiceLlm)| {
            let mut llm = VoiceLlm::default();
            change(&mut llm);
            llm.validate()
        };
        assert!(llm(|_| {}).is_ok());
        assert!(llm(|llm| llm.temperature = VoiceTemperature(2.5)).is_err());
        assert!(llm(|llm| llm.temperature = VoiceTemperature(-0.1)).is_err());
        assert!(llm(|llm| llm.max_tokens = 0).is_err());
        assert!(llm(|llm| llm.timeout_secs = 1).is_err());
        assert!(llm(|llm| llm.model = "gpt 4".to_owned()).is_err());
        assert!(llm(|llm| llm.base_url = "http://example.com".to_owned()).is_err());
        let asr = |change: fn(&mut VoiceAsr)| {
            let mut asr = VoiceAsr::default();
            change(&mut asr);
            asr.validate()
        };
        assert!(asr(|asr| asr.resource_id = String::new()).is_err());
        assert!(asr(|asr| asr.resource_id = "volc/x".to_owned()).is_err());
        assert!(asr(|asr| asr.endpoint = "https://openspeech.bytedance.com".to_owned()).is_err());
        for known in VOICE_ASR_RESOURCE_IDS {
            let asr = VoiceAsr {
                resource_id: known.to_owned(),
                ..VoiceAsr::default()
            };
            assert!(asr.validate().is_ok(), "{known}");
        }
        assert!(asr(|asr| asr.resource_id = "volc.future.sauc.duration".to_owned()).is_ok());
    }
}
