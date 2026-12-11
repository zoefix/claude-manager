//! Opening the recognition socket. The upgrade goes through reqwest, so the connection takes
//! the same route as polishing does (straight out, the system's proxy settings, or a
//! registered proxy) and trusts only the bundled roots; tokio-tungstenite then speaks
//! WebSocket over the upgraded connection. What the service answers instead of upgrading is
//! read into a clear reason.

use std::time::Duration;

use cm_model::VoicePart;
use reqwest::StatusCode;
use reqwest::header::{CONNECTION, HeaderMap, HeaderValue, SEC_WEBSOCKET_ACCEPT, UPGRADE};
use secrecy::{ExposeSecret, SecretString};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::handshake::client::generate_key;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::{Role, WebSocketConfig};
use url::Url;

use super::super::error::{VoiceError, bounded, redacted};
use super::super::net;
use super::{Refusal, classify};

const UPGRADE_TIMEOUT: Duration = Duration::from_secs(10);
/// What an answer other than the upgrade may carry.
const MAX_REFUSAL_BYTES: usize = 8 * 1024;
/// Room for the largest result message.
const MESSAGE_LIMIT: usize = super::frame::MAX_PAYLOAD + 64;

pub(crate) type AsrSocket = WebSocketStream<reqwest::Upgraded>;

/// Who calls: the console's API key, and the resource it is for.
pub(crate) struct Credentials {
    pub(crate) key: SecretString,
    pub(crate) resource_id: String,
}

/// Connects to `endpoint` (`wss://`, or `ws://` to this computer) and upgrades.
pub(crate) async fn open(
    client: &reqwest::Client,
    endpoint: &Url,
    credentials: &Credentials,
) -> Result<AsrSocket, VoiceError> {
    let host = net::host_of(endpoint);
    let mut url = endpoint.clone();
    let scheme = if endpoint.scheme() == "ws" {
        "http"
    } else {
        "https"
    };
    url.set_scheme(scheme)
        .map_err(|()| VoiceError::service(VoicePart::Asr, "address", "unusable address"))?;
    let key = generate_key();
    let connect_id = uuid::Uuid::new_v4().to_string();
    let request = client
        .get(url)
        .headers(headers(credentials, &key, &connect_id)?)
        .send();
    let response = tokio::time::timeout(UPGRADE_TIMEOUT, request)
        .await
        .map_err(|_| VoiceError::Timeout {
            part: VoicePart::Asr,
        })?
        .map_err(|error| net::request_error(VoicePart::Asr, &host, &error))?;
    let log_id = response
        .headers()
        .get("X-Tt-Logid")
        .and_then(|value| value.to_str().ok())
        .map(bounded)
        .unwrap_or_default();
    if response.status() != StatusCode::SWITCHING_PROTOCOLS {
        let status = response.status();
        let body = capped_text(response).await;
        let refusal = refused(
            status,
            &redacted(&body, credentials.key.expose_secret()),
            &credentials.resource_id,
        );
        tracing::info!(
            host,
            status = status.as_u16(),
            log_id,
            "speech recognition refused the connection"
        );
        return Err(refusal);
    }
    let accept = response.headers().get(SEC_WEBSOCKET_ACCEPT).cloned();
    if accept.as_ref().and_then(|value| value.to_str().ok())
        != Some(derive_accept_key(key.as_bytes()).as_str())
    {
        return Err(VoiceError::service(
            VoicePart::Asr,
            "upgrade",
            "the server's WebSocket answer did not match",
        ));
    }
    tracing::debug!(host, log_id, connect_id, "speech recognition connected");
    let upgraded = response
        .upgrade()
        .await
        .map_err(|error| net::request_error(VoicePart::Asr, &host, &error))?;
    let config = WebSocketConfig::default()
        .max_message_size(Some(MESSAGE_LIMIT))
        .max_frame_size(Some(MESSAGE_LIMIT));
    Ok(WebSocketStream::from_raw_socket(upgraded, Role::Client, Some(config)).await)
}

fn headers(
    credentials: &Credentials,
    key: &str,
    connect_id: &str,
) -> Result<HeaderMap, VoiceError> {
    let invalid = || VoiceError::NotConfigured {
        part: VoicePart::Asr,
        field: "key",
    };
    let value = |text: &str| HeaderValue::from_str(text).map_err(|_| invalid());
    let secret = |text: &str| {
        let mut value = HeaderValue::from_str(text).map_err(|_| invalid())?;
        value.set_sensitive(true);
        Ok::<_, VoiceError>(value)
    };
    let mut headers = HeaderMap::new();
    headers.insert(CONNECTION, HeaderValue::from_static("Upgrade"));
    headers.insert(UPGRADE, HeaderValue::from_static("websocket"));
    headers.insert("Sec-WebSocket-Version", HeaderValue::from_static("13"));
    headers.insert("Sec-WebSocket-Key", value(key)?);
    headers.insert("X-Api-Key", secret(credentials.key.expose_secret())?);
    headers.insert("X-Api-Resource-Id", value(&credentials.resource_id)?);
    headers.insert("X-Api-Connect-Id", value(connect_id)?);
    Ok(headers)
}

/// An HTTP answer instead of the upgrade: by its status, and for a refused key by its words
/// too (a missing resource or quota can come as 403).
fn refused(status: StatusCode, body: &str, resource: &str) -> VoiceError {
    let part = VoicePart::Asr;
    match (status.as_u16(), classify(body)) {
        (_, Some(Refusal::Resource)) => VoiceError::ResourceNotGranted {
            resource: resource.to_owned(),
        },
        (402 | 429, _) | (401 | 403, Some(Refusal::Quota)) => VoiceError::Quota { part },
        (401 | 403, _) => VoiceError::Auth { part },
        (408 | 504, _) => VoiceError::Timeout { part },
        (_, Some(kind)) => kind.error(part),
        (code, None) => VoiceError::service(part, code.to_string(), body),
    }
}

async fn capped_text(mut response: reqwest::Response) -> String {
    let mut body = Vec::new();
    while let Ok(Some(chunk)) = response.chunk().await {
        let room = MAX_REFUSAL_BYTES.saturating_sub(body.len());
        body.extend_from_slice(&chunk[..chunk.len().min(room)]);
        if body.len() >= MAX_REFUSAL_BYTES {
            break;
        }
    }
    String::from_utf8_lossy(&body).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn credentials() -> Credentials {
        Credentials {
            key: SecretString::from("api-key".to_owned()),
            resource_id: "volc.seedasr.sauc.duration".to_owned(),
        }
    }

    #[test]
    fn sends_the_new_consoles_headers_only() {
        let headers = headers(&credentials(), "a2V5", "connect-1").unwrap();
        assert_eq!(headers["X-Api-Key"], "api-key");
        assert!(headers["X-Api-Key"].is_sensitive());
        assert_eq!(headers["X-Api-Resource-Id"], "volc.seedasr.sauc.duration");
        assert_eq!(headers["X-Api-Connect-Id"], "connect-1");
        assert_eq!(headers["Upgrade"], "websocket");
        assert!(headers.get("X-Api-App-Key").is_none());
        assert!(headers.get("X-Api-Access-Key").is_none());
    }

    #[test]
    fn reads_refusals_into_reasons() {
        let resource = "volc.seedasr.sauc.duration";
        assert!(matches!(
            refused(StatusCode::UNAUTHORIZED, "", resource),
            VoiceError::Auth { .. }
        ));
        assert!(matches!(
            refused(StatusCode::FORBIDDEN, "requested resource not granted", resource),
            VoiceError::ResourceNotGranted { ref resource } if resource == "volc.seedasr.sauc.duration"
        ));
        assert!(matches!(
            refused(
                StatusCode::FORBIDDEN,
                "quota exceeded for types: audio_duration_lifetime",
                resource
            ),
            VoiceError::Quota { .. }
        ));
        assert!(matches!(
            refused(StatusCode::TOO_MANY_REQUESTS, "", resource),
            VoiceError::Quota { .. }
        ));
        let VoiceError::Service { code, .. } =
            refused(StatusCode::BAD_GATEWAY, "upstream", resource)
        else {
            panic!("expected a service failure");
        };
        assert_eq!(code, "502");
    }
}
