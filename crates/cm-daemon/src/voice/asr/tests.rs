//! Recognition against a stand-in server on this computer that speaks the documented
//! protocol; nothing leaves the machine.

use std::io::Read;
use std::sync::{Arc, Mutex};

use flate2::read::GzDecoder;
use futures::{SinkExt, StreamExt};
use secrecy::SecretString;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::handshake::server::{
    Callback, ErrorResponse, Request, Response,
};
use tokio_tungstenite::tungstenite::http::StatusCode;

use super::super::net::{self, Protocol, Route};
use super::frame::tests::{server_error as error_frame, server_response};
use super::*;

/// What the stand-in saw.
#[derive(Default, Debug)]
struct Seen {
    headers: Vec<(String, String)>,
    parameters: Option<Value>,
    audio_bytes: usize,
    packets: usize,
}

/// How the stand-in answers once it has the last packet.
#[derive(Clone)]
enum Ending {
    Final(&'static str),
    Error(u32, &'static str),
    Refuse(u16),
}

/// Records the upgrade's headers, and refuses it with `refusal` when there is one.
struct Recorder {
    seen: Arc<Mutex<Seen>>,
    refusal: Option<u16>,
}

impl Callback for Recorder {
    fn on_request(self, request: &Request, response: Response) -> Result<Response, ErrorResponse> {
        let mut seen = self.seen.lock().unwrap();
        for (name, value) in request.headers() {
            seen.headers
                .push((name.as_str().to_owned(), value.to_str().unwrap().to_owned()));
        }
        match self.refusal {
            Some(status) => {
                let mut refused =
                    ErrorResponse::new(Some(r#"{"error":"invalid access token"}"#.to_owned()));
                *refused.status_mut() = StatusCode::from_u16(status).unwrap();
                Err(refused)
            }
            None => Ok(response),
        }
    }
}

async fn stand_in(ending: Ending) -> (Url, Arc<Mutex<Seen>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Seen::default()));
    let record = Arc::clone(&seen);
    tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let headers = Arc::clone(&record);
        let refusal = match ending {
            Ending::Refuse(status) => Some(status),
            _ => None,
        };
        let callback = Recorder {
            seen: headers,
            refusal,
        };
        let Ok(mut socket) = tokio_tungstenite::accept_hdr_async(tcp, callback).await else {
            return;
        };
        let mut sequence = 1;
        while let Some(Ok(message)) = socket.next().await {
            let Message::Binary(bytes) = message else {
                continue;
            };
            let kind = bytes[1] >> 4;
            let flags = bytes[1] & 0x0f;
            let mut payload = Vec::new();
            GzDecoder::new(&bytes[8..])
                .read_to_end(&mut payload)
                .unwrap();
            {
                let mut seen = record.lock().unwrap();
                if kind == 0b0001 {
                    seen.parameters = Some(serde_json::from_slice(&payload).unwrap());
                } else {
                    seen.audio_bytes += payload.len();
                    seen.packets += 1;
                }
            }
            let answer = if kind == 0b0010 && flags & 0b0010 != 0 {
                match &ending {
                    Ending::Final(text) => {
                        server_response(-sequence, 0b0011, &json!({"result": {"text": text}}))
                    }
                    Ending::Error(code, text) => error_frame(*code, text),
                    Ending::Refuse(_) => unreachable!(),
                }
            } else {
                let text = if kind == 0b0001 { "" } else { "帮我" };
                server_response(sequence, 0b0001, &json!({"result": {"text": text}}))
            };
            sequence += 1;
            if socket.send(Message::Binary(answer.into())).await.is_err() {
                return;
            }
        }
    });
    let url = Url::parse(&format!("ws://{address}/api/v3/sauc/bigmodel_async")).unwrap();
    (url, seen)
}

const RESOURCE: &str = "volc.seedasr.sauc.duration";

fn setup(endpoint: Url) -> Setup {
    Setup {
        client: net::client(&Route::direct(), Protocol::Http1).unwrap(),
        endpoint,
        credentials: Credentials {
            key: SecretString::from("api-key".to_owned()),
            resource_id: RESOURCE.to_owned(),
        },
        parameters: serde_json::to_vec(&request::parameters(
            &["Tauri".to_owned()],
            cm_model::Language::ZhTw,
        ))
        .unwrap(),
        timeouts: Timeouts::default(),
    }
}

/// Sends `chunks` and the end, and collects what `on_text` heard.
async fn recognize(
    setup: Setup,
    chunks: Vec<Vec<u8>>,
) -> (Result<String, VoiceError>, Vec<(String, bool)>) {
    let (commands, receiver) = mpsc::channel(16);
    for chunk in chunks {
        commands.send(Command::Audio(chunk)).await.unwrap();
    }
    commands.send(Command::Finish).await.unwrap();
    let mut heard = Vec::new();
    let result = run(
        setup,
        receiver,
        CancellationToken::new(),
        |text, is_final| {
            heard.push((text.to_owned(), is_final));
        },
    )
    .await;
    (result, heard)
}

#[tokio::test]
async fn streams_audio_and_returns_the_final_transcript() {
    let (url, seen) = stand_in(Ending::Final("帮我把这个函数改成异步的。")).await;
    let (result, heard) = recognize(setup(url), vec![vec![1; 100], vec![2; 13_000]]).await;
    assert_eq!(result.unwrap(), "帮我把这个函数改成异步的。");
    assert_eq!(heard.first(), Some(&("帮我".to_owned(), false)));
    assert_eq!(
        heard.last(),
        Some(&("帮我把这个函数改成异步的。".to_owned(), true))
    );
    let seen = seen.lock().unwrap();
    let header = |name: &str| {
        seen.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.clone())
    };
    assert_eq!(header("x-api-key").as_deref(), Some("api-key"));
    assert_eq!(header("x-api-app-key"), None);
    assert_eq!(header("x-api-access-key"), None);
    assert_eq!(header("x-api-resource-id").as_deref(), Some(RESOURCE));
    assert!(uuid::Uuid::try_parse(&header("x-api-connect-id").unwrap()).is_ok());
    let parameters = seen.parameters.as_ref().unwrap();
    assert_eq!(parameters["audio"]["format"], "pcm");
    assert_eq!(parameters["request"]["output_zh_variant"], "tw");
    // 13,100 bytes in 200 ms packets: 100, then 6400 + 6400 + 200, then the empty last one.
    assert_eq!(seen.audio_bytes, 13_100);
    assert_eq!(seen.packets, 5);
}

#[tokio::test]
async fn maps_the_services_errors() {
    let (url, _) = stand_in(Ending::Error(45_000_002, "empty audio")).await;
    let (result, _) = recognize(setup(url), vec![vec![0; 640]]).await;
    assert!(matches!(result, Err(VoiceError::NoSpeech)));

    let (url, _) = stand_in(Ending::Error(55_000_031, "server busy api-key")).await;
    let (result, _) = recognize(setup(url), vec![vec![0; 640]]).await;
    let Err(VoiceError::Service { code, detail, .. }) = result else {
        panic!("expected a service failure: {result:?}");
    };
    assert_eq!(code, "55000031");
    assert!(!detail.contains("api-key"), "{detail}");

    let (url, _) = stand_in(Ending::Error(45_000_081, "wait timeout")).await;
    let (result, _) = recognize(setup(url), vec![vec![0; 640]]).await;
    assert!(matches!(result, Err(VoiceError::Timeout { .. })));

    let (url, _) = stand_in(Ending::Error(
        45_000_030,
        "requested resource not granted: volc.seedasr.sauc.duration",
    ))
    .await;
    let (result, _) = recognize(setup(url), vec![vec![0; 640]]).await;
    assert!(
        matches!(result, Err(VoiceError::ResourceNotGranted { ref resource }) if resource == RESOURCE),
        "{result:?}"
    );
}

#[tokio::test]
async fn a_refused_upgrade_says_why() {
    let (url, _) = stand_in(Ending::Refuse(401)).await;
    let (result, _) = recognize(setup(url), Vec::new()).await;
    assert!(matches!(result, Err(VoiceError::Auth { .. })), "{result:?}");
    let (url, _) = stand_in(Ending::Refuse(429)).await;
    let (result, _) = recognize(setup(url), Vec::new()).await;
    assert!(
        matches!(result, Err(VoiceError::Quota { .. })),
        "{result:?}"
    );
}

#[tokio::test]
async fn nobody_listening_is_unreachable() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    let url = Url::parse(&format!("ws://{address}/")).unwrap();
    let (result, _) = recognize(setup(url), Vec::new()).await;
    assert!(
        matches!(result, Err(VoiceError::Unreachable { ref host, .. }) if host == "127.0.0.1"),
        "{result:?}"
    );
}

#[tokio::test]
async fn a_recording_without_audio_ends_after_the_idle_time() {
    let (url, _) = stand_in(Ending::Final("x")).await;
    let (_commands, receiver) = mpsc::channel(1);
    let mut setup = setup(url);
    setup.timeouts.idle = std::time::Duration::from_millis(300);
    let started = tokio::time::Instant::now();
    let result = run(setup, receiver, CancellationToken::new(), |_, _| {}).await;
    assert!(matches!(result, Err(VoiceError::Idle)), "{result:?}");
    assert!(started.elapsed() >= std::time::Duration::from_millis(300));
}

#[tokio::test]
async fn cancelling_stops_at_once() {
    let (url, _) = stand_in(Ending::Final("x")).await;
    let (_commands, receiver) = mpsc::channel(1);
    let cancel = CancellationToken::new();
    cancel.cancel();
    let result = run(setup(url), receiver, cancel, |_, _| {}).await;
    assert!(matches!(result, Err(VoiceError::Cancelled)), "{result:?}");
}

#[test]
fn reads_refusals_from_the_services_words() {
    assert_eq!(classify("Quota exceeded"), Some(Refusal::Quota));
    assert_eq!(
        classify("insufficient balance; invalid api key"),
        Some(Refusal::Quota)
    );
    assert_eq!(
        classify("requested resource not granted"),
        Some(Refusal::Resource)
    );
    assert_eq!(classify("资源未开通"), Some(Refusal::Resource));
    assert_eq!(classify("Incorrect API key provided"), Some(Refusal::Auth));
    assert_eq!(classify("model not found"), None);
    assert!(matches!(
        server_error(45_000_002, "", RESOURCE),
        VoiceError::NoSpeech
    ));
    assert!(matches!(
        server_error(45_000_001, "invalid access token", RESOURCE),
        VoiceError::Auth { .. }
    ));
    assert!(matches!(
        server_error(45_000_001, "resource not activated", RESOURCE),
        VoiceError::ResourceNotGranted { .. }
    ));
}
