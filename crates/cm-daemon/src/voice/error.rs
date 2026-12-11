//! Why voice input failed, as clients see it: an error code for recognition, a short reason
//! for polishing. Details are bounded and never carry keys or full URLs.

use cm_model::VoicePart;
use cm_proto::{ApiError, ErrorCode, VoicePolishError};

/// The longest piece of a service's own message kept in `detail`.
const MAX_DETAIL_CHARS: usize = 160;

#[derive(Debug, thiserror::Error)]
pub(crate) enum VoiceError {
    #[error("voice input lacks its {field}")]
    NotConfigured {
        part: VoicePart,
        field: &'static str,
    },
    #[error("the key could not be read from the keychain")]
    Keychain(ApiError),
    #[error("the service refused the key")]
    Auth { part: VoicePart },
    #[error("the service's quota or rate limit is used up")]
    Quota { part: VoicePart },
    #[error("the service at {host} could not be reached ({detail})")]
    Unreachable {
        part: VoicePart,
        host: String,
        detail: String,
    },
    #[error("the service took too long to answer")]
    Timeout { part: VoicePart },
    #[error("nothing was recognized")]
    NoSpeech,
    #[error("the service failed ({code}): {detail}")]
    Service {
        part: VoicePart,
        code: String,
        detail: String,
    },
    #[error("the recording reached the ten-minute limit")]
    TooLong,
    #[error("the recording was idle for too long")]
    Idle,
    #[error("the recording was cancelled")]
    Cancelled,
    #[error("the language model answered nothing usable")]
    EmptyOutput,
    #[error("the service lists no models at this address")]
    ModelsUnsupported,
    #[error("the speech recognition resource {resource} is not enabled for this key")]
    ResourceNotGranted { resource: String },
    /// The proxy could not be used: missing, managed, or its engine failed.
    #[error("the proxy could not be used: {}", .0.message)]
    Proxy(ApiError),
}

impl VoiceError {
    pub(crate) fn service(part: VoicePart, code: impl Into<String>, detail: &str) -> Self {
        Self::Service {
            part,
            code: code.into(),
            detail: bounded(detail),
        }
    }

    pub(crate) fn unreachable(part: VoicePart, host: &str, detail: impl Into<String>) -> Self {
        Self::Unreachable {
            part,
            host: host.to_owned(),
            detail: detail.into(),
        }
    }

    /// What polishing tells the person when it fell back to the transcript.
    pub(crate) fn polish_reason(&self) -> VoicePolishError {
        match self {
            Self::NotConfigured { .. } => VoicePolishError::NotConfigured,
            Self::Keychain(_) => VoicePolishError::KeychainFailed,
            Self::Auth { .. } | Self::ResourceNotGranted { .. } => VoicePolishError::AuthFailed,
            Self::Quota { .. } => VoicePolishError::QuotaExceeded,
            Self::Unreachable { .. } | Self::Proxy(_) => VoicePolishError::Unreachable,
            Self::Timeout { .. } | Self::Idle => VoicePolishError::Timeout,
            Self::EmptyOutput => VoicePolishError::EmptyOutput,
            Self::Service { .. }
            | Self::NoSpeech
            | Self::TooLong
            | Self::Cancelled
            | Self::ModelsUnsupported => VoicePolishError::ServiceFailed,
        }
    }

    pub(crate) fn to_api(&self) -> ApiError {
        let message = self.to_string();
        match self {
            Self::NotConfigured { part, field } => {
                ApiError::new(ErrorCode::VoiceNotConfigured, message)
                    .with_param("part", part)
                    .with_param("field", field)
            }
            Self::Keychain(error) | Self::Proxy(error) => error.clone(),
            Self::Auth { part } => {
                ApiError::new(ErrorCode::VoiceAuthFailed, message).with_param("part", part)
            }
            Self::Quota { part } => {
                ApiError::new(ErrorCode::VoiceQuotaExceeded, message).with_param("part", part)
            }
            Self::Unreachable { part, host, detail } => {
                ApiError::new(ErrorCode::VoiceUnreachable, message)
                    .with_param("part", part)
                    .with_param("host", host)
                    .with_param("detail", detail)
            }
            Self::Timeout { part } => {
                ApiError::new(ErrorCode::VoiceTimeout, message).with_param("part", part)
            }
            Self::NoSpeech => ApiError::new(ErrorCode::VoiceNoSpeech, message),
            Self::Service { part, code, detail } => {
                ApiError::new(ErrorCode::VoiceServiceFailed, message)
                    .with_param("part", part)
                    .with_param("code", code)
                    .with_param("detail", detail)
            }
            Self::TooLong => ApiError::new(ErrorCode::VoiceTooLong, message),
            Self::Idle => ApiError::not_found("voice session", "idle"),
            Self::Cancelled => ApiError::new(ErrorCode::Cancelled, message),
            Self::ResourceNotGranted { resource } => {
                ApiError::new(ErrorCode::VoiceResourceNotGranted, message)
                    .with_param("part", VoicePart::Asr)
                    .with_param("resource", resource)
            }
            Self::ModelsUnsupported => ApiError::new(ErrorCode::VoiceModelsUnsupported, message)
                .with_param("part", VoicePart::Llm),
            Self::EmptyOutput => ApiError::new(ErrorCode::VoiceServiceFailed, message)
                .with_param("part", VoicePart::Llm)
                .with_param("code", "empty"),
        }
    }
}

/// A service's own words, on one line and cut short.
pub(crate) fn bounded(text: &str) -> String {
    let flat: String = text
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .take(MAX_DETAIL_CHARS)
        .collect();
    flat.trim().to_owned()
}

/// `text` without `secret` in it, for messages a service may echo a key in.
pub(crate) fn redacted(text: &str, secret: &str) -> String {
    if secret.len() < 4 {
        return text.to_owned();
    }
    text.replace(secret, "[redacted]")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognition_failures_become_their_codes() {
        let auth = VoiceError::Auth {
            part: VoicePart::Asr,
        }
        .to_api();
        assert_eq!(auth.code, ErrorCode::VoiceAuthFailed);
        assert_eq!(auth.param("part"), Some("asr"));
        let unreachable =
            VoiceError::unreachable(VoicePart::Llm, "api.example.com", "connect").to_api();
        assert_eq!(unreachable.code, ErrorCode::VoiceUnreachable);
        assert_eq!(unreachable.param("host"), Some("api.example.com"));
        let service = VoiceError::service(VoicePart::Asr, "55000031", &"x\n".repeat(200)).to_api();
        assert_eq!(service.param("code"), Some("55000031"));
        assert!(service.param("detail").unwrap().chars().count() <= MAX_DETAIL_CHARS);
        assert!(!service.param("detail").unwrap().contains('\n'));
        assert_eq!(VoiceError::NoSpeech.to_api().code, ErrorCode::VoiceNoSpeech);
        assert_eq!(VoiceError::Cancelled.to_api().code, ErrorCode::Cancelled);
    }

    #[test]
    fn polishing_failures_become_short_reasons() {
        let quota = VoiceError::Quota {
            part: VoicePart::Llm,
        };
        assert_eq!(quota.polish_reason(), VoicePolishError::QuotaExceeded);
        assert_eq!(
            VoiceError::Timeout {
                part: VoicePart::Llm
            }
            .polish_reason(),
            VoicePolishError::Timeout
        );
        assert_eq!(
            VoiceError::EmptyOutput.polish_reason(),
            VoicePolishError::EmptyOutput
        );
    }

    #[test]
    fn keeps_keys_out_of_echoed_messages() {
        assert_eq!(
            redacted("Incorrect API key provided: sk-abcdef", "sk-abcdef"),
            "Incorrect API key provided: [redacted]"
        );
    }
}
