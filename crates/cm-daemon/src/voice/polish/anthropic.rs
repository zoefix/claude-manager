//! Anthropic Messages: `POST {base}/v1/messages` with `x-api-key` and
//! `anthropic-version: 2023-06-01`, `system` at the top level and `max_tokens` required,
//! streamed as server-sent events (`message_start`, `content_block_start`,
//! `content_block_delta`, `content_block_stop`, `message_delta`, `message_stop`, `ping`,
//! `error`). Only `text_delta`s of text blocks are text; thinking blocks are passed over.

use std::collections::BTreeMap;

use reqwest::header::{ACCEPT, CONTENT_TYPE, HeaderMap, HeaderValue};
use secrecy::{ExposeSecret, SecretString};
use serde_json::{Value, json};

use super::{Request, Step, Tweaks};

pub(crate) const VERSION: &str = "2023-06-01";

pub(crate) fn headers(key: &SecretString) -> Option<HeaderMap> {
    let mut api_key = HeaderValue::from_str(key.expose_secret()).ok()?;
    api_key.set_sensitive(true);
    let mut headers = HeaderMap::new();
    headers.insert("x-api-key", api_key);
    headers.insert("anthropic-version", HeaderValue::from_static(VERSION));
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(ACCEPT, HeaderValue::from_static("text/event-stream"));
    Some(headers)
}

pub(crate) fn body(request: &Request<'_>, tweaks: Tweaks) -> Value {
    let mut body = json!({
        "model": request.model,
        "system": request.prompt.system,
        "messages": [{"role": "user", "content": request.prompt.user}],
        "max_tokens": request.max_tokens,
        "stream": true,
    });
    if !tweaks.omits_temperature {
        body["temperature"] = json!(request.temperature);
    }
    body
}

/// Recent Claude models refuse sampling settings; a `400` naming `temperature` drops it.
pub(crate) fn adapt(message: &str, tweaks: Tweaks) -> Option<Tweaks> {
    (message.to_ascii_lowercase().contains("temperature") && !tweaks.omits_temperature).then_some(
        Tweaks {
            omits_temperature: true,
            ..tweaks
        },
    )
}

/// The stream's state: which content block is text.
#[derive(Default)]
pub(crate) struct Stream {
    blocks: BTreeMap<u64, String>,
}

impl Stream {
    pub(crate) fn step(&mut self, name: &str, data: &str) -> Step {
        if data.trim().is_empty() {
            return Step::Nothing;
        }
        let Ok(event) = serde_json::from_str::<Value>(data) else {
            return Step::Malformed;
        };
        let kind = event["type"].as_str().unwrap_or(name);
        let index = event["index"].as_u64().unwrap_or_default();
        match kind {
            "content_block_start" => {
                let block = event["content_block"]["type"].as_str().unwrap_or_default();
                self.blocks.insert(index, block.to_owned());
                if block == "text" {
                    match event["content_block"]["text"].as_str() {
                        Some(text) if !text.is_empty() => Step::Text(text.to_owned()),
                        _ => Step::Nothing,
                    }
                } else {
                    Step::Thinking
                }
            }
            "content_block_delta" => {
                let is_text_block = self.blocks.get(&index).is_none_or(|block| block == "text");
                match (
                    event["delta"]["type"].as_str(),
                    event["delta"]["text"].as_str(),
                ) {
                    (Some("text_delta"), Some(text)) if is_text_block => {
                        Step::Text(text.to_owned())
                    }
                    _ => Step::Thinking,
                }
            }
            "message_stop" => Step::Done,
            "error" => Step::Failed(error_text(&event["error"])),
            // message_start, content_block_stop, message_delta, ping and anything new.
            _ => Step::Nothing,
        }
    }
}

/// The text blocks of an answer that came whole.
pub(crate) fn whole(body: &Value) -> Option<String> {
    let content = body.get("content")?.as_array()?;
    Some(
        content
            .iter()
            .filter(|block| block["type"] == "text")
            .filter_map(|block| block["text"].as_str())
            .collect(),
    )
}

/// `{"type": "error", "error": {"type": "overloaded_error", "message": …}}`: the inner
/// error's type and message.
pub(crate) fn error_text(error: &Value) -> String {
    [&error["type"], &error["message"]]
        .iter()
        .filter_map(|value| value.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::super::super::prompt::Prompt;
    use super::*;

    #[test]
    fn puts_the_system_part_at_the_top_and_requires_max_tokens() {
        let prompt = Prompt {
            system: "rules".into(),
            user: "<transcript>hi</transcript>".into(),
        };
        let request = Request {
            model: "claude-x",
            prompt: &prompt,
            temperature: 0.3,
            max_tokens: 2048,
        };
        let body = body(&request, Tweaks::default());
        assert_eq!(body["system"], "rules");
        assert_eq!(body["max_tokens"], 2048);
        assert_eq!(body["stream"], true);
        assert_eq!(
            body["messages"],
            json!([{"role": "user", "content": "<transcript>hi</transcript>"}])
        );
        assert!(body.get("temperature").is_some());
        let tweaks = adapt(
            "temperature: not supported for this model",
            Tweaks::default(),
        )
        .unwrap();
        assert!(super::body(&request, tweaks).get("temperature").is_none());
        assert!(adapt("max_tokens: too large", Tweaks::default()).is_none());
        let key = SecretString::from("sk-ant".to_owned());
        let headers = headers(&key).unwrap();
        assert_eq!(headers["x-api-key"], "sk-ant");
        assert!(headers["x-api-key"].is_sensitive());
        assert_eq!(headers["anthropic-version"], VERSION);
    }

    #[test]
    fn reads_text_deltas_and_passes_over_thinking() {
        let mut stream = Stream::default();
        let steps: Vec<Step> = [
            ("message_start", r#"{"type":"message_start","message":{"id":"msg_1","content":[]}}"#),
            ("content_block_start", r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hmm"}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"abc"}}"#),
            ("content_block_stop", r#"{"type":"content_block_stop","index":0}"#),
            ("ping", r#"{"type":"ping"}"#),
            ("content_block_start", r#"{"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Hello"}}"#),
            ("message_delta", r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":12}}"#),
            ("message_stop", r#"{"type":"message_stop"}"#),
        ]
        .iter()
        .map(|(name, data)| stream.step(name, data))
        .collect();
        assert_eq!(
            steps,
            [
                Step::Nothing,
                Step::Thinking,
                Step::Thinking,
                Step::Thinking,
                Step::Nothing,
                Step::Nothing,
                Step::Nothing,
                Step::Text("Hello".into()),
                Step::Nothing,
                Step::Done,
            ]
        );
    }

    #[test]
    fn reads_errors_in_the_stream() {
        let mut stream = Stream::default();
        assert_eq!(
            stream.step(
                "error",
                r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#
            ),
            Step::Failed("overloaded_error Overloaded".into())
        );
        assert_eq!(stream.step("ping", "not json"), Step::Malformed);
    }

    #[test]
    fn reads_an_answer_that_came_whole() {
        let body = json!({"content": [
            {"type": "thinking", "thinking": ""},
            {"type": "text", "text": "整理"},
            {"type": "text", "text": "好了"}
        ]});
        assert_eq!(whole(&body).as_deref(), Some("整理好了"));
        assert_eq!(whole(&json!({"type": "error"})), None);
    }
}
