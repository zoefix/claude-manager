//! The services' API keys in the keychain (`voice:asr`, `voice:llm`). Clients may store and
//! delete them; only the daemon reads them, and only to call the service.

use std::sync::Arc;

use cm_model::VoicePart;
use cm_platform::{SecretStore, VOICE_KEY_LIMIT};
use cm_proto::{ApiError, SetVoiceKey, VoiceStatus};
use secrecy::SecretString;
use zeroize::Zeroizing;

use super::error::VoiceError;
use crate::daemon::Daemon;
use crate::errors::api;

/// The stored key for `part`, or `None`.
pub(crate) async fn read(
    secrets: &Arc<dyn SecretStore>,
    part: VoicePart,
) -> Result<Option<SecretString>, VoiceError> {
    let secrets = Arc::clone(secrets);
    let stored = tokio::task::spawn_blocking(move || secrets.voice_key(part))
        .await
        .map_err(|error| VoiceError::Keychain(api(error)))?
        .map_err(|error| VoiceError::Keychain(api(error)))?;
    let Some(bytes) = stored else {
        return Ok(None);
    };
    let text = std::str::from_utf8(&bytes).map_err(|_| {
        VoiceError::Keychain(ApiError::new(
            cm_proto::ErrorCode::KeychainFailed,
            "the stored key is not text",
        ))
    })?;
    Ok(Some(SecretString::from(text.to_owned())))
}

/// The stored key, which the service can't do without.
pub(crate) async fn required(
    secrets: &Arc<dyn SecretStore>,
    part: VoicePart,
) -> Result<SecretString, VoiceError> {
    read(secrets, part)
        .await?
        .ok_or(VoiceError::NotConfigured { part, field: "key" })
}

pub(crate) async fn status(daemon: &Daemon) -> Result<VoiceStatus, ApiError> {
    let secrets = Arc::clone(&daemon.secrets);
    let language = daemon.language();
    tokio::task::spawn_blocking(move || {
        Ok::<_, cm_platform::SecretError>(VoiceStatus::new(
            secrets.voice_key(VoicePart::Asr)?.is_some(),
            secrets.voice_key(VoicePart::Llm)?.is_some(),
            language,
        ))
    })
    .await
    .map_err(api)?
    .map_err(api)
}

pub(crate) async fn set(daemon: &Daemon, params: SetVoiceKey) -> Result<VoiceStatus, ApiError> {
    let SetVoiceKey { part, key } = params;
    let secrets = Arc::clone(&daemon.secrets);
    match key {
        Some(key) => {
            let value = Zeroizing::new(checked(key.expose())?.to_owned());
            tokio::task::spawn_blocking(move || secrets.set_voice_key(part, value.as_bytes()))
                .await
                .map_err(api)?
                .map_err(api)?;
            tracing::info!(%part, "voice key stored");
        }
        None => {
            tokio::task::spawn_blocking(move || secrets.delete_voice_key(part))
                .await
                .map_err(api)?
                .map_err(api)?;
            tracing::info!(%part, "voice key deleted");
        }
    }
    status(daemon).await
}

/// Removing all data deletes both keys; a failure is logged, never shown.
pub(crate) async fn forget(secrets: &Arc<dyn SecretStore>) {
    for part in VoicePart::ALL.iter().copied() {
        let secrets = Arc::clone(secrets);
        let deleted = tokio::task::spawn_blocking(move || secrets.delete_voice_key(part)).await;
        if !matches!(deleted, Ok(Ok(()))) {
            tracing::warn!(%part, "voice key could not be deleted");
        }
    }
}

/// A key as sent, without surrounding spaces: 1–4096 bytes, no spaces or control characters
/// inside (it goes into an HTTP header).
fn checked(key: &str) -> Result<&str, ApiError> {
    let key = key.trim();
    let is_valid = !key.is_empty()
        && key.len() <= VOICE_KEY_LIMIT
        && !key.chars().any(|c| c.is_whitespace() || c.is_control());
    if is_valid {
        Ok(key)
    } else {
        Err(
            ApiError::invalid_request("the key is empty, too long or has spaces in it")
                .with_param("field", "key"),
        )
    }
}

#[cfg(test)]
mod tests {
    use cm_platform::MemoryStore;

    use super::*;

    #[test]
    fn keys_are_trimmed_and_must_fit_a_header() {
        assert_eq!(checked("  sk-abc \n").unwrap(), "sk-abc");
        for refused in ["", "   ", "sk abc", "sk\u{7}abc"] {
            assert!(checked(refused).is_err(), "{refused:?}");
        }
        assert!(checked(&"k".repeat(VOICE_KEY_LIMIT)).is_ok());
        assert!(checked(&"k".repeat(VOICE_KEY_LIMIT + 1)).is_err());
    }

    #[tokio::test]
    async fn reads_what_was_stored_and_nothing_after_forgetting() {
        let secrets: Arc<dyn SecretStore> = Arc::new(MemoryStore::new());
        assert!(read(&secrets, VoicePart::Asr).await.unwrap().is_none());
        assert!(matches!(
            required(&secrets, VoicePart::Llm).await,
            Err(VoiceError::NotConfigured { field: "key", .. })
        ));
        secrets.set_voice_key(VoicePart::Llm, b"sk-1").unwrap();
        let key = required(&secrets, VoicePart::Llm).await.unwrap();
        assert_eq!(secrecy::ExposeSecret::expose_secret(&key), "sk-1");
        assert!(read(&secrets, VoicePart::Asr).await.unwrap().is_none());
        forget(&secrets).await;
        assert!(read(&secrets, VoicePart::Llm).await.unwrap().is_none());
    }
}
