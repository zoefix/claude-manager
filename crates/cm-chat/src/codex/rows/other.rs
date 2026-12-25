//! The calls that say little of what came of them: a search of the web, a picture looked at, a
//! subagent started; and every kind of item this app does not know.

use cm_chat_proto::limits::{cut_chars, one_line};
use cm_chat_proto::{Source, ToolDetail, ToolState};
use serde_json::{Map, Value, json};

use super::call::{self, state_of};
use super::cut::MARK;
use super::{Official, Row};
use crate::codex::notices;
use crate::codex::wire::{list, text};

/// What a search's detail holds, as the bridge's plugin bounds Claude's.
const MAX_SOURCES: usize = 20;
const MAX_QUERY_CHARS: usize = 300;
const MAX_URL_CHARS: usize = 2048;
/// What an item says of itself rather than of what it does.
const OF_THE_ITEM: [&str; 5] = ["type", "id", "startedAtMs", "completedAtMs", "_cut"];
/// Longer than this in one piece it is data, such as a picture's, and no words.
const MAX_WORD_BYTES: usize = 1000;

/// `webSearch`: what it looks for is known only once it is over.
pub(super) fn search(item: &Official<'_>) -> Row {
    let query = query_of(item.item).unwrap_or_default();
    let input = if query.is_empty() {
        json!({})
    } else {
        json!({ "query": query })
    };
    let state = state_of(item);
    let mut call = call::begun(item, "WebSearch", &input, state);
    if state == ToolState::Done {
        let sources = sources_of(list(item.item, "results"));
        call.detail = (!sources.is_empty()).then(|| ToolDetail::Sources {
            query: cut_chars(query, MAX_QUERY_CHARS).to_owned(),
            sources,
        });
    }
    call::row(item, call, call::ended(state, ""), None)
}

fn query_of(item: &Value) -> Option<&str> {
    let action = item.get("action").unwrap_or(&Value::Null);
    let queries = list(action, "queries").iter().filter_map(Value::as_str);
    [text(item, "query"), text(action, "query")]
        .into_iter()
        .flatten()
        .chain(queries)
        .chain(
            ["url", "pattern"]
                .into_iter()
                .filter_map(|key| text(action, key)),
        )
        .find(|query| !query.trim().is_empty())
}

/// The pages among what a search found. The server gives its results through without saying what
/// they look like.
fn sources_of(results: &[Value]) -> Vec<Source> {
    let source = |result: &Value| {
        let url = text(result, "url").filter(|url| is_web_url(url))?;
        let title = text(result, "title").map(one_line);
        Some(Source {
            title: title
                .filter(|title| !title.is_empty())
                .unwrap_or_else(|| one_line(url)),
            url: url.to_owned(),
        })
    };
    results
        .iter()
        .filter_map(source)
        .take(MAX_SOURCES)
        .collect()
}

fn is_web_url(url: &str) -> bool {
    let is_web = url.starts_with("https://") || url.starts_with("http://");
    let is_plain = |c: char| !c.is_control() && !c.is_whitespace();
    is_web && url.chars().count() <= MAX_URL_CHARS && url.chars().all(is_plain)
}

/// `imageView`: a picture of this computer the model looked at.
pub(super) fn picture(item: &Official<'_>) -> Row {
    let input = json!({ "file_path": item.text("path") });
    let state = state_of(item);
    let call = call::begun(item, "Read", &input, state);
    call::row(item, call, call::ended(state, ""), None)
}

/// Whether an item starts a subagent. Others of its kinds wait for one, steer it or tell how it
/// stands, over and over.
pub(crate) fn starts_subagent(item: &Value) -> bool {
    match text(item, "type") {
        Some("collabAgentToolCall") => text(item, "tool") == Some("spawnAgent"),
        Some("subAgentActivity") => text(item, "kind") == Some("started"),
        _ => false,
    }
}

/// `collabAgentToolCall` and `subAgentActivity`: only the one that starts a subagent has a row.
pub(super) fn agent(item: &Official<'_>) -> Option<Row> {
    if !starts_subagent(item.item) {
        return None;
    }
    let prompt = item.text("prompt");
    let name = item.text("agentPath").rsplit('/').next();
    let title = name.filter(|name| !name.is_empty()).unwrap_or(prompt);
    let input: Map<String, Value> = [
        ("description", one_line(title)),
        ("prompt", prompt.to_owned()),
    ]
    .into_iter()
    .filter(|(_, words)| !words.is_empty())
    .map(|(key, words)| (key.to_owned(), Value::from(words)))
    .collect();
    let state = state_of(item);
    let call = call::begun(item, "Agent", &Value::Object(input), state);
    let output = match state {
        ToolState::Error => failure_of(item.item).unwrap_or_default(),
        _ => "",
    };
    Some(call::row(item, call, call::ended(state, output), None))
}

/// `contextCompaction`, once it got through.
pub(super) fn compacted(item: &Official<'_>) -> Option<Row> {
    let has_ended = item.ended().is_some() || item.place.is_over;
    has_ended.then(|| item.row(notices::compacted()))
}

/// Why a subagent did not start, where the server says.
fn failure_of(item: &Value) -> Option<&str> {
    let states = item.get("agentsStates")?.as_object()?;
    states.values().find_map(|state| text(state, "message"))
}

/// Any other kind of item, by the server's own name for it and with all that it says.
pub(super) fn unknown(item: &Official<'_>, kind: &str) -> Row {
    let fields = item.item.as_object().into_iter().flatten();
    let given: Map<String, Value> = fields
        .filter(|(key, _)| !OF_THE_ITEM.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), without_data(value)))
        .collect();
    let state = state_of(item);
    let call = call::begun(item, kind, &Value::Object(given), state);
    call::row(item, call, call::ended(state, ""), None)
}

/// `value` without what no person reads.
fn without_data(value: &Value) -> Value {
    match value {
        Value::String(text) if is_data(text) => Value::from("[data left out]"),
        Value::Array(entries) => entries.iter().map(without_data).collect(),
        Value::Object(fields) => fields
            .iter()
            .map(|(key, value)| (key.clone(), without_data(value)))
            .collect(),
        other => other.clone(),
    }
}

fn is_data(text: &str) -> bool {
    let is_plain = |c: char| c.is_ascii() && !c.is_whitespace();
    text.len() > MAX_WORD_BYTES && text.split(MARK).all(|part| part.chars().all(is_plain))
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::limits::{MAX_TOOL_INPUT_BYTES, encoded_len};
    use cm_chat_proto::{ToolCall, ToolCategory};
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::codex::rows::rows_of;
    use crate::codex::rows::tests::{OVER, RUNS, call, item, only, open, time};

    fn drawn(given: &Value) -> ToolCall {
        let row = only(given, RUNS);
        assert_eq!(row, only(given, OVER), "{given}");
        call(&row).clone()
    }

    fn searched(query: &str, action: Value, results: Value) -> Value {
        let fields = json!({ "query": query, "action": action, "results": results });
        item("webSearch", "ws1", fields)
    }

    #[test]
    fn a_search_shows_what_it_looked_for() {
        let begun = open(searched("", json!({ "type": "other" }), Value::Null));
        let row = only(&begun, RUNS);
        assert_eq!(call(&row).state, ToolState::Running);
        assert_eq!(call(&row).input, Some(json!({})));

        let action = json!({
            "type": "search", "query": "codex app-server", "queries": ["codex app-server"],
        });
        let call = drawn(&searched("codex app-server", action, Value::Null));
        assert_eq!(
            (call.name.as_str(), call.category),
            ("WebSearch", ToolCategory::Web)
        );
        assert_eq!(call.input, Some(json!({ "query": "codex app-server" })));
        assert_eq!(
            (call.state, call.output.as_deref()),
            (ToolState::Done, Some(""))
        );
        assert_eq!((call.detail, call.ended_at), (None, Some(time(11))));
    }

    #[test]
    fn a_search_without_a_query_shows_what_it_did_instead() {
        for (action, shown) in [
            (
                json!({ "type": "search", "query": null, "queries": ["", "two"] }),
                "two",
            ),
            (
                json!({ "type": "openPage", "url": "https://example.com/a" }),
                "https://example.com/a",
            ),
            (
                json!({ "type": "findInPage", "url": null, "pattern": "relay" }),
                "relay",
            ),
        ] {
            let call = drawn(&searched("", action, Value::Null));
            assert_eq!(call.input, Some(json!({ "query": shown })));
        }
    }

    #[test]
    fn a_search_names_the_pages_it_found() {
        let results = json!([
            { "title": "One", "url": "https://example.com/1", "snippet": "…" },
            { "title": null, "url": "http://example.com/2" },
            { "title": "No page", "url": "file:///etc/passwd" },
            { "title": "Odd", "url": "https://example.com/a b" },
            "words",
            null,
        ]);
        let call = drawn(&searched("pages", Value::Null, results));
        let source = |title: &str, url: &str| Source {
            title: title.to_owned(),
            url: url.to_owned(),
        };
        let sources = vec![
            source("One", "https://example.com/1"),
            source("http://example.com/2", "http://example.com/2"),
        ];
        assert_eq!(
            call.detail,
            Some(ToolDetail::Sources {
                query: "pages".to_owned(),
                sources
            })
        );
        let many: Vec<Value> = (0..30)
            .map(|at| json!({ "url": format!("https://example.com/{at}") }))
            .collect();
        assert_eq!(sources_of(&many).len(), MAX_SOURCES);
    }

    #[test]
    fn a_picture_the_model_looked_at_is_read() {
        let path = "/home/lab/work/small.png";
        let call = drawn(&item(
            "imageView",
            "call_view_0000000000001",
            json!({ "path": path }),
        ));
        assert_eq!(
            (call.name.as_str(), call.category),
            ("Read", ToolCategory::Read)
        );
        assert_eq!(call.input, Some(json!({ "file_path": path })));
        assert_eq!(
            (call.target.as_deref(), call.output.as_deref()),
            (Some("small.png"), Some(""))
        );
        assert_eq!(call.detail, None);
    }

    fn activity(kind: &str) -> Value {
        let fields = json!({
            "model": "a-model",
            "reasoningEffort": "low",
            "kind": kind,
            "agentThreadId": "01a2a272-0000-7000-8000-00000000000a",
            "agentPath": "/root/counter",
        });
        item("subAgentActivity", "s1", fields)
    }

    fn collab(tool: &str, status: &str, message: Value) -> Value {
        let agent = "01a2a272-0000-7000-8000-00000000000a";
        let fields = json!({
            "tool": tool,
            "status": status,
            "senderThreadId": "01a2a272-0000-7000-8000-000000000001",
            "receiverThreadIds": [agent],
            "prompt": "Count the files\nin every folder",
            "model": "a-model",
            "reasoningEffort": "medium",
            "agentsStates": { agent: { "status": "pendingInit", "message": message } },
        });
        item("collabAgentToolCall", "v1", fields)
    }

    #[test]
    fn a_subagent_shows_when_it_starts() {
        let call = drawn(&activity("started"));
        assert_eq!(
            (call.name.as_str(), call.category),
            ("Agent", ToolCategory::Agent)
        );
        assert_eq!(call.input, Some(json!({ "description": "counter" })));
        assert_eq!(
            (call.state, call.output.as_deref()),
            (ToolState::Done, Some(""))
        );

        let call = drawn(&collab("spawnAgent", "completed", Value::Null));
        let prompt = "Count the files\nin every folder";
        assert_eq!(
            call.input,
            Some(json!({ "description": "Count the files", "prompt": prompt }))
        );
        let call = drawn(&collab("spawnAgent", "failed", json!("too many")));
        assert_eq!(
            (call.state, call.output.as_deref()),
            (ToolState::Error, Some("too many"))
        );
        assert_eq!(
            drawn(&collab("spawnAgent", "failed", Value::Null))
                .output
                .as_deref(),
            Some("")
        );
    }

    #[test]
    fn what_a_subagent_does_later_has_no_row() {
        for kind in [
            "interacted",
            "interrupted",
            "completed",
            "a word of later on",
        ] {
            assert_eq!(rows_of(&activity(kind), RUNS), [], "{kind}");
        }
        for tool in [
            "sendInput",
            "resumeAgent",
            "wait",
            "closeAgent",
            "listAgents",
        ] {
            assert_eq!(
                rows_of(&collab(tool, "completed", Value::Null), RUNS),
                [],
                "{tool}"
            );
        }
    }

    #[test]
    fn a_kind_nobody_knows_shows_by_its_own_name() {
        let fields = json!({
            "namespace": null,
            "tool": "lookup",
            "arguments": { "id": 7 },
            "status": "completed",
            "contentItems": [{ "type": "inputText", "text": "seven" }],
            "success": true,
            "durationMs": 3,
        });
        let call = drawn(&item("dynamicToolCall", "d1", fields.clone()));
        assert_eq!(
            (call.name.as_str(), call.category),
            ("dynamicToolCall", ToolCategory::Other)
        );
        assert_eq!(
            (call.state, call.output.as_deref()),
            (ToolState::Done, Some(""))
        );
        assert_eq!(call.input, Some(fields));

        let asleep = drawn(&item("sleep", "s1", json!({ "durationMs": 500 })));
        assert_eq!(
            (asleep.name.as_str(), asleep.state),
            ("sleep", ToolState::Done)
        );
        assert_eq!(asleep.input, Some(json!({ "durationMs": 500 })));
    }

    #[test]
    fn data_is_no_words() {
        let made = json!({
            "status": "failed",
            "revisedPrompt": "一只猫".repeat(400),
            "result": "iVBORw0KGgo".repeat(10_000),
            "inputImages": [{ "url": format!("data:image/png;base64,{}", "A".repeat(2000)) }],
            "_cut": [{ "at": "/result", "total": 3_000_000 }],
        });
        let call = drawn(&item("imageGeneration", "ig1", made.clone()));
        let input = call.input.expect("an input");
        assert_eq!(input["result"], json!("[data left out]"));
        assert_eq!(input["inputImages"], json!([{ "url": "[data left out]" }]));
        assert_eq!(input["revisedPrompt"], made["revisedPrompt"]);
        assert_eq!(
            (call.state, call.output.as_deref()),
            (ToolState::Error, Some(""))
        );
    }

    #[test]
    fn a_kind_nobody_knows_never_takes_more_than_any_call() {
        let words = "many words ".repeat(20_000);
        let given = item(
            "aKindOfLaterOn",
            "k1",
            json!({ "one": words, "two": words, "three": [words] }),
        );
        let input = drawn(&given).input.expect("an input");
        assert!(encoded_len(&input).is_ok_and(|bytes| bytes <= MAX_TOOL_INPUT_BYTES));
        let named = drawn(&item(&"kind ".repeat(100), "k2", json!({})));
        assert_eq!(named.name.chars().count(), 200);
    }
}
