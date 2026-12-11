//! The full client request's JSON (「大模型流式语音识别API」, 〈发送 full client request〉) and
//! the results the server answers with (〈full server response〉).

use cm_model::Language;
use serde::Deserialize;
use serde_json::{Value, json};

/// The two-way streaming interface carries about 100 tokens of hot words.
const HOTWORD_TOKENS: usize = 100;

/// The parameters: 16 kHz 16-bit mono PCM; punctuation and inverse text normalization on;
/// the full transcript in every result (`result_type: full`); the glossary as hot words;
/// Taiwan's script when the text is wanted in Traditional Chinese.
pub(crate) fn parameters(glossary: &[String], language: Language) -> Value {
    let mut request = json!({
        "model_name": "bigmodel",
        "enable_itn": true,
        "enable_punc": true,
        "result_type": "full",
    });
    if language == Language::ZhTw {
        request["output_zh_variant"] = json!("tw");
    }
    let hotwords = hotwords(glossary);
    if !hotwords.is_empty() {
        let words: Vec<Value> = hotwords.iter().map(|word| json!({"word": word})).collect();
        // `context` is itself JSON, as a string.
        request["corpus"] = json!({"context": json!({"hotwords": words}).to_string()});
    }
    json!({
        "audio": {"format": "pcm", "codec": "raw", "rate": 16_000, "bits": 16, "channel": 1},
        "request": request,
    })
}

/// The glossary's first terms that fit the hot word budget, by a rough token count: a CJK
/// character is a token, a run of other letters a token per four.
pub(crate) fn hotwords(glossary: &[String]) -> Vec<&str> {
    let mut used = 0;
    let mut words = Vec::new();
    for term in glossary {
        let cost = tokens(term);
        if used + cost > HOTWORD_TOKENS {
            break;
        }
        used += cost;
        words.push(term.as_str());
    }
    words
}

fn tokens(term: &str) -> usize {
    let mut count = 0;
    let mut run: usize = 0;
    for character in term.chars() {
        if character.is_ascii_alphanumeric() {
            run += 1;
            continue;
        }
        count += run.div_ceil(4);
        run = 0;
        if !character.is_whitespace() {
            count += 1;
        }
    }
    (count + run.div_ceil(4)).max(1)
}

/// The text of one server response: `result.text`, or its utterances joined when it has no
/// text. `result` may come as one object or as a list of them.
pub(crate) fn result_text(payload: &Value) -> Option<String> {
    let result = payload.get("result")?;
    let results: Vec<AsrResult> = match result {
        Value::Array(items) => items
            .iter()
            .filter_map(|item| serde_json::from_value(item.clone()).ok())
            .collect(),
        other => vec![serde_json::from_value(other.clone()).ok()?],
    };
    let texts: Vec<String> = results.into_iter().filter_map(AsrResult::text).collect();
    if texts.is_empty() {
        None
    } else {
        Some(join(texts.iter().map(String::as_str)))
    }
}

#[derive(Deserialize)]
struct AsrResult {
    text: Option<String>,
    #[serde(default)]
    utterances: Vec<Utterance>,
}

#[derive(Deserialize)]
struct Utterance {
    #[serde(default)]
    text: String,
    /// A sentence the recognizer will not revise any more.
    #[serde(default)]
    #[allow(
        dead_code,
        reason = "parsed for the record; the full text already counts it"
    )]
    definite: bool,
}

impl AsrResult {
    fn text(self) -> Option<String> {
        match self.text {
            Some(text) => Some(text),
            None if !self.utterances.is_empty() => Some(join(
                self.utterances
                    .iter()
                    .map(|utterance| utterance.text.as_str()),
            )),
            None => None,
        }
    }
}

/// Pieces of text in order, a space only between two words of letters.
fn join<'a>(pieces: impl Iterator<Item = &'a str>) -> String {
    let mut joined = String::new();
    for piece in pieces {
        let piece = piece.trim();
        if piece.is_empty() {
            continue;
        }
        let needs_space = joined.ends_with(|c: char| c.is_ascii_alphanumeric())
            && piece.starts_with(|c: char| c.is_ascii_alphanumeric());
        if needs_space {
            joined.push(' ');
        }
        joined.push_str(piece);
    }
    joined
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_for_pcm_with_punctuation_and_the_full_text() {
        let parameters = parameters(&[], Language::En);
        assert_eq!(
            parameters["audio"],
            json!({"format": "pcm", "codec": "raw", "rate": 16000, "bits": 16, "channel": 1})
        );
        let request = &parameters["request"];
        assert_eq!(request["model_name"], "bigmodel");
        assert_eq!(request["enable_itn"], true);
        assert_eq!(request["enable_punc"], true);
        assert_eq!(request["result_type"], "full");
        assert!(request.get("corpus").is_none());
        assert!(request.get("output_zh_variant").is_none());
    }

    #[test]
    fn sends_the_glossary_as_hot_words_inside_a_json_string() {
        let glossary = vec!["Tauri".to_owned(), "火山引擎".to_owned()];
        let parameters = parameters(&glossary, Language::ZhTw);
        let request = &parameters["request"];
        assert_eq!(request["output_zh_variant"], "tw");
        let context = request["corpus"]["context"].as_str().unwrap();
        let context: Value = serde_json::from_str(context).unwrap();
        assert_eq!(
            context,
            json!({"hotwords": [{"word": "Tauri"}, {"word": "火山引擎"}]})
        );
    }

    #[test]
    fn hot_words_stop_at_the_budget() {
        assert_eq!(tokens("Tauri"), 2);
        assert_eq!(tokens("火山引擎"), 4);
        assert_eq!(tokens("cm-daemon"), 4);
        let glossary: Vec<String> = (0..80).map(|index| format!("詞{index:02}")).collect();
        let words = hotwords(&glossary);
        assert_eq!(words.len(), 50, "two tokens each");
        assert_eq!(words[0], "詞00");
    }

    #[test]
    fn reads_the_text_of_the_documents_example() {
        let payload = json!({
            "audio_info": {"duration": 3696},
            "result": {
                "text": "这是字节跳动， 今日头条母公司。",
                "utterances": [
                    {"definite": true, "end_time": 1705, "start_time": 0, "text": "这是字节跳动，"},
                    {"definite": true, "end_time": 3696, "start_time": 2110, "text": "今日头条母公司。"}
                ]
            }
        });
        assert_eq!(
            result_text(&payload).as_deref(),
            Some("这是字节跳动， 今日头条母公司。")
        );
    }

    #[test]
    fn joins_utterances_when_there_is_no_text() {
        let payload = json!({"result": {"utterances": [
            {"definite": true, "text": "Run the"},
            {"definite": false, "text": "tests"},
            {"definite": false, "text": "，然后提交"}
        ]}});
        assert_eq!(
            result_text(&payload).as_deref(),
            Some("Run the tests，然后提交")
        );
        let list = json!({"result": [{"text": "第一句。"}, {"text": "第二句。"}]});
        assert_eq!(result_text(&list).as_deref(), Some("第一句。第二句。"));
        assert_eq!(result_text(&json!({"audio_info": {}})), None);
        assert_eq!(result_text(&Value::Null), None);
    }
}
