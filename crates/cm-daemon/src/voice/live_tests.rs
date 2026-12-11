//! Checks against the real services, ignored by default: they send audio and text to the
//! services with the person's own keys, read from the environment only and never printed.
//! Run them by hand on a computer with network access:
//!
//! ```sh
//! CM_TEST_VOLC_API_KEY=… \
//! CM_TEST_LLM_PROTOCOL=openai CM_TEST_LLM_BASE_URL=https://api.openai.com/v1 \
//! CM_TEST_LLM_KEY=… CM_TEST_LLM_MODEL=… \
//! TMPDIR=/private/tmp/cmvd cargo test -p cm-daemon --lib voice::live_tests -- --ignored --nocapture --test-threads=1
//! ```
//!
//! Optional: `CM_TEST_VOLC_RESOURCE_ID` (default `volc.seedasr.sauc.duration`),
//! `CM_TEST_VOLC_ENDPOINT`, `CM_TEST_VOLC_AUDIO` (a file of 16 kHz mono 16-bit little-endian
//! PCM to recognize). The key is the new console's API key. A test whose variables are
//! missing says so and passes.

use std::time::Duration;

use cm_model::{
    Language, VOICE_ASR_ENDPOINT, VOICE_ASR_RESOURCE_ID, VOICE_STYLE_PROMPT, VoiceLlmProtocol,
    VoiceStyle,
};
use secrecy::SecretString;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use url::Url;

use super::asr::{self, Command};
use super::error::VoiceError;
use super::net::{self, Protocol, Route};
use super::{models, polish, prompt};

fn variable(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

fn recognizer(key: &str) -> Option<asr::Setup> {
    let endpoint =
        variable("CM_TEST_VOLC_ENDPOINT").unwrap_or_else(|| VOICE_ASR_ENDPOINT.to_owned());
    Some(asr::Setup {
        client: net::client(&Route::direct(), Protocol::Http1).ok()?,
        endpoint: Url::parse(&endpoint).ok()?,
        credentials: asr::Credentials {
            key: SecretString::from(key.to_owned()),
            resource_id: variable("CM_TEST_VOLC_RESOURCE_ID")
                .unwrap_or_else(|| VOICE_ASR_RESOURCE_ID.to_owned()),
        },
        parameters: serde_json::to_vec(&asr::request::parameters(
            &["Claude Manager".to_owned()],
            Language::ZhTw,
        ))
        .ok()?,
        timeouts: asr::Timeouts::default(),
    })
}

async fn recognize(setup: asr::Setup, audio: Vec<u8>) -> Result<String, VoiceError> {
    let (commands, receiver) = mpsc::channel(4);
    let sending = tokio::spawn(async move {
        for chunk in audio.chunks(asr::PACKET_BYTES) {
            if commands.send(Command::Audio(chunk.to_vec())).await.is_err() {
                return;
            }
            // Twice as fast as speech, as a recording would come.
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let _ = commands.send(Command::Finish).await;
    });
    let result = asr::run(
        setup,
        receiver,
        CancellationToken::new(),
        |text, is_final| {
            println!("partial (final: {is_final}): {text}");
        },
    )
    .await;
    sending.abort();
    result
}

#[tokio::test]
#[ignore = "sends audio to Volcengine with the key in CM_TEST_VOLC_API_KEY"]
async fn volcengine_accepts_the_key_and_half_a_second_of_silence() {
    let Some(setup) = variable("CM_TEST_VOLC_API_KEY").and_then(|key| recognizer(&key)) else {
        println!("CM_TEST_VOLC_API_KEY is not set; skipped");
        return;
    };
    let result = recognize(setup, vec![0; 16_000]).await;
    println!("outcome: {:?}", result.as_ref().map(String::len));
    assert!(
        matches!(result, Ok(_) | Err(VoiceError::NoSpeech)),
        "{result:?}"
    );
}

#[tokio::test]
#[ignore = "sends a recording to Volcengine with the key in CM_TEST_VOLC_API_KEY"]
async fn volcengine_recognizes_a_recording() {
    let (Some(setup), Some(path)) = (
        variable("CM_TEST_VOLC_API_KEY").and_then(|key| recognizer(&key)),
        variable("CM_TEST_VOLC_AUDIO"),
    ) else {
        println!("CM_TEST_VOLC_API_KEY or CM_TEST_VOLC_AUDIO is not set; skipped");
        return;
    };
    let audio = std::fs::read(path).unwrap();
    let transcript = recognize(setup, audio).await.unwrap();
    println!("transcript: {transcript}");
    assert!(!transcript.is_empty());
}

#[tokio::test]
#[ignore = "connects to Volcengine with a wrong key"]
async fn volcengine_refuses_a_wrong_key() {
    // Only alongside the real key's checks, so a bare `--ignored` run stays offline.
    let Some(setup) = variable("CM_TEST_VOLC_API_KEY").and_then(|_| recognizer("not-a-real-key"))
    else {
        println!("CM_TEST_VOLC_API_KEY is not set; skipped");
        return;
    };
    let result = recognize(setup, vec![0; 6400]).await;
    println!("outcome: {result:?}");
    assert!(matches!(result, Err(VoiceError::Auth { .. })), "{result:?}");
}

fn polisher(key: &str) -> Option<polish::Polisher> {
    let protocol: VoiceLlmProtocol = variable("CM_TEST_LLM_PROTOCOL")
        .unwrap_or_else(|| "openai".to_owned())
        .parse()
        .ok()?;
    let base = variable("CM_TEST_LLM_BASE_URL").unwrap_or_else(|| match protocol {
        VoiceLlmProtocol::Openai => cm_model::VOICE_OPENAI_BASE_URL.to_owned(),
        VoiceLlmProtocol::Anthropic => cm_model::VOICE_ANTHROPIC_BASE_URL.to_owned(),
    });
    Some(polish::Polisher {
        client: net::client(&Route::direct(), Protocol::Any).ok()?,
        protocol,
        url: Url::parse(&polish::endpoint(protocol, &base)).ok()?,
        key: SecretString::from(key.to_owned()),
        model: variable("CM_TEST_LLM_MODEL")?,
        temperature: 0.3,
        max_tokens: 4096,
        first_timeout: Duration::from_secs(60),
    })
}

fn sample_prompt() -> prompt::Prompt {
    prompt::compose(&prompt::Parts {
        style: VoiceStyle::builtin_prompt(VOICE_STYLE_PROMPT, Language::ZhTw).unwrap_or_default(),
        language: Language::ZhTw,
        glossary: &["useVoice".to_owned()],
        transcript: "嗯 帮我把 use voice 这个 hook 改成异步的 然后 加一个单元测试 不对 加两个 不要改动现有的接口",
    })
}

#[tokio::test]
#[ignore = "polishes a sample with the model and key in CM_TEST_LLM_*"]
async fn the_language_model_polishes_a_sample() {
    let Some(polisher) = variable("CM_TEST_LLM_KEY").and_then(|key| polisher(&key)) else {
        println!("CM_TEST_LLM_KEY or CM_TEST_LLM_MODEL is not set; skipped");
        return;
    };
    let mut updates = 0;
    let answer = polisher
        .polish(&sample_prompt(), &mut |_| updates += 1)
        .await
        .unwrap();
    let text = polish::clean(&answer);
    println!("updates: {updates}\npolished:\n{text}");
    assert!(!text.is_empty());
}

#[tokio::test]
#[ignore = "calls the language model service with a wrong key"]
async fn the_language_model_refuses_a_wrong_key() {
    let Some(polisher) = variable("CM_TEST_LLM_KEY").and_then(|_| polisher("sk-not-a-real-key"))
    else {
        println!("CM_TEST_LLM_KEY or CM_TEST_LLM_MODEL is not set; skipped");
        return;
    };
    let result = polisher.polish(&sample_prompt(), &mut |_| {}).await;
    println!("outcome: {result:?}");
    assert!(matches!(result, Err(VoiceError::Auth { .. })), "{result:?}");
}

#[tokio::test]
#[ignore = "lists the models of the service in CM_TEST_LLM_* with its key"]
async fn the_language_model_service_lists_its_models() {
    let Some(polisher) = variable("CM_TEST_LLM_KEY").and_then(|key| polisher(&key)) else {
        println!("CM_TEST_LLM_KEY or CM_TEST_LLM_MODEL is not set; skipped");
        return;
    };
    let base = variable("CM_TEST_LLM_BASE_URL").unwrap_or_default();
    let base = if base.is_empty() {
        cm_model::VoiceLlm {
            protocol: polisher.protocol,
            ..cm_model::VoiceLlm::default()
        }
        .base_url()
        .to_owned()
    } else {
        base
    };
    let result = models::listed(&polisher.client, polisher.protocol, &base, &polisher.key).await;
    match result {
        Ok(listed) => {
            let tidy = models::parse::tidy(listed);
            println!(
                "{} chat models; first: {:?}",
                tidy.len(),
                tidy.iter()
                    .take(10)
                    .map(|model| &model.id)
                    .collect::<Vec<_>>()
            );
        }
        Err(VoiceError::ModelsUnsupported) => println!("the service lists no models"),
        Err(error) => panic!("{error:?}"),
    }
}
