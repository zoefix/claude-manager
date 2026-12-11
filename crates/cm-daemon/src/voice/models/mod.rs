//! `voice.models`: the chat models a language model service lists, so the settings offer
//! them to pick from. OpenAI-compatible services: `GET {base}/models` with the Bearer key,
//! the base taken as the chat completions call takes it. Anthropic:
//! `GET {root}/v1/models?limit=1000`, page by page with `after_id`. The stored key and the `proxy` preference are used; 10 seconds a page, 8 MiB
//! in all, 2,000 models.

use std::time::Duration;

use cm_model::{VoiceLlmProtocol, VoicePart};
use cm_proto::{ApiError, ListVoiceModels, VoiceModels};
use reqwest::StatusCode;
use reqwest::header::{ACCEPT, AUTHORIZATION, HeaderMap, HeaderValue};
use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;
use url::Url;
use zeroize::Zeroizing;

use super::error::VoiceError;
use super::{keys, net, polish};
use crate::daemon::Daemon;

pub(crate) mod parse;

const PAGE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;
/// Anthropic pages of 1,000: two cover the cap.
const MAX_PAGES: usize = 3;
const ANTHROPIC_VERSION: &str = "2023-06-01";
/// As long as a saved address may be.
const MAX_ADDRESS_BYTES: usize = 2048;

pub(crate) async fn list(
    daemon: &Daemon,
    params: ListVoiceModels,
) -> Result<VoiceModels, ApiError> {
    fetch(daemon, params).await.map_err(|error| error.to_api())
}

async fn fetch(daemon: &Daemon, params: ListVoiceModels) -> Result<VoiceModels, VoiceError> {
    let ListVoiceModels { protocol, base_url } = params;
    let base = if base_url.trim().is_empty() {
        cm_model::VoiceLlm {
            protocol,
            ..cm_model::VoiceLlm::default()
        }
        .base_url()
        .to_owned()
    } else {
        base_url.trim().to_owned()
    };
    if base.len() > MAX_ADDRESS_BYTES {
        return Err(VoiceError::NotConfigured {
            part: VoicePart::Llm,
            field: "address",
        });
    }
    let key = keys::required(&daemon.secrets, VoicePart::Llm).await?;
    let proxy = daemon.preferences.borrow().voice.proxy;
    let route = net::route(daemon, proxy).await?;
    let client = net::client(&route, net::Protocol::Any)?;
    let models = listed(&client, protocol, &base, &key).await?;
    let models = parse::tidy(models);
    tracing::info!(count = models.len(), "voice models listed");
    Ok(VoiceModels { models })
}

/// The service's models, as listed, before they are tidied.
pub(crate) async fn listed(
    client: &reqwest::Client,
    protocol: VoiceLlmProtocol,
    base: &str,
    key: &SecretString,
) -> Result<Vec<cm_proto::VoiceModel>, VoiceError> {
    let mut url = net::service_url(&models_url(protocol, base), "https", "http", VoicePart::Llm)?;
    match protocol {
        VoiceLlmProtocol::Openai => {
            let body = get(client, url, openai_headers(key)?, key).await?;
            parse::openai(&body).map_err(|_| unsupported())
        }
        VoiceLlmProtocol::Anthropic => {
            url.query_pairs_mut().append_pair("limit", "1000");
            anthropic(client, url, key).await
        }
    }
}

/// Where the list is, from the address a person gave for chatting.
pub(crate) fn models_url(protocol: VoiceLlmProtocol, base: &str) -> String {
    let chat = polish::endpoint(protocol, base);
    match protocol {
        VoiceLlmProtocol::Openai => {
            let root = chat.strip_suffix("/chat/completions").unwrap_or(&chat);
            format!("{root}/models")
        }
        VoiceLlmProtocol::Anthropic => {
            let root = chat.strip_suffix("/messages").unwrap_or(&chat);
            format!("{root}/models")
        }
    }
}

async fn anthropic(
    client: &reqwest::Client,
    url: Url,
    key: &SecretString,
) -> Result<Vec<cm_proto::VoiceModel>, VoiceError> {
    let mut models = Vec::new();
    let mut after: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let mut page = url.clone();
        if let Some(after) = &after {
            page.query_pairs_mut().append_pair("after_id", after);
        }
        let body = get(client, page, anthropic_headers(key)?, key).await?;
        let (listed, next) = parse::anthropic(&body).map_err(|_| unsupported())?;
        models.extend(listed);
        match next {
            Some(next) if models.len() < parse::MAX_MODELS && after.as_ref() != Some(&next) => {
                after = Some(next);
            }
            _ => break,
        }
    }
    Ok(models)
}

fn unsupported() -> VoiceError {
    VoiceError::ModelsUnsupported
}

fn openai_headers(key: &SecretString) -> Result<HeaderMap, VoiceError> {
    let mut authorization =
        HeaderValue::from_str(&Zeroizing::new(format!("Bearer {}", key.expose_secret())))
            .map_err(|_| not_a_key())?;
    authorization.set_sensitive(true);
    let mut headers = HeaderMap::new();
    headers.insert(AUTHORIZATION, authorization);
    headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
    Ok(headers)
}

fn anthropic_headers(key: &SecretString) -> Result<HeaderMap, VoiceError> {
    let mut api_key = HeaderValue::from_str(key.expose_secret()).map_err(|_| not_a_key())?;
    api_key.set_sensitive(true);
    let mut headers = HeaderMap::new();
    headers.insert("x-api-key", api_key);
    headers.insert(
        "anthropic-version",
        HeaderValue::from_static(ANTHROPIC_VERSION),
    );
    headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
    Ok(headers)
}

fn not_a_key() -> VoiceError {
    VoiceError::NotConfigured {
        part: VoicePart::Llm,
        field: "key",
    }
}

/// One page as JSON. A missing list (404, 405, 501, not JSON) is "no listing".
async fn get(
    client: &reqwest::Client,
    url: Url,
    headers: HeaderMap,
    key: &SecretString,
) -> Result<Value, VoiceError> {
    let host = net::host_of(&url);
    let request = async {
        let mut response = client
            .get(url)
            .headers(headers)
            .send()
            .await
            .map_err(|error| net::request_error(VoicePart::Llm, &host, &error))?;
        let status = response.status();
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|error| net::request_error(VoicePart::Llm, &host, &error))?
        {
            if body.len() + chunk.len() > MAX_BODY_BYTES {
                return Err(VoiceError::service(
                    VoicePart::Llm,
                    "models",
                    "the list is larger than allowed",
                ));
            }
            body.extend_from_slice(&chunk);
        }
        Ok((status, body))
    };
    let (status, body) = tokio::time::timeout(PAGE_TIMEOUT, request)
        .await
        .map_err(|_| VoiceError::Timeout {
            part: VoicePart::Llm,
        })??;
    tracing::debug!(host, status = status.as_u16(), "voice models answer");
    if !status.is_success() {
        return Err(refused(status, &body, key));
    }
    serde_json::from_slice(&body).map_err(|_| unsupported())
}

fn refused(status: StatusCode, body: &[u8], key: &SecretString) -> VoiceError {
    match status.as_u16() {
        404 | 405 | 501 => unsupported(),
        _ => {
            let text = super::error::redacted(&String::from_utf8_lossy(body), key.expose_secret());
            polish::status_error(status, &text)
        }
    }
}

#[cfg(test)]
mod tests;
