//! Voice input (`docs/voice-input.md`): the app records and sends audio; the daemon
//! recognizes it with Volcengine's streaming speech recognition and polishes the transcript
//! with the person's language model. Keys stay in the keychain and in this process.

use std::time::{Duration, Instant};

use base64::Engine as _;
use cm_model::{Language, VoicePart, VoicePreferences, VoiceStyle};
use cm_proto::{
    ApiError, Event, FinishVoice, MAX_VOICE_CHUNK_BYTES, MAX_VOICE_POLISH_BYTES, PolishVoice,
    SetVoiceKey, StartVoice, TestVoice, VoiceAudio, VoicePartial, VoicePolishing, VoiceResult,
    VoiceStatus, VoiceTarget, VoiceTest,
};

use crate::daemon::Daemon;

mod asr;
mod error;
mod keys;
#[cfg(test)]
mod live_tests;
mod models;
mod net;
mod polish;
mod prompt;
mod session;
mod test;

use error::VoiceError;

/// `voice.polishing` events, at most about ten a second.
const POLISHING_EVERY: Duration = Duration::from_millis(100);

/// The recording under way, if any.
#[derive(Default)]
pub(crate) struct Voice {
    sessions: session::Sessions,
}

pub(crate) async fn start(daemon: &Daemon, params: StartVoice) -> Result<(), ApiError> {
    let id = session_id(&params.session)?;
    if daemon.voice.sessions.is_busy() {
        return Err(ApiError::new(
            cm_proto::ErrorCode::Busy,
            "another recording is under way",
        ));
    }
    let settings = daemon.preferences.borrow().voice.clone();
    let language = prompt::output_language(settings.output_language, daemon.language());
    let recognition = recognizer(daemon, &settings, language)
        .await
        .map_err(|error| error.to_api())?;
    let events = daemon.events.clone();
    let session = id.clone();
    daemon
        .voice
        .sessions
        .begin(&id, move |commands, cancel| async move {
            let (setup, _route) = recognition;
            asr::run(setup, commands, cancel, |text, is_final| {
                events.publish(Event::VoicePartial(VoicePartial {
                    session: session.clone(),
                    text: text.to_owned(),
                    is_final,
                }));
            })
            .await
        })?;
    tracing::info!("voice recording started");
    Ok(())
}

pub(crate) fn audio(daemon: &Daemon, params: VoiceAudio) -> Result<(), ApiError> {
    let VoiceAudio { session, seq, pcm } = params;
    // Base64 of 64 KiB is under 88 KiB; anything longer is refused before decoding.
    if pcm.len() > MAX_VOICE_CHUNK_BYTES.div_ceil(3) * 4 + 4 {
        return Err(too_large_chunk());
    }
    let pcm = base64::engine::general_purpose::STANDARD
        .decode(pcm.as_bytes())
        .map_err(|_| {
            ApiError::invalid_request("the audio is not base64").with_param("field", "pcm")
        })?;
    if pcm.len() > MAX_VOICE_CHUNK_BYTES {
        return Err(too_large_chunk());
    }
    if pcm.len() % 2 != 0 {
        return Err(
            ApiError::invalid_request("16-bit audio has an even number of bytes")
                .with_param("field", "pcm"),
        );
    }
    daemon.voice.sessions.push(&session, seq, pcm)
}

pub(crate) async fn finish(daemon: &Daemon, params: FinishVoice) -> Result<VoiceResult, ApiError> {
    let settings = daemon.preferences.borrow().voice.clone();
    let style = style(&settings, params.style.as_deref())?.clone();
    let finishing = daemon.voice.sessions.finish(&params.session).await?;
    let started = Instant::now();
    let transcript = match finishing.task.await {
        Ok(Ok(transcript)) => transcript,
        Ok(Err(error)) => return Err(error.to_api()),
        Err(error) => return Err(crate::errors::api(error)),
    };
    let asr_ms = millis(started.elapsed());
    let transcript = transcript.trim().to_owned();
    if transcript.is_empty() {
        return Err(VoiceError::NoSpeech.to_api());
    }
    let events = daemon.events.clone();
    let session = params.session.clone();
    let mut throttle = polish::Throttle::new(POLISHING_EVERY);
    let mut on_text = move |text: &str| {
        if throttle.is_due() {
            events.publish(Event::VoicePolishing(VoicePolishing {
                session: session.clone(),
                text: polish::clean(text),
            }));
        }
    };
    let result = tokio::select! {
        () = finishing.cancel.cancelled() => return Err(VoiceError::Cancelled.to_api()),
        result = polished(daemon, &settings, &style, transcript, &mut on_text) => result,
    };
    Ok(VoiceResult { asr_ms, ..result })
}

pub(crate) fn cancel(daemon: &Daemon, params: &VoiceTarget) {
    daemon.voice.sessions.cancel(&params.session);
}

pub(crate) async fn polish(daemon: &Daemon, params: PolishVoice) -> Result<VoiceResult, ApiError> {
    if params.text.len() > MAX_VOICE_POLISH_BYTES {
        return Err(ApiError::invalid_request("the text is too long")
            .with_param("field", "text")
            .with_param("max", MAX_VOICE_POLISH_BYTES));
    }
    let settings = daemon.preferences.borrow().voice.clone();
    let style = style(&settings, params.style.as_deref())?.clone();
    Ok(polished(daemon, &settings, &style, params.text, &mut |_| {}).await)
}

pub(crate) async fn test(daemon: &Daemon, params: TestVoice) -> VoiceTest {
    test::run(daemon, params.part).await
}

pub(crate) async fn models(
    daemon: &Daemon,
    params: cm_proto::ListVoiceModels,
) -> Result<cm_proto::VoiceModels, ApiError> {
    models::list(daemon, params).await
}

pub(crate) async fn status(daemon: &Daemon) -> Result<VoiceStatus, ApiError> {
    keys::status(daemon).await
}

pub(crate) async fn set_key(daemon: &Daemon, params: SetVoiceKey) -> Result<VoiceStatus, ApiError> {
    keys::set(daemon, params).await
}

/// Removing all data: whatever is recording ends and both keys go.
pub(crate) async fn forget(daemon: &Daemon) {
    daemon.voice.sessions.cancel_all();
    keys::forget(&daemon.secrets).await;
}

/// The app's UUID for a recording, kept as the app wrote it: the other methods and the events
/// name it the same way.
fn session_id(text: &str) -> Result<String, ApiError> {
    uuid::Uuid::try_parse(text)
        .map(|_| text.to_owned())
        .map_err(|_| {
            ApiError::invalid_request("the session is not a UUID").with_param("field", "session")
        })
}

fn too_large_chunk() -> ApiError {
    ApiError::invalid_request("the audio chunk is too large")
        .with_param("field", "pcm")
        .with_param("max", MAX_VOICE_CHUNK_BYTES)
}

fn style<'a>(settings: &'a VoicePreferences, id: Option<&str>) -> Result<&'a VoiceStyle, ApiError> {
    settings
        .style(id)
        .ok_or_else(|| ApiError::not_found("style", id.unwrap_or(&settings.active_style)))
}

fn millis(duration: Duration) -> u32 {
    u32::try_from(duration.as_millis()).unwrap_or(u32::MAX)
}

/// The recognizer's setup and the route it holds, checked before the recording is taken on.
async fn recognizer(
    daemon: &Daemon,
    settings: &VoicePreferences,
    language: Language,
) -> Result<(asr::Setup, net::Route), VoiceError> {
    let endpoint = net::service_url(settings.asr.endpoint(), "wss", "ws", VoicePart::Asr)?;
    let key = keys::required(&daemon.secrets, VoicePart::Asr).await?;
    let route = net::route(daemon, settings.proxy).await?;
    let client = net::client(&route, net::Protocol::Http1)?;
    let parameters = asr::request::parameters(&settings.glossary, language);
    let setup = asr::Setup {
        client,
        endpoint,
        credentials: asr::Credentials {
            key,
            resource_id: settings.asr.resource_id.clone(),
        },
        parameters: serde_json::to_vec(&parameters)
            .map_err(|_| VoiceError::service(VoicePart::Asr, "request", "encode"))?,
        timeouts: asr::Timeouts::default(),
    };
    Ok((setup, route))
}

/// The language model's setup and the route it holds.
async fn polisher(
    daemon: &Daemon,
    settings: &VoicePreferences,
) -> Result<(polish::Polisher, net::Route), VoiceError> {
    let llm = &settings.llm;
    if llm.model.is_empty() {
        return Err(VoiceError::NotConfigured {
            part: VoicePart::Llm,
            field: "model",
        });
    }
    let key = keys::required(&daemon.secrets, VoicePart::Llm).await?;
    let url = net::service_url(
        &polish::endpoint(llm.protocol, llm.base_url()),
        "https",
        "http",
        VoicePart::Llm,
    )?;
    let route = net::route(daemon, settings.proxy).await?;
    let client = net::client(&route, net::Protocol::Any)?;
    let polisher = polish::Polisher {
        client,
        protocol: llm.protocol,
        url,
        key,
        model: llm.model.clone(),
        temperature: llm.temperature.0,
        max_tokens: llm.max_tokens,
        first_timeout: Duration::from_secs(u64::from(llm.timeout_secs)),
    };
    Ok((polisher, route))
}

/// `transcript` polished in `style`, or as it is with the reason when that failed. 「原文」
/// skips the model.
async fn polished(
    daemon: &Daemon,
    settings: &VoicePreferences,
    style: &VoiceStyle,
    transcript: String,
    on_text: &mut (dyn FnMut(&str) + Send),
) -> VoiceResult {
    let unpolished = VoiceResult {
        text: transcript.clone(),
        transcript,
        is_polished: false,
        polish_error: None,
        asr_ms: 0,
        polish_ms: 0,
    };
    if style.is_raw() {
        return unpolished;
    }
    let started = Instant::now();
    let outcome = try_polish(daemon, settings, style, &unpolished.transcript, on_text).await;
    let polish_ms = millis(started.elapsed());
    match outcome {
        Ok(text) => VoiceResult {
            text,
            is_polished: true,
            polish_ms,
            ..unpolished
        },
        Err(error) => {
            tracing::info!(reason = ?error.polish_reason(), "polishing failed; using the transcript");
            VoiceResult {
                polish_error: Some(error.polish_reason()),
                polish_ms,
                ..unpolished
            }
        }
    }
}

/// `transcript` polished in `style`, cleaned, or why not.
async fn try_polish(
    daemon: &Daemon,
    settings: &VoicePreferences,
    style: &VoiceStyle,
    transcript: &str,
    on_text: &mut (dyn FnMut(&str) + Send),
) -> Result<String, VoiceError> {
    let (polisher, _route) = polisher(daemon, settings).await?;
    let app_language = daemon.language();
    let prompt = prompt::compose(&prompt::Parts {
        style: style.effective_prompt(app_language),
        language: prompt::output_language(settings.output_language, app_language),
        glossary: &settings.glossary,
        transcript,
    });
    let answer = polisher.polish(&prompt, on_text).await?;
    let text = polish::clean(&answer);
    if text.is_empty() {
        Err(VoiceError::EmptyOutput)
    } else {
        Ok(text)
    }
}
