//! Listing models against a stand-in server on this computer; nothing leaves the machine.

use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::super::net::{self, Protocol, Route};
use super::*;

#[test]
fn finds_the_list_beside_the_chat_endpoint() {
    let openai = |base| models_url(VoiceLlmProtocol::Openai, base);
    for (base, expected) in [
        (
            "https://api.deepseek.com",
            "https://api.deepseek.com/models",
        ),
        (
            "https://api.deepseek.com/v1",
            "https://api.deepseek.com/v1/models",
        ),
        (
            "https://api.deepseek.com/v1/",
            "https://api.deepseek.com/v1/models",
        ),
        (
            "https://api.deepseek.com/v1/chat/completions",
            "https://api.deepseek.com/v1/models",
        ),
        (
            "https://ark.cn-beijing.volces.com/api/v3",
            "https://ark.cn-beijing.volces.com/api/v3/models",
        ),
        (
            "https://dashscope.aliyuncs.com/compatible-mode/v1",
            "https://dashscope.aliyuncs.com/compatible-mode/v1/models",
        ),
        (
            "https://api.moonshot.cn/v1",
            "https://api.moonshot.cn/v1/models",
        ),
        (
            "https://open.bigmodel.cn/api/paas/v4",
            "https://open.bigmodel.cn/api/paas/v4/models",
        ),
        (
            "https://api.siliconflow.cn/v1",
            "https://api.siliconflow.cn/v1/models",
        ),
        (
            "https://openrouter.ai/api/v1",
            "https://openrouter.ai/api/v1/models",
        ),
        (
            "http://localhost:11434/v1",
            "http://localhost:11434/v1/models",
        ),
    ] {
        assert_eq!(openai(base), expected, "{base}");
    }
    let anthropic = |base| models_url(VoiceLlmProtocol::Anthropic, base);
    for base in [
        "https://api.anthropic.com",
        "https://api.anthropic.com/v1",
        "https://api.anthropic.com/v1/messages/",
    ] {
        assert_eq!(
            anthropic(base),
            "https://api.anthropic.com/v1/models",
            "{base}"
        );
    }
}

/// What the stand-in was asked: the request line and the headers.
type Seen = Arc<Mutex<Vec<String>>>;

/// Answers each connection with the next of `answers`: a status line and a JSON body.
async fn stand_in(answers: Vec<(&'static str, String)>) -> (String, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let seen: Seen = Arc::default();
    let record = Arc::clone(&seen);
    tokio::spawn(async move {
        for (status, body) in answers {
            let Ok((mut tcp, _)) = listener.accept().await else {
                return;
            };
            let mut request = Vec::new();
            let mut buffer = [0u8; 4096];
            while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                let read = tcp.read(&mut buffer).await.unwrap();
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..read]);
            }
            record
                .lock()
                .unwrap()
                .push(String::from_utf8_lossy(&request).into_owned());
            let answer = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = tcp.write_all(answer.as_bytes()).await;
            let _ = tcp.shutdown().await;
        }
    });
    (format!("http://{address}"), seen)
}

fn key() -> SecretString {
    SecretString::from("sk-list".to_owned())
}

fn client() -> reqwest::Client {
    net::client(&Route::direct(), Protocol::Any).unwrap()
}

async fn openai_list(base: &str) -> Result<Vec<cm_proto::VoiceModel>, VoiceError> {
    let url = Url::parse(&models_url(VoiceLlmProtocol::Openai, base)).unwrap();
    let body = get(&client(), url, openai_headers(&key())?, &key()).await?;
    parse::openai(&body).map_err(|_| unsupported())
}

#[tokio::test]
async fn lists_an_openai_compatible_services_models_with_the_key() {
    let (base, seen) = stand_in(vec![(
        "200 OK",
        r#"{"object":"list","data":[{"id":"deepseek-chat","object":"model","owned_by":"deepseek"}]}"#
            .to_owned(),
    )])
    .await;
    let models = openai_list(&format!("{base}/v1")).await.unwrap();
    assert_eq!(models[0].id, "deepseek-chat");
    let request = &seen.lock().unwrap()[0];
    assert!(request.starts_with("GET /v1/models HTTP/1.1"), "{request}");
    assert!(
        request
            .to_ascii_lowercase()
            .contains("authorization: bearer sk-list")
    );
}

#[tokio::test]
async fn a_service_without_a_list_says_so() {
    for (status, body) in [
        ("404 Not Found", r#"{"error":{"message":"Not Found"}}"#),
        ("405 Method Not Allowed", ""),
        ("501 Not Implemented", ""),
        ("200 OK", "<html>models</html>"),
        ("200 OK", r#"{"error":"no"}"#),
    ] {
        let (base, _) = stand_in(vec![(status, body.to_owned())]).await;
        let result = openai_list(&base).await;
        assert!(
            matches!(result, Err(VoiceError::ModelsUnsupported)),
            "{status} {body}: {result:?}"
        );
    }
}

#[tokio::test]
async fn refusals_keep_their_reasons() {
    let (base, _) = stand_in(vec![(
        "401 Unauthorized",
        r#"{"error":{"message":"Authentication Fails, Your api key: sk-list is invalid"}}"#
            .to_owned(),
    )])
    .await;
    assert!(matches!(
        openai_list(&base).await,
        Err(VoiceError::Auth { .. })
    ));
    let (base, _) = stand_in(vec![("429 Too Many Requests", "{}".to_owned())]).await;
    assert!(matches!(
        openai_list(&base).await,
        Err(VoiceError::Quota { .. })
    ));
    let (base, _) = stand_in(vec![("503 Service Unavailable", "busy".to_owned())]).await;
    assert!(matches!(
        openai_list(&base).await,
        Err(VoiceError::Service { code, .. }) if code == "503"
    ));
}

#[tokio::test]
async fn pages_through_anthropics_list() {
    let (base, seen) = stand_in(vec![
        (
            "200 OK",
            r#"{"data":[{"type":"model","id":"claude-opus-5-5","display_name":"Claude Opus 5.5","created_at":"2026-10-01T00:00:00Z"}],"has_more":true,"first_id":"claude-opus-5-5","last_id":"claude-opus-5-5"}"#
                .to_owned(),
        ),
        (
            "200 OK",
            r#"{"data":[{"type":"model","id":"claude-haiku-5-5","display_name":"Claude Haiku 5.5","created_at":"2026-08-01T00:00:00Z"}],"has_more":false,"last_id":"claude-haiku-5-5"}"#
                .to_owned(),
        ),
    ])
    .await;
    let mut url = Url::parse(&models_url(VoiceLlmProtocol::Anthropic, &base)).unwrap();
    url.query_pairs_mut().append_pair("limit", "1000");
    let models = anthropic(&client(), url, &key()).await.unwrap();
    let ids: Vec<&str> = models.iter().map(|model| model.id.as_str()).collect();
    assert_eq!(ids, ["claude-opus-5-5", "claude-haiku-5-5"]);
    let seen = seen.lock().unwrap();
    assert!(
        seen[0].starts_with("GET /v1/models?limit=1000 HTTP/1.1"),
        "{}",
        seen[0]
    );
    assert!(
        seen[1].starts_with("GET /v1/models?limit=1000&after_id=claude-opus-5-5 HTTP/1.1"),
        "{}",
        seen[1]
    );
    let lower = seen[0].to_ascii_lowercase();
    assert!(lower.contains("x-api-key: sk-list"));
    assert!(lower.contains("anthropic-version: 2023-06-01"));
}

#[tokio::test]
async fn nobody_listening_is_unreachable() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    let result = openai_list(&format!("http://{address}/v1")).await;
    assert!(
        matches!(result, Err(VoiceError::Unreachable { .. })),
        "{result:?}"
    );
}
