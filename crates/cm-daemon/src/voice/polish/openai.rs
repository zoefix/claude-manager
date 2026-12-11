//! OpenAI-compatible chat completions: `POST {base}/chat/completions` with a Bearer key,
//! streamed as server-sent events (`data:` JSON, `[DONE]` at the end). Only
//! `choices[0].delta.content` is text; `reasoning_content` and the like are thinking, which
//! keeps the stream alive but is never pasted. A server that ignores `stream` answers one
//! JSON object instead.

use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue};
use secrecy::{ExposeSecret, SecretString};
use serde_json::{Value, json};
use zeroize::Zeroizing;

use super::{Request, Step, Tweaks};

pub(crate) fn headers(key: &SecretString) -> Option<HeaderMap> {
    let mut authorization =
        HeaderValue::from_str(&Zeroizing::new(format!("Bearer {}", key.expose_secret()))).ok()?;
    authorization.set_sensitive(true);
    let mut headers = HeaderMap::new();
    headers.insert(AUTHORIZATION, authorization);
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(ACCEPT, HeaderValue::from_static("text/event-stream"));
    Some(headers)
}

pub(crate) fn body(request: &Request<'_>, tweaks: Tweaks) -> Value {
    let mut body = json!({
        "model": request.model,
        "messages": [
            {"role": "system", "content": request.prompt.system},
            {"role": "user", "content": request.prompt.user},
        ],
        "stream": true,
    });
    let limit = if tweaks.uses_completion_tokens {
        "max_completion_tokens"
    } else {
        "max_tokens"
    };
    body[limit] = json!(request.max_tokens);
    if !tweaks.omits_temperature {
        body["temperature"] = json!(request.temperature);
    }
    body
}

/// What a `400` asks to change, when its message names a parameter this request can do
/// without: newer OpenAI models want `max_completion_tokens`, reasoning models refuse a
/// temperature.
pub(crate) fn adapt(message: &str, tweaks: Tweaks) -> Option<Tweaks> {
    let message = message.to_ascii_lowercase();
    if message.contains("max_completion_tokens") && !tweaks.uses_completion_tokens {
        return Some(Tweaks {
            uses_completion_tokens: true,
            ..tweaks
        });
    }
    if message.contains("temperature") && !tweaks.omits_temperature {
        return Some(Tweaks {
            omits_temperature: true,
            ..tweaks
        });
    }
    None
}

/// One event of the stream.
pub(crate) fn step(data: &str) -> Step {
    let data = data.trim();
    if data == "[DONE]" {
        return Step::Done;
    }
    if data.is_empty() {
        return Step::Nothing;
    }
    let Ok(event) = serde_json::from_str::<Value>(data) else {
        return Step::Malformed;
    };
    if let Some(error) = event.get("error") {
        return Step::Failed(error_text(error));
    }
    let delta = &event["choices"][0]["delta"];
    match delta.get("content").and_then(Value::as_str) {
        Some(text) if !text.is_empty() => Step::Text(text.to_owned()),
        _ if delta.get("reasoning_content").is_some() || delta.get("reasoning").is_some() => {
            Step::Thinking
        }
        _ => Step::Nothing,
    }
}

/// The text of an answer that came whole.
pub(crate) fn whole(body: &Value) -> Option<String> {
    let content = &body["choices"][0]["message"]["content"];
    match content {
        Value::String(text) => Some(text.clone()),
        // Some services answer content parts.
        Value::Array(parts) => Some(
            parts
                .iter()
                .filter(|part| part["type"] == "text")
                .filter_map(|part| part["text"].as_str())
                .collect(),
        ),
        _ => None,
    }
}

/// `{"error": {"message": …, "type": …, "code": …}}`, or a bare string.
pub(crate) fn error_text(error: &Value) -> String {
    match error {
        Value::String(text) => text.clone(),
        other => [&other["message"], &other["type"], &other["code"]]
            .iter()
            .filter_map(|value| value.as_str())
            .collect::<Vec<_>>()
            .join(" "),
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::prompt::Prompt;
    use super::*;

    fn request(prompt: &Prompt) -> Request<'_> {
        Request {
            model: "gpt-x",
            prompt,
            temperature: 0.3,
            max_tokens: 4096,
        }
    }

    #[test]
    fn asks_for_a_stream_with_the_system_and_user_parts() {
        let prompt = Prompt {
            system: "rules".into(),
            user: "<transcript>hi</transcript>".into(),
        };
        let body = body(&request(&prompt), Tweaks::default());
        assert_eq!(body["model"], "gpt-x");
        assert_eq!(body["stream"], true);
        assert_eq!(body["max_tokens"], 4096);
        assert!((body["temperature"].as_f64().unwrap() - 0.3).abs() < 1e-6);
        assert_eq!(
            body["messages"],
            json!([{"role": "system", "content": "rules"},
                   {"role": "user", "content": "<transcript>hi</transcript>"}])
        );
        let key = SecretString::from("sk-test".to_owned());
        let headers = headers(&key).unwrap();
        assert_eq!(headers[AUTHORIZATION], "Bearer sk-test");
        assert!(headers[AUTHORIZATION].is_sensitive());
    }

    #[test]
    fn adapts_to_what_a_400_names() {
        let tweaks = adapt(
            "Unsupported parameter: 'max_tokens' is not supported with this model. Use 'max_completion_tokens' instead.",
            Tweaks::default(),
        )
        .unwrap();
        assert!(tweaks.uses_completion_tokens);
        let prompt = Prompt {
            system: String::new(),
            user: String::new(),
        };
        let adapted = body(&request(&prompt), tweaks);
        assert!(adapted.get("max_tokens").is_none());
        assert_eq!(adapted["max_completion_tokens"], 4096);
        let tweaks = adapt(
            "Unsupported value: 'temperature' does not support 0.3",
            tweaks,
        )
        .unwrap();
        assert!(body(&request(&prompt), tweaks).get("temperature").is_none());
        assert!(adapt("temperature again", tweaks).is_none());
        assert!(adapt("model not found", Tweaks::default()).is_none());
    }

    #[test]
    fn reads_text_and_passes_over_reasoning() {
        assert_eq!(
            step(r#"{"choices":[{"index":0,"delta":{"role":"assistant","content":"把"}}]}"#),
            Step::Text("把".into())
        );
        assert_eq!(
            step(r#"{"choices":[{"delta":{"reasoning_content":"先想想"}}]}"#),
            Step::Thinking
        );
        assert_eq!(
            step(r#"{"choices":[{"delta":{"content":null,"reasoning_content":"…"}}]}"#),
            Step::Thinking
        );
        assert_eq!(
            step(r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#),
            Step::Nothing
        );
        assert_eq!(
            step(r#"{"choices":[],"usage":{"total_tokens":9}}"#),
            Step::Nothing
        );
        assert_eq!(step(" [DONE]"), Step::Done);
        assert_eq!(step(""), Step::Nothing);
        assert_eq!(step("{not json"), Step::Malformed);
        assert_eq!(
            step(r#"{"error":{"message":"Rate limit reached","type":"requests"}}"#),
            Step::Failed("Rate limit reached requests".into())
        );
    }

    #[test]
    fn reads_an_answer_that_came_whole() {
        let body = json!({"choices": [{"message": {"role": "assistant", "content": "整理好了"}}]});
        assert_eq!(whole(&body).as_deref(), Some("整理好了"));
        let parts = json!({"choices": [{"message": {"content": [
            {"type": "text", "text": "a"}, {"type": "image"}, {"type": "text", "text": "b"}
        ]}}]});
        assert_eq!(whole(&parts).as_deref(), Some("ab"));
        assert_eq!(whole(&json!({"id": "x"})), None);
    }
}
