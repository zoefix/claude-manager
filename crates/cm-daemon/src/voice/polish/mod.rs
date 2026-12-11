//! Polishing a transcript with the person's language model, over either protocol, streamed.
//! Time limits: the first words (or thinking) within `llm.timeoutSecs` of sending, then 20
//! seconds without more ends it. Only a connection that never got going is tried again, once,
//! after 500 ms. A `400` that names a parameter the model refuses (`temperature`,
//! `max_tokens`) is sent again without it, at most twice.

use std::time::Duration;

use cm_model::{VoiceLlmProtocol, VoicePart};
use reqwest::StatusCode;
use reqwest::header::{CONTENT_TYPE, HeaderMap};
use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;
use tokio::time::Instant;
use url::Url;

use super::asr::classify;
use super::error::{VoiceError, redacted};
use super::net;
use super::prompt::Prompt;

mod anthropic;
mod clean;
mod endpoint;
mod openai;
mod sse;

pub(crate) use clean::clean;
pub(crate) use endpoint::endpoint;

/// After the first words, this long without more ends the answer.
const SILENCE_TIMEOUT: Duration = Duration::from_secs(20);
const RETRY_AFTER: Duration = Duration::from_millis(500);
const MAX_ADAPTATIONS: usize = 2;
/// A transcript of ten minutes and a long style come to well under this.
const MAX_REQUEST_BYTES: usize = 1024 * 1024;
/// What a stream may bring in all, events and their framing included.
const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
/// The polished text itself.
const MAX_TEXT_BYTES: usize = 512 * 1024;
const MAX_ERROR_BYTES: usize = 16 * 1024;

/// What one request carries.
pub(crate) struct Request<'a> {
    pub(crate) model: &'a str,
    pub(crate) prompt: &'a Prompt,
    pub(crate) temperature: f32,
    pub(crate) max_tokens: u32,
}

/// Parameters left out after a model refused them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Tweaks {
    pub(crate) uses_completion_tokens: bool,
    pub(crate) omits_temperature: bool,
}

/// What one event of a stream means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step {
    Text(String),
    /// Thinking or other work before the text: the model is alive.
    Thinking,
    Nothing,
    Done,
    Failed(String),
    Malformed,
}

/// The language model as the settings name it, with its key.
pub(crate) struct Polisher {
    pub(crate) client: reqwest::Client,
    pub(crate) protocol: VoiceLlmProtocol,
    pub(crate) url: Url,
    pub(crate) key: SecretString,
    pub(crate) model: String,
    pub(crate) temperature: f32,
    pub(crate) max_tokens: u32,
    pub(crate) first_timeout: Duration,
}

impl Polisher {
    /// The model's answer to `prompt`, as it streamed in (not yet cleaned); `on_text` hears
    /// the text so far each time it grows.
    pub(crate) async fn polish(
        &self,
        prompt: &Prompt,
        on_text: &mut (dyn FnMut(&str) + Send),
    ) -> Result<String, VoiceError> {
        let host = net::host_of(&self.url);
        let request = Request {
            model: &self.model,
            prompt,
            temperature: self.temperature,
            max_tokens: self.max_tokens,
        };
        let mut tweaks = Tweaks::default();
        for adaptation in 0..=MAX_ADAPTATIONS {
            let deadline = Instant::now() + self.first_timeout;
            let response = self.send(&request, tweaks, deadline, &host).await?;
            let status = response.status();
            if status.is_success() {
                return self.read(response, deadline, &host, on_text).await;
            }
            let message = redacted(
                &self.error_message(response).await,
                self.key.expose_secret(),
            );
            if status == StatusCode::BAD_REQUEST && adaptation < MAX_ADAPTATIONS {
                let adapted = match self.protocol {
                    VoiceLlmProtocol::Openai => openai::adapt(&message, tweaks),
                    VoiceLlmProtocol::Anthropic => anthropic::adapt(&message, tweaks),
                };
                if let Some(adapted) = adapted {
                    tracing::info!(
                        host,
                        "polish request refused a parameter; sending it without"
                    );
                    tweaks = adapted;
                    continue;
                }
            }
            tracing::info!(host, status = status.as_u16(), "polish request failed");
            return Err(status_error(status, &message));
        }
        Err(VoiceError::service(VoicePart::Llm, "400", "refused"))
    }

    async fn send(
        &self,
        request: &Request<'_>,
        tweaks: Tweaks,
        deadline: Instant,
        host: &str,
    ) -> Result<reqwest::Response, VoiceError> {
        let body = match self.protocol {
            VoiceLlmProtocol::Openai => openai::body(request, tweaks),
            VoiceLlmProtocol::Anthropic => anthropic::body(request, tweaks),
        };
        let body = serde_json::to_vec(&body)
            .map_err(|_| VoiceError::service(VoicePart::Llm, "request", "encode"))?;
        if body.len() > MAX_REQUEST_BYTES {
            return Err(VoiceError::service(
                VoicePart::Llm,
                "request",
                "the text is too long",
            ));
        }
        let headers = self.headers()?;
        for attempt in 0..2 {
            let sending = self
                .client
                .post(self.url.clone())
                .headers(headers.clone())
                .body(body.clone())
                .send();
            match tokio::time::timeout_at(deadline, sending).await {
                Err(_) => {
                    return Err(VoiceError::Timeout {
                        part: VoicePart::Llm,
                    });
                }
                Ok(Ok(response)) => return Ok(response),
                Ok(Err(error)) if attempt == 0 && net::is_connect_error(&error) => {
                    tracing::info!(host, "polish connection failed; trying once more");
                    tokio::time::sleep(RETRY_AFTER).await;
                }
                Ok(Err(error)) => return Err(net::request_error(VoicePart::Llm, host, &error)),
            }
        }
        Err(VoiceError::unreachable(VoicePart::Llm, host, "connect"))
    }

    fn headers(&self) -> Result<HeaderMap, VoiceError> {
        match self.protocol {
            VoiceLlmProtocol::Openai => openai::headers(&self.key),
            VoiceLlmProtocol::Anthropic => anthropic::headers(&self.key),
        }
        .ok_or(VoiceError::NotConfigured {
            part: VoicePart::Llm,
            field: "key",
        })
    }

    async fn read(
        &self,
        mut response: reqwest::Response,
        first_deadline: Instant,
        host: &str,
        on_text: &mut (dyn FnMut(&str) + Send),
    ) -> Result<String, VoiceError> {
        let is_stream = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.contains("text/event-stream"));
        if !is_stream {
            return self.read_whole(response, first_deadline, host).await;
        }
        let mut parser = sse::Parser::default();
        let mut anthropic = anthropic::Stream::default();
        let mut text = String::new();
        let mut deadline = first_deadline;
        let mut received = 0;
        loop {
            let chunk = match tokio::time::timeout_at(deadline, response.chunk()).await {
                Err(_) => {
                    return Err(VoiceError::Timeout {
                        part: VoicePart::Llm,
                    });
                }
                Ok(Err(error)) => return Err(net::request_error(VoicePart::Llm, host, &error)),
                Ok(Ok(chunk)) => chunk,
            };
            let (events, is_end) = match chunk {
                Some(chunk) => {
                    received += chunk.len();
                    if received > MAX_RESPONSE_BYTES {
                        return Err(too_large());
                    }
                    (parser.push(&chunk).map_err(|_| too_large())?, false)
                }
                None => (parser.finish().into_iter().collect(), true),
            };
            for event in &events {
                let step = match self.protocol {
                    VoiceLlmProtocol::Openai => openai::step(&event.data),
                    VoiceLlmProtocol::Anthropic => anthropic.step(&event.name, &event.data),
                };
                match step {
                    Step::Text(piece) => {
                        text.push_str(&piece);
                        if text.len() > MAX_TEXT_BYTES {
                            return Err(too_large());
                        }
                        deadline = Instant::now() + SILENCE_TIMEOUT;
                        on_text(&text);
                    }
                    Step::Thinking => deadline = Instant::now() + SILENCE_TIMEOUT,
                    Step::Nothing => {}
                    Step::Done => return Ok(text),
                    Step::Failed(message) => {
                        let message = redacted(&message, self.key.expose_secret());
                        tracing::info!(host, "polish stream reported an error");
                        return Err(stream_error(&message));
                    }
                    Step::Malformed => {
                        return Err(VoiceError::service(
                            VoicePart::Llm,
                            "stream",
                            "an event was not JSON",
                        ));
                    }
                }
            }
            if is_end {
                break;
            }
        }
        // Some services end the stream without `[DONE]`.
        if text.is_empty() {
            Err(VoiceError::service(
                VoicePart::Llm,
                "stream",
                "the stream ended without text",
            ))
        } else {
            Ok(text)
        }
    }

    async fn read_whole(
        &self,
        response: reqwest::Response,
        deadline: Instant,
        host: &str,
    ) -> Result<String, VoiceError> {
        let body = tokio::time::timeout_at(deadline, capped(response, MAX_RESPONSE_BYTES))
            .await
            .map_err(|_| VoiceError::Timeout {
                part: VoicePart::Llm,
            })?
            .map_err(|error| match error {
                Capped::TooLarge => too_large(),
                Capped::Request(error) => net::request_error(VoicePart::Llm, host, &error),
            })?;
        let body: Value = serde_json::from_slice(&body).map_err(|_| {
            VoiceError::service(VoicePart::Llm, "answer", "the answer was not JSON")
        })?;
        let text = match self.protocol {
            VoiceLlmProtocol::Openai => openai::whole(&body),
            VoiceLlmProtocol::Anthropic => anthropic::whole(&body),
        };
        text.ok_or_else(|| VoiceError::service(VoicePart::Llm, "answer", "the answer had no text"))
    }

    /// The error a refused request carries, in its service's shape, else its raw text.
    async fn error_message(&self, response: reqwest::Response) -> String {
        let body = capped(response, MAX_ERROR_BYTES).await.unwrap_or_default();
        let text = String::from_utf8_lossy(&body).into_owned();
        let Ok(json) = serde_json::from_str::<Value>(&text) else {
            return text;
        };
        let Some(error) = json.get("error") else {
            return text;
        };
        match self.protocol {
            VoiceLlmProtocol::Openai => openai::error_text(error),
            VoiceLlmProtocol::Anthropic => anthropic::error_text(error),
        }
    }
}

fn too_large() -> VoiceError {
    VoiceError::service(
        VoicePart::Llm,
        "stream",
        "the answer is larger than allowed",
    )
}

/// An HTTP status other than success.
pub(crate) fn status_error(status: StatusCode, message: &str) -> VoiceError {
    let part = VoicePart::Llm;
    match status.as_u16() {
        401 | 403 => VoiceError::Auth { part },
        402 | 429 => VoiceError::Quota { part },
        408 | 504 | 524 => VoiceError::Timeout { part },
        code => match classify(message) {
            Some(refusal) => refusal.error(part),
            None => VoiceError::service(part, code.to_string(), message),
        },
    }
}

/// An error event inside a stream: Anthropic's error types first, then its words.
pub(crate) fn stream_error(message: &str) -> VoiceError {
    let part = VoicePart::Llm;
    let kind = message.split_whitespace().next().unwrap_or_default();
    match kind {
        "authentication_error" | "permission_error" => VoiceError::Auth { part },
        "rate_limit_error" | "billing_error" => VoiceError::Quota { part },
        "timeout_error" => VoiceError::Timeout { part },
        _ => match classify(message) {
            Some(refusal) => refusal.error(part),
            None => VoiceError::service(part, "stream", message),
        },
    }
}

enum Capped {
    TooLarge,
    Request(reqwest::Error),
}

/// The body up to `limit` bytes; reading stops as soon as it is passed.
async fn capped(mut response: reqwest::Response, limit: usize) -> Result<Vec<u8>, Capped> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(Capped::Request)? {
        if body.len() + chunk.len() > limit {
            return Err(Capped::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// Lets through at most one update every `every`.
pub(crate) struct Throttle {
    every: Duration,
    last: Option<Instant>,
}

impl Throttle {
    pub(crate) fn new(every: Duration) -> Self {
        Self { every, last: None }
    }

    pub(crate) fn is_due(&mut self) -> bool {
        let now = Instant::now();
        if self.last.is_some_and(|last| now < last + self.every) {
            return false;
        }
        self.last = Some(now);
        true
    }
}

#[cfg(test)]
mod tests;
