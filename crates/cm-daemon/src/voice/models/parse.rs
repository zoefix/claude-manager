//! Model lists as the services answer them, read defensively: OpenAI-compatible services put
//! the list under `data` (OpenAI, DeepSeek, OpenRouter, Ollama's `/v1`), under `models`
//! (Ollama's own API) or answer a bare array; Anthropic pages with `has_more` and `last_id`.
//! Unknown fields are ignored; what can't be read as a list is "no listing".

use std::cmp::Ordering;

use cm_proto::VoiceModel;
use serde_json::Value;

/// The most models kept.
pub(crate) const MAX_MODELS: usize = 2000;
const MAX_ID_CHARS: usize = 256;
const MAX_NAME_CHARS: usize = 256;

/// Words in an id that mark a model as not for chat. Only clear cases: when unsure, a model
/// stays in the list.
const NOT_CHAT: [&str; 8] = [
    "embed",
    "rerank",
    "tts",
    "whisper",
    "transcribe",
    "dall-e",
    "gpt-image",
    "moderation",
];

/// The answer is no model list.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct NotAList;

/// An OpenAI-compatible answer: `{data: [...]}`, `{models: [...]}` or `[...]`.
pub(crate) fn openai(body: &Value) -> Result<Vec<VoiceModel>, NotAList> {
    let items = match body {
        Value::Array(items) => items,
        Value::Object(object) => object
            .get("data")
            .or_else(|| object.get("models"))
            .and_then(Value::as_array)
            .ok_or(NotAList)?,
        _ => return Err(NotAList),
    };
    Ok(items.iter().filter_map(model).collect())
}

/// One page of Anthropic's list, and the id to continue after when there is more.
pub(crate) fn anthropic(body: &Value) -> Result<(Vec<VoiceModel>, Option<String>), NotAList> {
    let items = body.get("data").and_then(Value::as_array).ok_or(NotAList)?;
    let models: Vec<VoiceModel> = items.iter().filter_map(model).collect();
    let has_more = body.get("has_more").and_then(Value::as_bool) == Some(true);
    let next = body
        .get("last_id")
        .and_then(Value::as_str)
        .filter(|_| has_more)
        .map(str::to_owned);
    Ok((models, next))
}

/// One item: a bare id, or an object whose id is `id`, else `name`, else `model`.
fn model(item: &Value) -> Option<VoiceModel> {
    let text = |key: &str| {
        item.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
    };
    let id = match item {
        Value::String(id) => id.trim(),
        Value::Object(_) => text("id")
            .or_else(|| text("name"))
            .or_else(|| text("model"))?,
        _ => return None,
    };
    if id.is_empty() || id.chars().count() > MAX_ID_CHARS || id.chars().any(char::is_control) {
        return None;
    }
    let name = text("display_name")
        .or_else(|| text("name"))
        .filter(|name| *name != id && name.chars().count() <= MAX_NAME_CHARS)
        .map(str::to_owned);
    let owned_by = text("owned_by")
        .filter(|owner| owner.chars().count() <= MAX_NAME_CHARS)
        .map(str::to_owned);
    Some(VoiceModel {
        id: id.to_owned(),
        name,
        owned_by,
        created: created(item),
    })
}

/// `created` in Unix seconds (a number or a numeric string), or Anthropic's `created_at`.
fn created(item: &Value) -> Option<i64> {
    match item.get("created") {
        Some(Value::Number(number)) => number.as_i64(),
        Some(Value::String(text)) => text.parse().ok(),
        _ => item
            .get("created_at")
            .and_then(Value::as_str)
            .and_then(|text| text.parse::<jiff::Timestamp>().ok())
            .map(jiff::Timestamp::as_second),
    }
    .filter(|seconds| *seconds > 0)
}

/// Whether `id` can be a chat model, by the words in it.
pub(crate) fn is_chat_model(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    !NOT_CHAT.iter().any(|word| id.contains(word))
}

/// Chat models only, each id once, newest first where dated, then in natural order of
/// their ids; at most [`MAX_MODELS`].
pub(crate) fn tidy(models: Vec<VoiceModel>) -> Vec<VoiceModel> {
    let mut kept: Vec<VoiceModel> = Vec::with_capacity(models.len().min(MAX_MODELS));
    for model in models {
        if is_chat_model(&model.id) && !kept.iter().any(|other| other.id == model.id) {
            kept.push(model);
        }
    }
    kept.sort_by(|a, b| {
        b.created
            .cmp(&a.created)
            .then_with(|| natural(&a.id, &b.id))
    });
    kept.truncate(MAX_MODELS);
    kept
}

/// Compares text with its runs of digits as numbers: `gpt-4` before `gpt-10`.
pub(crate) fn natural(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    loop {
        match (a.first(), b.first()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let (length_a, length_b) = (digits(a), digits(b));
                let (number_a, number_b) =
                    (significant(&a[..length_a]), significant(&b[..length_b]));
                let order = number_a
                    .len()
                    .cmp(&number_b.len())
                    .then_with(|| number_a.cmp(number_b));
                if order != Ordering::Equal {
                    return order;
                }
                a = &a[length_a..];
                b = &b[length_b..];
            }
            (Some(x), Some(y)) => {
                let order = x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase());
                if order != Ordering::Equal {
                    return order;
                }
                a = &a[1..];
                b = &b[1..];
            }
        }
    }
}

/// How many digits `text` starts with.
fn digits(text: &[u8]) -> usize {
    text.iter().take_while(|byte| byte.is_ascii_digit()).count()
}

/// Digits without their leading zeros.
fn significant(digits: &[u8]) -> &[u8] {
    let zeros = digits.iter().take_while(|byte| **byte == b'0').count();
    &digits[zeros..]
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn ids(models: &[VoiceModel]) -> Vec<&str> {
        models.iter().map(|model| model.id.as_str()).collect()
    }

    #[test]
    fn reads_openais_list() {
        let body = json!({"object": "list", "data": [
            {"id": "gpt-4.1", "object": "model", "created": 1_744_316_542, "owned_by": "system"},
            {"id": "text-embedding-3-large", "object": "model", "created": 1_705_953_180, "owned_by": "system"},
            {"id": "gpt-4o-mini-tts", "object": "model", "created": 1_742_403_959, "owned_by": "system"},
            {"id": "gpt-5", "object": "model", "created": 1_754_425_777, "owned_by": "system"},
            {"id": "whisper-1", "object": "model", "created": 1_677_532_384, "owned_by": "openai-internal"},
            {"id": "omni-moderation-latest", "object": "model", "created": 1_731_689_265, "owned_by": "system"}
        ]});
        let models = tidy(openai(&body).unwrap());
        assert_eq!(ids(&models), ["gpt-5", "gpt-4.1"]);
        assert_eq!(models[0].owned_by.as_deref(), Some("system"));
        assert_eq!(models[0].created, Some(1_754_425_777));
        assert_eq!(models[0].name, None);
    }

    #[test]
    fn reads_deepseeks_list() {
        let body = json!({"object": "list", "data": [
            {"id": "deepseek-reasoner", "object": "model", "owned_by": "deepseek"},
            {"id": "deepseek-chat", "object": "model", "owned_by": "deepseek"}
        ]});
        let models = tidy(openai(&body).unwrap());
        assert_eq!(ids(&models), ["deepseek-chat", "deepseek-reasoner"]);
    }

    #[test]
    fn reads_openrouters_list() {
        let body = json!({"data": [
            {
                "id": "anthropic/claude-opus-5.5",
                "canonical_slug": "anthropic/claude-opus-5.5",
                "name": "Anthropic: Claude Opus 5.5",
                "created": 1_780_000_000,
                "context_length": 1_000_000,
                "architecture": {"modality": "text+image->text", "input_modalities": ["text", "image"]},
                "pricing": {"prompt": "0.000004", "completion": "0.00002"},
                "top_provider": {"is_moderated": true}
            },
            {"id": "deepseek/deepseek-chat-v3.1", "name": "DeepSeek: DeepSeek V3.1", "created": 1_755_779_628}
        ]});
        let models = tidy(openai(&body).unwrap());
        assert_eq!(
            ids(&models),
            ["anthropic/claude-opus-5.5", "deepseek/deepseek-chat-v3.1"]
        );
        assert_eq!(
            models[0].name.as_deref(),
            Some("Anthropic: Claude Opus 5.5")
        );
    }

    #[test]
    fn reads_ollamas_lists() {
        let compatible = json!({"object": "list", "data": [
            {"id": "qwen3:8b", "object": "model", "created": 1_746_000_000, "owned_by": "library"},
            {"id": "nomic-embed-text:latest", "object": "model", "created": 1_745_000_000, "owned_by": "library"}
        ]});
        assert_eq!(ids(&tidy(openai(&compatible).unwrap())), ["qwen3:8b"]);
        let native = json!({"models": [
            {"name": "llama3.2:latest", "model": "llama3.2:latest", "modified_at": "2025-01-01T00:00:00Z", "size": 2_019_393_189},
            {"model": "gemma3:4b"}
        ]});
        assert_eq!(
            ids(&tidy(openai(&native).unwrap())),
            ["gemma3:4b", "llama3.2:latest"]
        );
        let bare = json!(["model-b", {"id": "model-a"}, 7, null]);
        assert_eq!(ids(&tidy(openai(&bare).unwrap())), ["model-a", "model-b"]);
    }

    #[test]
    fn reads_anthropics_pages() {
        let first = json!({
            "data": [
                {"type": "model", "id": "claude-opus-5-5", "display_name": "Claude Opus 5.5", "created_at": "2026-10-01T00:00:00Z"},
                {"type": "model", "id": "claude-sonnet-5-5", "display_name": "Claude Sonnet 5.5", "created_at": "2026-09-15T00:00:00Z"}
            ],
            "has_more": true,
            "first_id": "claude-opus-5-5",
            "last_id": "claude-sonnet-5-5"
        });
        let (models, next) = anthropic(&first).unwrap();
        assert_eq!(next.as_deref(), Some("claude-sonnet-5-5"));
        assert_eq!(models[0].name.as_deref(), Some("Claude Opus 5.5"));
        assert_eq!(
            models[0].created,
            Some(
                "2026-10-01T00:00:00Z"
                    .parse::<jiff::Timestamp>()
                    .unwrap()
                    .as_second()
            )
        );
        let last = json!({
            "data": [{"type": "model", "id": "claude-haiku-5-5", "display_name": "Claude Haiku 5.5", "created_at": "2026-08-01T00:00:00Z"}],
            "has_more": false,
            "last_id": "claude-haiku-5-5"
        });
        let (more, next) = anthropic(&last).unwrap();
        assert_eq!(next, None);
        let all = tidy(models.into_iter().chain(more).collect());
        assert_eq!(
            ids(&all),
            ["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"]
        );
    }

    #[test]
    fn refuses_what_is_no_list() {
        for body in [
            json!({"error": {"message": "Not Found"}}),
            json!({"data": "nope"}),
            json!("<html>"),
            json!(null),
            json!({"object": "list"}),
        ] {
            assert_eq!(openai(&body), Err(NotAList), "{body}");
        }
        assert_eq!(anthropic(&json!({"models": []})), Err(NotAList));
        let odd = json!({"data": [
            {"id": ""}, {"id": "a\u{7}b"}, {"object": "model"}, {"id": "x".repeat(MAX_ID_CHARS + 1)},
            {"id": "kept", "created": "1700000000", "name": "kept"}
        ]});
        let models = openai(&odd).unwrap();
        assert_eq!(ids(&models), ["kept"]);
        assert_eq!(models[0].created, Some(1_700_000_000));
        assert_eq!(models[0].name, None, "a name that is the id adds nothing");
    }

    #[test]
    fn leaves_out_only_clear_non_chat_models() {
        for dropped in [
            "text-embedding-3-small",
            "doubao-embedding-large",
            "bge-reranker-v2-m3",
            "gpt-4o-mini-tts",
            "whisper-1",
            "gpt-4o-transcribe",
            "dall-e-3",
            "gpt-image-1",
            "text-moderation-latest",
        ] {
            assert!(!is_chat_model(dropped), "{dropped}");
        }
        for kept in [
            "gpt-4o-audio-preview",
            "doubao-1.5-vision-pro",
            "qwen-vl-max",
            "deepseek-chat",
            "glm-4.5",
            "moonshot-v1-8k",
            "kimi-k2",
        ] {
            assert!(is_chat_model(kept), "{kept}");
        }
    }

    #[test]
    fn sorts_numbers_as_numbers_and_keeps_each_id_once() {
        let model = |id: &str| VoiceModel {
            id: id.to_owned(),
            name: None,
            owned_by: None,
            created: None,
        };
        let models = tidy(vec![
            model("gpt-10"),
            model("gpt-4"),
            model("GPT-4o"),
            model("gpt-4"),
            model("gpt-04-mini"),
        ]);
        assert_eq!(ids(&models), ["gpt-4", "gpt-04-mini", "GPT-4o", "gpt-10"]);
        assert_eq!(natural("a2", "a10"), Ordering::Less);
        assert_eq!(natural("a", "a1"), Ordering::Less);
        let many: Vec<VoiceModel> = (0..MAX_MODELS + 5)
            .map(|index| model(&format!("m{index}")))
            .collect();
        assert_eq!(tidy(many).len(), MAX_MODELS);
    }
}
