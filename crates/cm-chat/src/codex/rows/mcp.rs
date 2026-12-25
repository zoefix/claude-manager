//! `mcpToolCall`: a tool of an MCP server.

use cm_chat_proto::limits::one_line;
use cm_chat_proto::{ImageType, ToolDetail, ToolState};
use serde_json::{Value, json};

use super::call::{self, state_of};
use super::{Official, Row};
use crate::codex::wire::{cut_total, list, text};

/// What the server says of a call the person did not allow, or never answered about.
const NOT_ALLOWED: [&str; 2] = [
    "user rejected MCP tool call",
    "user cancelled MCP tool call",
];
/// The longest picture an item holds, as base64, as the bridge's plugin bounds Claude's.
const MAX_IMAGE_CHARS: usize = 524_288;

pub(super) fn row(item: &Official<'_>) -> Row {
    let tool = format!("mcp__{}__{}", item.text("server"), item.text("tool"));
    let error = item.item.get("error");
    let error = error.and_then(|error| text(error, "message"));
    let is_refused = error.is_some_and(|words| NOT_ALLOWED.contains(&words));
    let state = match error {
        Some(_) if is_refused => ToolState::Stopped,
        Some(_) => ToolState::Error,
        None => state_of(item),
    };
    let nothing = json!({});
    let given = item.item.get("arguments").filter(|given| !given.is_null());
    let mut call = call::begun(item, &tool, given.unwrap_or(&nothing), state);
    call.is_refused |= is_refused;
    if state == ToolState::Done {
        call.detail = image_of(item.item);
    }
    let output = error.map_or_else(|| output_of(item.item), str::to_owned);
    call::row(item, call, call::ended(state, &output), None)
}

fn result_of(item: &Value) -> &Value {
    item.get("result").unwrap_or(&Value::Null)
}

/// The words it gave back, anything else among them by its name; its data where there is none.
fn output_of(item: &Value) -> String {
    let result = result_of(item);
    let parts: Vec<String> = list(result, "content")
        .iter()
        .filter_map(words_of)
        .collect();
    let words = parts.join("\n");
    let data = result
        .get("structuredContent")
        .filter(|data| !data.is_null());
    match data {
        Some(data) if words.is_empty() => serde_json::to_string_pretty(data).unwrap_or_default(),
        _ => words,
    }
}

fn words_of(part: &Value) -> Option<String> {
    let kind = text(part, "type")?;
    let words = match kind {
        "text" => text(part, "text"),
        "resource" => part.get("resource").and_then(|held| text(held, "text")),
        _ => None,
    };
    Some(words.map_or_else(|| format!("[{}]", one_line(kind)), str::to_owned))
}

/// The first picture it gave back.
fn image_of(item: &Value) -> Option<ToolDetail> {
    let mut parts = list(result_of(item), "content").iter().enumerate();
    let (index, part) = parts.find(|(_, part)| text(part, "type") == Some("image"))?;
    let media_type = match text(part, "mimeType")? {
        "image/png" => ImageType::Png,
        "image/jpeg" => ImageType::Jpeg,
        "image/gif" => ImageType::Gif,
        "image/webp" => ImageType::Webp,
        _ => return None,
    };
    let data = text(part, "data")?;
    let whole = cut_total(item, &format!("/result/content/{index}/data"));
    let is_held = whole.is_none() && data.len() <= MAX_IMAGE_CHARS;
    if is_held && !is_base64(data) {
        return None;
    }
    let padding = data.len() - data.trim_end_matches('=').len();
    let chars = whole.unwrap_or(data.len() as u64);
    Some(ToolDetail::Image {
        media_type,
        data: is_held.then(|| data.to_owned()),
        bytes: Some((chars.saturating_mul(3) / 4).saturating_sub(padding as u64)),
    })
}

fn is_base64(data: &str) -> bool {
    let digits = data.trim_end_matches('=');
    let is_digit = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/');
    !digits.is_empty() && data.len() - digits.len() <= 2 && digits.bytes().all(is_digit)
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::{ToolCall, ToolCategory};
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::codex::rows::tests::{OVER, RUNS, call, item, only, open, time, with};

    /// Four bytes.
    const DATA: &str = "iVBORw==";

    fn asked(fields: Value) -> Value {
        let common = json!({
            "server": "notes",
            "environmentId": null,
            "tool": "look",
            "status": "completed",
            "arguments": { "name": "one" },
            "appContext": null,
            "mcpAppUi": null,
            "pluginId": null,
            "readOnlyHint": true,
            "result": null,
            "error": null,
            "durationMs": 4,
        });
        item("mcpToolCall", "c-look", with(common, fields))
    }

    fn gave(content: Value, data: Value) -> Value {
        json!({ "result": { "content": content, "structuredContent": data, "_meta": null } })
    }

    fn failed(message: &str) -> Value {
        asked(json!({ "status": "failed", "error": { "message": message } }))
    }

    fn drawn(given: &Value) -> ToolCall {
        let row = only(given, RUNS);
        assert_eq!(row, only(given, OVER), "{given}");
        call(&row).clone()
    }

    fn output(content: Value, data: Value) -> Option<String> {
        drawn(&asked(gave(content, data))).output
    }

    #[test]
    fn a_tool_goes_by_the_name_claude_would_have_for_it() {
        let said = json!([{ "type": "text", "text": "note one: hello" }]);
        let call = drawn(&asked(gave(said, json!({ "name": "one", "size": 5 }))));
        assert_eq!(
            (call.name.as_str(), call.category),
            ("mcp__notes__look", ToolCategory::Other)
        );
        assert_eq!(call.input, Some(json!({ "name": "one" })));
        assert_eq!(
            (call.state, call.ended_at),
            (ToolState::Done, Some(time(11)))
        );
        assert_eq!(call.output.as_deref(), Some("note one: hello"));
        assert_eq!(call.detail, None);
    }

    #[test]
    fn everything_it_gave_back_is_told_of() {
        let parts = json!([
            { "type": "text", "text": "first" },
            { "type": "image", "data": DATA, "mimeType": "image/png" },
            { "type": "resource", "resource": { "uri": "notes://one", "text": "kept" } },
            { "type": "resource_link", "uri": "notes://two", "name": "two" },
            { "text": "of no kind" },
            { "type": "text", "text": "last" },
        ]);
        let told = "first\n[image]\nkept\n[resource_link]\nlast";
        assert_eq!(output(parts, Value::Null).as_deref(), Some(told));
        let data = output(json!([]), json!({ "size": 5 }));
        assert_eq!(data.as_deref(), Some("{\n  \"size\": 5\n}"));
        assert_eq!(output(json!(null), Value::Null).as_deref(), Some(""));
    }

    #[test]
    fn a_call_the_person_did_not_allow_is_no_failure() {
        for words in [
            "user rejected MCP tool call",
            "user cancelled MCP tool call",
        ] {
            let call = drawn(&failed(words));
            assert_eq!(
                (call.state, call.is_refused, call.output),
                (ToolState::Stopped, true, None),
                "{words}"
            );
        }
        let words = "MCP tool call requires approval, but approval policy is never";
        let call = drawn(&failed(words));
        assert_eq!(
            (call.state, call.is_refused, call.output.as_deref()),
            (ToolState::Error, false, Some(words))
        );
    }

    #[test]
    fn a_failure_of_the_tools_own_is_in_its_words() {
        let said = gave(
            json!([{ "type": "text", "text": "no such note" }]),
            Value::Null,
        );
        let call = drawn(&asked(with(said, json!({ "status": "failed" }))));
        assert_eq!(
            (call.state, call.output.as_deref()),
            (ToolState::Error, Some("no such note"))
        );
    }

    #[test]
    fn a_tool_that_runs_has_given_nothing_back() {
        let given = open(asked(json!({ "status": "inProgress", "arguments": null })));
        let row = only(&given, RUNS);
        let call = call(&row);
        assert_eq!((call.state, &call.output), (ToolState::Running, &None));
        assert_eq!(call.input, Some(json!({})));
    }

    fn picture(data: &str, media_type: &str) -> Value {
        let parts = json!([
            { "type": "text", "text": "here" },
            { "type": "image", "data": data, "mimeType": media_type },
        ]);
        asked(gave(parts, Value::Null))
    }

    #[test]
    fn a_picture_comes_with_the_call() {
        let image = |data: Option<&str>, bytes| {
            Some(ToolDetail::Image {
                media_type: ImageType::Png,
                data: data.map(str::to_owned),
                bytes: Some(bytes),
            })
        };
        let given = picture(DATA, "image/png");
        assert_eq!(drawn(&given).detail, image(Some(DATA), 4));
        let long = "A".repeat(MAX_IMAGE_CHARS + 4);
        assert_eq!(
            drawn(&picture(&long, "image/png")).detail,
            image(None, 393_219)
        );
        let mut cut = given;
        cut["_cut"] = json!([{ "at": "/result/content/1/data", "total": 4_000_000 }]);
        assert_eq!(drawn(&cut).detail, image(None, 2_999_998));
        for (data, media_type) in [
            (DATA, "image/svg+xml"),
            ("", "image/png"),
            ("====", "image/png"),
            ("not base64!", "image/png"),
        ] {
            assert_eq!(drawn(&picture(data, media_type)).detail, None, "{data}");
        }
    }
}
