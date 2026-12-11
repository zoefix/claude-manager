//! Volcengine streaming speech recognition (「大模型流式语音识别API」, the optimized two-way
//! mode `bigmodel_async`): the full client request, audio packets as they come, the last
//! packet, and the results the service sends back as the text changes.

use std::time::Duration;

use cm_model::VoicePart;
use futures::{SinkExt, StreamExt};
use secrecy::ExposeSecret;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::Message;
use tokio_util::sync::CancellationToken;
use url::Url;

use super::error::{VoiceError, bounded, redacted};
use super::net;

pub(crate) mod frame;
pub(crate) mod request;
mod socket;

pub(crate) use socket::Credentials;

/// 200 ms of 16 kHz 16-bit mono, the packet size the service works best with.
pub(crate) const PACKET_BYTES: usize = 6400;
/// After the last packet, the final result must come within this.
const FINAL_TIMEOUT: Duration = Duration::from_secs(15);
/// A recording without audio for this long ends.
pub(crate) const IDLE_TIMEOUT: Duration = Duration::from_secs(30);

/// Documented error codes (〈错误码〉).
const EMPTY_AUDIO: u32 = 45_000_002;
const WAIT_TIMEOUT: u32 = 45_000_081;

/// What the session sends the recognizer.
#[derive(Debug)]
pub(crate) enum Command {
    Audio(Vec<u8>),
    /// No more audio: send the last packet and wait for the final result.
    Finish,
}

/// Everything one recognition needs.
pub(crate) struct Setup {
    pub(crate) client: reqwest::Client,
    pub(crate) endpoint: Url,
    pub(crate) credentials: Credentials,
    /// The full client request's JSON.
    pub(crate) parameters: Vec<u8>,
    pub(crate) timeouts: Timeouts,
}

/// How long the recognizer waits for audio, and for the final result after the last packet.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Timeouts {
    pub(crate) idle: Duration,
    pub(crate) last: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            idle: IDLE_TIMEOUT,
            last: FINAL_TIMEOUT,
        }
    }
}

/// Recognizes until the final result, the session's end, or a failure. `on_text` hears the
/// whole transcript each time it changes, and the final one with `true`.
pub(crate) async fn run(
    setup: Setup,
    mut commands: mpsc::Receiver<Command>,
    cancel: CancellationToken,
    mut on_text: impl FnMut(&str, bool),
) -> Result<String, VoiceError> {
    let host = net::host_of(&setup.endpoint);
    let socket = tokio::select! {
        () = cancel.cancelled() => return Err(VoiceError::Cancelled),
        opened = socket::open(&setup.client, &setup.endpoint, &setup.credentials) => opened?,
    };
    let (mut sink, mut stream) = socket.split();
    let first = frame::full_request(&setup.parameters).map_err(|_| internal("request"))?;
    sink.send(Message::Binary(first.into()))
        .await
        .map_err(|_| VoiceError::unreachable(VoicePart::Asr, &host, "send"))?;
    let key = setup.credentials.key.expose_secret();
    let mut text = String::new();
    let timeouts = setup.timeouts;
    let mut deadline = Instant::now() + timeouts.idle;
    let mut is_finishing = false;
    loop {
        tokio::select! {
            () = cancel.cancelled() => return Err(VoiceError::Cancelled),
            () = tokio::time::sleep_until(deadline) => {
                return Err(if is_finishing {
                    VoiceError::Timeout { part: VoicePart::Asr }
                } else {
                    VoiceError::Idle
                });
            }
            command = commands.recv(), if !is_finishing => match command {
                Some(Command::Audio(pcm)) => {
                    for chunk in pcm.chunks(PACKET_BYTES) {
                        let packet = frame::audio(chunk, false).map_err(|_| internal("audio"))?;
                        sink.send(Message::Binary(packet.into()))
                            .await
                            .map_err(|_| VoiceError::unreachable(VoicePart::Asr, &host, "send"))?;
                    }
                    deadline = Instant::now() + timeouts.idle;
                }
                Some(Command::Finish) => {
                    let last = frame::audio(&[], true).map_err(|_| internal("audio"))?;
                    sink.send(Message::Binary(last.into()))
                        .await
                        .map_err(|_| VoiceError::unreachable(VoicePart::Asr, &host, "send"))?;
                    is_finishing = true;
                    deadline = Instant::now() + timeouts.last;
                }
                // The session went away without finishing.
                None => return Err(VoiceError::Cancelled),
            },
            message = stream.next() => {
                let bytes = match message {
                    Some(Ok(Message::Binary(bytes))) => bytes,
                    Some(Ok(Message::Close(_))) | None if is_finishing && !text.is_empty() => {
                        return Ok(text);
                    }
                    Some(Ok(Message::Close(frame))) => {
                        let reason = frame.map(|frame| frame.reason.to_string()).unwrap_or_default();
                        tracing::info!(host, "speech recognition closed the connection");
                        return Err(VoiceError::service(
                            VoicePart::Asr,
                            "closed",
                            &redacted(&reason, key),
                        ));
                    }
                    Some(Ok(_)) => continue,
                    Some(Err(_)) | None => {
                        return Err(VoiceError::unreachable(VoicePart::Asr, &host, "connection lost"));
                    }
                };
                match frame::parse(&bytes) {
                    Ok(frame::ServerMessage::Response { is_last, payload, .. }) => {
                        if let Some(latest) = request::result_text(&payload)
                            && latest != text
                        {
                            text = latest;
                            on_text(&text, false);
                        }
                        if is_last {
                            on_text(&text, true);
                            return Ok(text);
                        }
                    }
                    Ok(frame::ServerMessage::Error { code, message }) => {
                        tracing::info!(host, code, "speech recognition reported an error");
                        return Err(server_error(
                            code,
                            &redacted(&message, key),
                            &setup.credentials.resource_id,
                        ));
                    }
                    Err(error) => {
                        tracing::info!(host, %error, "speech recognition sent an unreadable message");
                        return Err(VoiceError::service(VoicePart::Asr, "protocol", &error.to_string()));
                    }
                }
            }
        }
    }
}

fn internal(what: &str) -> VoiceError {
    VoiceError::service(VoicePart::Asr, "internal", what)
}

/// An error message from the service, by its documented code, else by its words.
fn server_error(code: u32, message: &str, resource: &str) -> VoiceError {
    let part = VoicePart::Asr;
    match (code, classify(message)) {
        (EMPTY_AUDIO, _) => VoiceError::NoSpeech,
        (WAIT_TIMEOUT, _) => VoiceError::Timeout { part },
        (_, Some(Refusal::Resource)) => VoiceError::ResourceNotGranted {
            resource: resource.to_owned(),
        },
        (_, Some(kind)) => kind.error(part),
        (_, None) => VoiceError::service(part, code.to_string(), &bounded(message)),
    }
}

/// What a service's own words say went wrong, when they say it clearly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    Auth,
    Quota,
    /// The key is fine, but the resource it asks for is not granted or activated.
    Resource,
}

impl Refusal {
    /// A resource refusal counts as a refused key where there is no resource to name.
    pub(crate) fn error(self, part: VoicePart) -> VoiceError {
        match self {
            Self::Auth | Self::Resource => VoiceError::Auth { part },
            Self::Quota => VoiceError::Quota { part },
        }
    }
}

/// Resource words win over quota words, which win over key words: a refusal for lack of
/// quota or of a resource often mentions the key too.
pub(crate) fn classify(text: &str) -> Option<Refusal> {
    const RESOURCE: [&str; 5] = [
        "not granted",
        "not activated",
        "not enabled",
        "未开通",
        "未開通",
    ];
    const QUOTA: [&str; 7] = [
        "quota",
        "exceeded",
        "insufficient",
        "balance",
        "rate limit",
        "too many requests",
        "concurrency",
    ];
    const AUTH: [&str; 8] = [
        "unauthorized",
        "authenticat",
        "invalid token",
        "access key",
        "access token",
        "app key",
        "api key",
        "permission",
    ];
    let text = text.to_ascii_lowercase();
    if RESOURCE.iter().any(|word| text.contains(word)) {
        Some(Refusal::Resource)
    } else if QUOTA.iter().any(|word| text.contains(word)) {
        Some(Refusal::Quota)
    } else if AUTH.iter().any(|word| text.contains(word)) {
        Some(Refusal::Auth)
    } else {
        None
    }
}

#[cfg(test)]
mod tests;
