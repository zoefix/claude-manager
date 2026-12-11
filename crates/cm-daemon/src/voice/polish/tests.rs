//! Polishing against a stand-in server on this computer that answers like the two
//! protocols' services; nothing leaves the machine.

use std::sync::{Arc, Mutex};

use cm_model::VoiceLlmProtocol;
use secrecy::SecretString;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::super::net::{self, Protocol, Route};
use super::super::prompt::Prompt;
use super::*;

/// One request as the stand-in read it.
#[derive(Debug, Clone)]
struct Seen {
    head: String,
    body: Value,
}

impl Seen {
    fn header(&self, name: &str) -> Option<String> {
        self.head.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name)
                .then(|| value.trim().to_owned())
        })
    }

    fn path(&self) -> &str {
        self.head.split_whitespace().nth(1).unwrap_or_default()
    }
}

/// Answers each connection with the next of `answers`, raw.
async fn stand_in(answers: Vec<String>) -> (String, Arc<Mutex<Vec<Seen>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&seen);
    tokio::spawn(async move {
        for answer in answers {
            let Ok((mut tcp, _)) = listener.accept().await else {
                return;
            };
            let mut request = Vec::new();
            let mut buffer = [0u8; 4096];
            let head_end = loop {
                let read = tcp.read(&mut buffer).await.unwrap();
                request.extend_from_slice(&buffer[..read]);
                if let Some(end) = request.windows(4).position(|window| window == b"\r\n\r\n") {
                    break end + 4;
                }
            };
            let head = String::from_utf8_lossy(&request[..head_end]).into_owned();
            let length: usize = head
                .lines()
                .find_map(|line| {
                    let (key, value) = line.split_once(':')?;
                    key.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse().unwrap())
                })
                .unwrap_or(0);
            while request.len() < head_end + length {
                let read = tcp.read(&mut buffer).await.unwrap();
                request.extend_from_slice(&buffer[..read]);
            }
            let body = serde_json::from_slice(&request[head_end..]).unwrap_or(Value::Null);
            record.lock().unwrap().push(Seen { head, body });
            if answer == "hang" {
                let _ = tcp
                    .write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\n")
                    .await;
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                continue;
            }
            let _ = tcp.write_all(answer.as_bytes()).await;
            let _ = tcp.shutdown().await;
        }
    });
    (format!("http://{address}"), seen)
}

fn stream(events: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{events}"
    )
}

fn json_answer(status: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn polisher(protocol: VoiceLlmProtocol, base: &str) -> Polisher {
    Polisher {
        client: net::client(&Route::direct(), Protocol::Any).unwrap(),
        protocol,
        url: Url::parse(&endpoint(protocol, base)).unwrap(),
        key: SecretString::from("sk-test-key".to_owned()),
        model: "model-1".to_owned(),
        temperature: 0.3,
        max_tokens: 4096,
        first_timeout: std::time::Duration::from_secs(5),
    }
}

fn prompt() -> Prompt {
    Prompt {
        system: "rules".to_owned(),
        user: "<transcript>\n嗯 修一下\n</transcript>".to_owned(),
    }
}

async fn polish_with(polisher: &Polisher) -> (Result<String, VoiceError>, Vec<String>) {
    let mut heard = Vec::new();
    let result = polisher
        .polish(&prompt(), &mut |text: &str| heard.push(text.to_owned()))
        .await;
    (result, heard)
}

#[tokio::test]
async fn streams_openai_chat_completions() {
    let (base, seen) = stand_in(vec![stream(concat!(
        "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\",\"reasoning_content\":\"想一下\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"修一\"}}]}\n\n",
        ": keep-alive\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"下。\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
        "data: [DONE]\n\n",
    ))])
    .await;
    let polisher = polisher(VoiceLlmProtocol::Openai, &format!("{base}/v1/"));
    let (result, heard) = polish_with(&polisher).await;
    assert_eq!(result.unwrap(), "修一下。");
    assert_eq!(heard, ["修一", "修一下。"]);
    let seen = seen.lock().unwrap();
    let request = &seen[0];
    assert_eq!(request.path(), "/v1/chat/completions");
    assert_eq!(
        request.header("authorization").as_deref(),
        Some("Bearer sk-test-key")
    );
    assert_eq!(request.body["model"], "model-1");
    assert_eq!(request.body["stream"], true);
    assert_eq!(request.body["max_tokens"], 4096);
    assert_eq!(request.body["messages"][0]["role"], "system");
}

#[tokio::test]
async fn accepts_an_answer_that_ignored_stream() {
    let (base, _) = stand_in(vec![json_answer(
        "200 OK",
        r#"{"choices":[{"message":{"role":"assistant","content":"整理好了"}}]}"#,
    )])
    .await;
    let (result, _) = polish_with(&polisher(VoiceLlmProtocol::Openai, &base)).await;
    assert_eq!(result.unwrap(), "整理好了");
}

#[tokio::test]
async fn sends_again_without_what_a_model_refuses() {
    let (base, seen) = stand_in(vec![
        json_answer(
            "400 Bad Request",
            r#"{"error":{"message":"Unsupported parameter: 'max_tokens'. Use 'max_completion_tokens' instead.","type":"invalid_request_error"}}"#,
        ),
        stream("data: {\"choices\":[{\"delta\":{\"content\":\"好\"}}]}\n\ndata: [DONE]\n\n"),
    ])
    .await;
    let (result, _) = polish_with(&polisher(VoiceLlmProtocol::Openai, &base)).await;
    assert_eq!(result.unwrap(), "好");
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    assert!(seen[1].body.get("max_tokens").is_none());
    assert_eq!(seen[1].body["max_completion_tokens"], 4096);
}

#[tokio::test]
async fn streams_anthropic_messages_and_passes_over_thinking() {
    let (base, seen) = stand_in(vec![stream(concat!(
        "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_1\"}}\n\n",
        "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\"}}\n\n",
        "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"secret plan\"}}\n\n",
        "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
        "event: ping\ndata: {\"type\":\"ping\"}\n\n",
        "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
        "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"Fix \"}}\n\n",
        "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"it.\"}}\n\n",
        "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"}}\n\n",
        "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
    ))])
    .await;
    let (result, heard) = polish_with(&polisher(VoiceLlmProtocol::Anthropic, &base)).await;
    assert_eq!(result.unwrap(), "Fix it.");
    assert!(heard.iter().all(|text| !text.contains("secret")));
    let seen = seen.lock().unwrap();
    let request = &seen[0];
    assert_eq!(request.path(), "/v1/messages");
    assert_eq!(request.header("x-api-key").as_deref(), Some("sk-test-key"));
    assert_eq!(
        request.header("anthropic-version").as_deref(),
        Some("2023-06-01")
    );
    assert!(request.header("authorization").is_none());
    assert_eq!(request.body["system"], "rules");
    assert_eq!(request.body["max_tokens"], 4096);
}

#[tokio::test]
async fn drops_the_temperature_a_claude_model_refuses() {
    let (base, seen) = stand_in(vec![
        json_answer(
            "400 Bad Request",
            r#"{"type":"error","error":{"type":"invalid_request_error","message":"temperature: not supported for this model"}}"#,
        ),
        stream("event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"ok\"}}\n\nevent: message_stop\ndata: {\"type\":\"message_stop\"}\n\n"),
    ])
    .await;
    let (result, _) = polish_with(&polisher(VoiceLlmProtocol::Anthropic, &base)).await;
    assert_eq!(result.unwrap(), "ok");
    let seen = seen.lock().unwrap();
    assert!(seen[0].body.get("temperature").is_some());
    assert!(seen[1].body.get("temperature").is_none());
}

#[tokio::test]
async fn tells_refusals_apart() {
    for (status, body, check) in [
        (
            "401 Unauthorized",
            r#"{"error":{"message":"Incorrect API key provided: sk-test-key"}}"#,
            (|error: &VoiceError| matches!(error, VoiceError::Auth { .. }))
                as fn(&VoiceError) -> bool,
        ),
        (
            "429 Too Many Requests",
            r#"{"error":{"message":"You exceeded your current quota","type":"insufficient_quota"}}"#,
            |error| matches!(error, VoiceError::Quota { .. }),
        ),
        (
            "404 Not Found",
            r#"{"error":{"message":"The model `model-1` does not exist"}}"#,
            |error| matches!(error, VoiceError::Service { code, .. } if code == "404"),
        ),
        (
            "400 Bad Request",
            r#"{"error":{"message":"Insufficient account balance"}}"#,
            |error| matches!(error, VoiceError::Quota { .. }),
        ),
    ] {
        let (base, _) = stand_in(vec![json_answer(status, body)]).await;
        let (result, _) = polish_with(&polisher(VoiceLlmProtocol::Openai, &base)).await;
        let error = result.unwrap_err();
        assert!(check(&error), "{status}: {error:?}");
        assert!(!format!("{error:?}").contains("sk-test-key"), "{error:?}");
    }
}

#[tokio::test]
async fn reads_errors_inside_a_stream() {
    let (base, _) = stand_in(vec![stream(
        "event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}\n\n",
    )])
    .await;
    let (result, _) = polish_with(&polisher(VoiceLlmProtocol::Anthropic, &base)).await;
    assert!(
        matches!(result, Err(VoiceError::Service { .. })),
        "{result:?}"
    );
    let (base, _) = stand_in(vec![stream(
        "event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"rate_limit_error\",\"message\":\"slow down\"}}\n\n",
    )])
    .await;
    let (result, _) = polish_with(&polisher(VoiceLlmProtocol::Anthropic, &base)).await;
    assert!(
        matches!(result, Err(VoiceError::Quota { .. })),
        "{result:?}"
    );
}

#[tokio::test]
async fn gives_up_when_the_first_words_take_too_long() {
    let (base, _) = stand_in(vec!["hang".to_owned()]).await;
    let mut polisher = polisher(VoiceLlmProtocol::Openai, &base);
    polisher.first_timeout = std::time::Duration::from_millis(300);
    let (result, _) = polish_with(&polisher).await;
    assert!(
        matches!(result, Err(VoiceError::Timeout { .. })),
        "{result:?}"
    );
}

#[tokio::test]
async fn tries_a_failed_connection_once_more() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    let started = std::time::Instant::now();
    let (result, _) = polish_with(&polisher(
        VoiceLlmProtocol::Openai,
        &format!("http://{address}"),
    ))
    .await;
    assert!(
        matches!(result, Err(VoiceError::Unreachable { .. })),
        "{result:?}"
    );
    assert!(started.elapsed() >= RETRY_AFTER);
}

#[tokio::test]
async fn a_stream_that_ends_without_done_keeps_its_text() {
    let (base, _) = stand_in(vec![stream(
        "data: {\"choices\":[{\"delta\":{\"content\":\"完\"}}]}\n\n",
    )])
    .await;
    let (result, _) = polish_with(&polisher(VoiceLlmProtocol::Openai, &base)).await;
    assert_eq!(result.unwrap(), "完");
}

#[tokio::test(start_paused = true)]
async fn the_throttle_lets_through_ten_a_second() {
    let mut throttle = Throttle::new(std::time::Duration::from_millis(100));
    assert!(throttle.is_due());
    assert!(!throttle.is_due());
    tokio::time::advance(std::time::Duration::from_millis(60)).await;
    assert!(!throttle.is_due());
    tokio::time::advance(std::time::Duration::from_millis(40)).await;
    assert!(throttle.is_due());
}

#[test]
fn maps_statuses_and_stream_errors() {
    assert!(matches!(
        status_error(StatusCode::FORBIDDEN, ""),
        VoiceError::Auth { .. }
    ));
    assert!(matches!(
        status_error(StatusCode::PAYMENT_REQUIRED, ""),
        VoiceError::Quota { .. }
    ));
    assert!(matches!(
        status_error(StatusCode::GATEWAY_TIMEOUT, ""),
        VoiceError::Timeout { .. }
    ));
    assert!(matches!(
        stream_error("authentication_error invalid x-api-key"),
        VoiceError::Auth { .. }
    ));
    assert!(matches!(
        stream_error("billing_error credit balance too low"),
        VoiceError::Quota { .. }
    ));
}
