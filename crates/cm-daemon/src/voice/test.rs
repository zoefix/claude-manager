//! `voice.test`: the speech service with half a second of silence, or the language model
//! with one sample sentence, using the stored keys. A failure is told in the app's language.

use std::time::{Duration, Instant};

use cm_model::{VOICE_STYLE_PROMPT, VoicePart, VoiceStyle};
use cm_proto::VoiceTest;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::asr::{self, Command};
use super::error::VoiceError;
use super::{millis, prompt, recognizer};
use crate::daemon::Daemon;

/// Half a second of 16 kHz 16-bit mono silence.
const SILENCE_BYTES: usize = 16_000;
const TEST_TIMEOUT: Duration = Duration::from_secs(40);
/// What the language model is asked to polish: a request with a filler, in Simplified
/// Chinese as the recognizer writes it.
const SAMPLE: &str = "嗯 帮我看一下 这个函数 为什么 会返回 空值";

pub(crate) async fn run(daemon: &Daemon, part: VoicePart) -> VoiceTest {
    let started = Instant::now();
    let outcome = tokio::time::timeout(TEST_TIMEOUT, async {
        match part {
            VoicePart::Asr => recognize_silence(daemon).await.map(|()| String::new()),
            VoicePart::Llm => polish_sample(daemon).await,
        }
    })
    .await
    .unwrap_or(Err(VoiceError::Timeout { part }));
    let latency_ms = millis(started.elapsed());
    match outcome {
        Ok(message) => {
            tracing::info!(%part, latency_ms, "voice service test passed");
            VoiceTest {
                is_ok: true,
                message,
                latency_ms,
            }
        }
        Err(error) => {
            tracing::info!(%part, error = %error, "voice service test failed");
            let text = cm_proto::catalog::describe(&error.to_api(), daemon.language());
            VoiceTest {
                is_ok: false,
                message: format!("{}\n{}", text.title, text.hint),
                latency_ms,
            }
        }
    }
}

/// Silence is no speech, which still proves the key and the connection.
async fn recognize_silence(daemon: &Daemon) -> Result<(), VoiceError> {
    let settings = daemon.preferences.borrow().voice.clone();
    let language = prompt::output_language(settings.output_language, daemon.language());
    let (setup, _route) = recognizer(daemon, &settings, language).await?;
    let (commands, receiver) = mpsc::channel(2);
    let _ = commands.try_send(Command::Audio(vec![0; SILENCE_BYTES]));
    let _ = commands.try_send(Command::Finish);
    match asr::run(setup, receiver, CancellationToken::new(), |_, _| {}).await {
        Ok(_) | Err(VoiceError::NoSpeech) => Ok(()),
        Err(error) => Err(error),
    }
}

async fn polish_sample(daemon: &Daemon) -> Result<String, VoiceError> {
    let settings = daemon.preferences.borrow().voice.clone();
    let style = match settings.style(None) {
        Some(style) if !style.is_raw() => style.clone(),
        _ => VoiceStyle {
            id: VOICE_STYLE_PROMPT.to_owned(),
            name: String::new(),
            prompt: String::new(),
            is_builtin: true,
        },
    };
    super::try_polish(daemon, &settings, &style, SAMPLE, &mut |_| {}).await
}
