//! Voice input against an in-process daemon: its settings, keys that can be stored but never
//! read, the refusals before anything is set up, and a whole recording against stand-in
//! speech and language model services on this computer (nothing leaves the machine).
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::io::{Read, Write};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_client::Client;
use cm_model::{VoicePart, VoicePreferences, VoiceTemperature};
use cm_proto::{
    ErrorCode, Event, FinishVoice, PolishVoice, PreferencesPatch, RESET_CONFIRMATION, ResetParams,
    SetVoiceKey, StartVoice, TestVoice, VoiceAudio, VoiceKey, VoicePolishError, VoiceStatus,
    VoiceTarget, method,
};
use common::{TestDaemon, next_event};
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use futures::{SinkExt, StreamExt};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

const SESSION: &str = "6f1c7a52-8a83-4d4c-9b0e-0d6c2f4b1a10";

async fn voice(client: &Client) -> VoicePreferences {
    client.call::<method::PrefsGet>(()).await.unwrap().voice
}

async fn save(client: &Client, voice: VoicePreferences) -> VoicePreferences {
    client
        .call::<method::PrefsUpdate>(PreferencesPatch {
            voice: Some(voice),
            ..PreferencesPatch::default()
        })
        .await
        .unwrap()
        .voice
}

async fn set_key(client: &Client, part: VoicePart, key: Option<&str>) -> VoiceStatus {
    client
        .call::<method::VoiceSetKey>(SetVoiceKey {
            part,
            key: key.map(VoiceKey::new),
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn settings_are_tidied_and_checked() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let current = voice(&client).await;
    assert!(!current.enabled);
    assert_eq!(current.styles.len(), 3);
    let saved = save(
        &client,
        VoicePreferences {
            enabled: true,
            styles: Vec::new(),
            active_style: "gone".into(),
            glossary: vec![" Tauri ".into(), "Tauri".into()],
            ..current.clone()
        },
    )
    .await;
    assert!(saved.enabled);
    let ids: Vec<&str> = saved.styles.iter().map(|style| style.id.as_str()).collect();
    assert_eq!(ids, ["prompt", "light", "raw"]);
    assert_eq!(saved.active_style, "prompt");
    assert_eq!(saved.glossary, ["Tauri"]);
    let mut hot = saved.clone();
    hot.llm.temperature = VoiceTemperature(3.0);
    let refused = client
        .call::<method::PrefsUpdate>(PreferencesPatch {
            voice: Some(hot),
            ..PreferencesPatch::default()
        })
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidRequest);
    assert_eq!(refused.param("key"), Some("voice.llm.temperature"));
    assert_eq!(voice(&client).await, saved, "nothing changed");
}

#[tokio::test]
async fn keys_are_stored_but_never_shown() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let keys = |status: VoiceStatus| (status.has_asr_key, status.has_llm_key);
    let status = client.call::<method::VoiceStatusGet>(()).await.unwrap();
    assert_eq!(keys(status.clone()), (false, false));
    let builtin: Vec<&str> = status
        .builtin_styles
        .iter()
        .map(|style| style.id.as_str())
        .collect();
    assert_eq!(builtin, ["prompt", "light", "raw"]);
    assert!(!status.builtin_styles[0].prompt.is_empty());
    let stored = set_key(&client, VoicePart::Llm, Some("  sk-test  ")).await;
    assert!(stored.has_llm_key && !stored.has_asr_key);
    assert_eq!(
        cm_platform::SecretStore::voice_key(daemon.secrets.as_ref(), VoicePart::Llm)
            .unwrap()
            .unwrap()
            .as_slice(),
        b"sk-test"
    );
    let spaced = client
        .call::<method::VoiceSetKey>(SetVoiceKey {
            part: VoicePart::Asr,
            key: Some(VoiceKey::new("two words")),
        })
        .await
        .unwrap_err();
    assert_eq!(spaced.code, ErrorCode::InvalidRequest);
    assert_eq!(
        keys(set_key(&client, VoicePart::Llm, None).await),
        (false, false)
    );
}

#[tokio::test]
async fn nothing_records_or_polishes_before_it_is_set_up() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let start = |session: &str| {
        client.call::<method::VoiceStartSession>(StartVoice {
            session: session.to_owned(),
        })
    };
    assert_eq!(
        start("not-a-uuid").await.unwrap_err().code,
        ErrorCode::InvalidRequest
    );
    let missing = start(SESSION).await.unwrap_err();
    assert_eq!(missing.code, ErrorCode::VoiceNotConfigured);
    assert_eq!(missing.param("part"), Some("asr"));
    assert_eq!(missing.param("field"), Some("key"));
    let unknown = client
        .call::<method::VoiceAudioChunk>(VoiceAudio {
            session: SESSION.into(),
            seq: 0,
            pcm: STANDARD.encode([0u8; 4]),
        })
        .await
        .unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);
    client
        .call::<method::VoiceCancel>(VoiceTarget {
            session: SESSION.into(),
        })
        .await
        .unwrap();

    let raw = client
        .call::<method::VoicePolish>(PolishVoice {
            text: "嗯 原文".into(),
            style: Some("raw".into()),
        })
        .await
        .unwrap();
    assert_eq!((raw.text.as_str(), raw.is_polished), ("嗯 原文", false));
    assert_eq!(raw.polish_error, None);
    let unpolished = client
        .call::<method::VoicePolish>(PolishVoice {
            text: "嗯 修一下".into(),
            style: None,
        })
        .await
        .unwrap();
    assert_eq!(unpolished.text, "嗯 修一下");
    assert_eq!(
        unpolished.polish_error,
        Some(VoicePolishError::NotConfigured)
    );
    let unknown_style = client
        .call::<method::VoicePolish>(PolishVoice {
            text: "x".into(),
            style: Some("nope".into()),
        })
        .await
        .unwrap_err();
    assert_eq!(unknown_style.code, ErrorCode::NotFound);

    let test = client
        .call::<method::VoiceTestPart>(TestVoice {
            part: VoicePart::Asr,
        })
        .await
        .unwrap();
    assert!(!test.is_ok);
    assert!(!test.message.is_empty());
}

#[tokio::test]
async fn removing_all_data_deletes_the_keys() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    set_key(&client, VoicePart::Asr, Some("asr-key")).await;
    set_key(&client, VoicePart::Llm, Some("llm-key")).await;
    client
        .call::<method::SystemReset>(ResetParams {
            confirm: RESET_CONFIRMATION.into(),
        })
        .await
        .unwrap();
    let status = client.call::<method::VoiceStatusGet>(()).await.unwrap();
    assert!(!status.has_asr_key && !status.has_llm_key);
}

fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

/// A full server response of the documented protocol.
fn response(sequence: i32, is_last: bool, text: &str) -> Vec<u8> {
    let flags = if is_last { 0b0011 } else { 0b0001 };
    let body = gzip(
        serde_json::json!({"result": {"text": text}})
            .to_string()
            .as_bytes(),
    );
    let mut bytes = vec![0x11, 0x90 | flags, 0x11, 0x00];
    bytes.extend_from_slice(&sequence.to_be_bytes());
    bytes.extend_from_slice(&u32::try_from(body.len()).unwrap().to_be_bytes());
    bytes.extend_from_slice(&body);
    bytes
}

/// Recognizes everything as 「帮我 修一下」 and answers the last packet with it.
async fn speech_service() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(tcp).await.unwrap();
        let mut sequence = 1;
        while let Some(Ok(Message::Binary(bytes))) = socket.next().await {
            let mut payload = Vec::new();
            GzDecoder::new(&bytes[8..])
                .read_to_end(&mut payload)
                .unwrap();
            let is_last = bytes[1] == 0x22;
            let text = if bytes[1] == 0x10 {
                ""
            } else {
                "帮我 修一下"
            };
            let answer = response(if is_last { -sequence } else { sequence }, is_last, text);
            sequence += 1;
            socket.send(Message::Binary(answer.into())).await.unwrap();
        }
    });
    format!("ws://{address}/api/v3/sauc/bigmodel_async")
}

/// Answers one chat completion with a stream that thinks, then writes the result.
async fn language_model() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut tcp, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        let mut buffer = [0u8; 8192];
        loop {
            let read = tcp.read(&mut buffer).await.unwrap();
            request.extend_from_slice(&buffer[..read]);
            let text = String::from_utf8_lossy(&request);
            if let Some(end) = text.find("\r\n\r\n") {
                let length: usize = text[..end]
                    .lines()
                    .find_map(|line| {
                        let (key, value) = line.split_once(':')?;
                        key.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse().unwrap())
                    })
                    .unwrap_or(0);
                if request.len() >= end + 4 + length {
                    break;
                }
            }
        }
        let events = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"<think>先想</think>\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"幫我修一下。\"}}]}\n\n",
            "data: [DONE]\n\n",
        );
        let answer = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{events}"
        );
        tcp.write_all(answer.as_bytes()).await.unwrap();
        let _ = tcp.shutdown().await;
    });
    format!("http://{address}/v1")
}

#[tokio::test]
async fn a_recording_is_recognized_and_polished() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let mut events = client.subscribe(None).await.unwrap();
    let mut settings = voice(&client).await;
    settings.enabled = true;
    settings.asr.endpoint = speech_service().await;
    settings.llm.base_url = language_model().await;
    settings.llm.model = "model-1".into();
    save(&client, settings).await;
    set_key(&client, VoicePart::Asr, Some("asr-key")).await;
    set_key(&client, VoicePart::Llm, Some("llm-key")).await;

    client
        .call::<method::VoiceStartSession>(StartVoice {
            session: SESSION.into(),
        })
        .await
        .unwrap();
    let busy = client
        .call::<method::VoiceStartSession>(StartVoice {
            session: SESSION.into(),
        })
        .await
        .unwrap_err();
    assert_eq!(busy.code, ErrorCode::Busy);
    for seq in 0..3 {
        client
            .call::<method::VoiceAudioChunk>(VoiceAudio {
                session: SESSION.into(),
                seq,
                pcm: STANDARD.encode(vec![0u8; 3200]),
            })
            .await
            .unwrap();
    }
    let odd = client
        .call::<method::VoiceAudioChunk>(VoiceAudio {
            session: SESSION.into(),
            seq: 3,
            pcm: STANDARD.encode([0u8; 3]),
        })
        .await
        .unwrap_err();
    assert_eq!(odd.code, ErrorCode::InvalidRequest);
    let partial = next_event(
        &mut events,
        |event| matches!(event, Event::VoicePartial(partial) if !partial.text.is_empty()),
    )
    .await;
    let Event::VoicePartial(partial) = partial else {
        unreachable!();
    };
    assert_eq!(partial.session, SESSION);
    assert_eq!(partial.text, "帮我 修一下");

    let result = client
        .call::<method::VoiceFinish>(FinishVoice {
            session: SESSION.into(),
            style: None,
        })
        .await
        .unwrap();
    assert_eq!(result.transcript, "帮我 修一下");
    assert_eq!(result.text, "幫我修一下。", "thinking taken away");
    assert!(result.is_polished);
    assert_eq!(result.polish_error, None);
    next_event(
        &mut events,
        |event| matches!(event, Event::VoicePartial(partial) if partial.is_final),
    )
    .await;
    next_event(&mut events, |event| {
        matches!(event, Event::VoicePolishing(_))
    })
    .await;
    // The recording is over: a new one may start.
    let again = client
        .call::<method::VoiceAudioChunk>(VoiceAudio {
            session: SESSION.into(),
            seq: 3,
            pcm: STANDARD.encode([0u8; 2]),
        })
        .await
        .unwrap_err();
    assert_eq!(again.code, ErrorCode::NotFound);
}
