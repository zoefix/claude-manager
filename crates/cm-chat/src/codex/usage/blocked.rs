//! A command that never ran, as a hook turned it away.

use cm_chat_proto::limits::{MAX_TOOL_OUTPUT_BYTES, head_and_tail, one_line};
use cm_chat_proto::{ItemBody, ToolCall, ToolCategory, ToolState};
use serde_json::Value;

use crate::codex::rows::{Row, row_id};
use crate::codex::wire::{list, seconds, text};

/// Where this app writes its hooks. A reason of theirs names the command in its first line.
const OURS: &str = "/etc/codex/requirements.toml";

/// The row of a command a hook turned away before it ran, from `hook/completed`: nothing else
/// tells of it, neither an item nor the history. None for any other hook. What the command was
/// the server does not say, only why it did not run.
pub(crate) fn blocked_row(params: &Value) -> Option<Row> {
    let run = params.get("run")?;
    let is_before = text(run, "eventName") == Some("preToolUse");
    if !is_before || text(run, "status") != Some("blocked") {
        return None;
    }
    // `pre-tool-use:0:<where the hook is written>:<the call's id>`.
    let (_, call) = text(run, "id")?.rsplit_once(':')?;
    if call.is_empty() {
        return None;
    }
    let id = row_id(call, text(params, "turnId").unwrap_or_default());
    let reasons = reasons_of(run);
    let is_ours = text(run, "sourcePath") == Some(OURS);
    let target = is_ours.then(|| one_line(&reasons));
    let shown = head_and_tail(&reasons, MAX_TOOL_OUTPUT_BYTES);
    let full = shown.total.map(|_| reasons);
    let body = ItemBody::Tool(Box::new(ToolCall {
        call: id.clone(),
        name: "Bash".to_owned(),
        category: ToolCategory::Command,
        group: id.clone(),
        target: target.filter(|command| !command.is_empty()),
        state: ToolState::Stopped,
        is_blocked: false,
        is_refused: true,
        file_change: None,
        input: None,
        output: Some(shown.text).filter(|reasons| !reasons.is_empty()),
        output_total: shown.total,
        detail: None,
        ended_at: seconds(run, "completedAt"),
        crew: None,
    }));
    Some(Row {
        id,
        at: seconds(run, "startedAt"),
        body,
        full,
        reference: None,
    })
}

/// Why a hook turned a message of the person's away, from `hook/completed`: the model never sees
/// it, and only this tells.
pub(crate) fn refused_message(params: &Value) -> Option<String> {
    let run = params.get("run")?;
    let is_message = text(run, "eventName") == Some("userPromptSubmit");
    let is_refused = text(run, "status") == Some("blocked");
    (is_message && is_refused).then(|| reasons_of(run))
}

/// What the hook said, and what went wrong with it.
fn reasons_of(run: &Value) -> String {
    let words: Vec<&str> = list(run, "entries")
        .iter()
        .filter(|entry| matches!(text(entry, "kind"), Some("feedback" | "error")))
        .filter_map(|entry| text(entry, "text"))
        .collect();
    words.join("\n")
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::Timestamp;
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    const TURN: &str = "01a2a28e-aa5b-7cb2-a4ab-0ed3119de59e";

    fn hook(event: &str, status: &str, id: &str, entries: &Value) -> Value {
        json!({
            "threadId": "th",
            "turnId": TURN,
            "run": {
                "id": id,
                "eventName": event,
                "handlerType": "command",
                "executionMode": "sync",
                "scope": "turn",
                "sourcePath": "/etc/codex/requirements.toml",
                "source": "system",
                "displayOrder": 0,
                "status": status,
                "statusMessage": "Checking",
                "startedAt": 1_798_022_292,
                "completedAt": 1_798_022_293,
                "durationMs": 16,
                "entries": entries,
            },
        })
    }

    fn turned_away(call: &str, entries: &Value) -> Value {
        let id = format!("pre-tool-use:0:/etc/codex/requirements.toml:{call}");
        hook("preToolUse", "blocked", &id, entries)
    }

    fn call_of(row: &Row) -> &ToolCall {
        match &row.body {
            ItemBody::Tool(call) => call,
            other => panic!("no call: {other:?}"),
        }
    }

    #[test]
    fn a_command_turned_away_is_a_stopped_one_that_says_why() {
        let why = "cargo build\nBuilds run on the host.\nUse host_run instead.";
        let row = blocked_row(&turned_away(
            "exec-f11d734d-0000-4000-8000-000000000001",
            &json!([{ "kind": "feedback", "text": why }]),
        ))
        .unwrap();
        assert_eq!(row.id, "exec-f11d734d-0000-4000-8000-000000000001");
        assert_eq!(row.at, Timestamp::from_second(1_798_022_292).ok());
        assert_eq!((&row.full, &row.reference), (&None, &None));
        let call = call_of(&row);
        assert_eq!((&call.call, &call.group), (&row.id, &row.id));
        assert_eq!(
            (call.name.as_str(), call.category, call.state),
            ("Bash", ToolCategory::Command, ToolState::Stopped)
        );
        assert_eq!(call.output.as_deref(), Some(why));
        assert_eq!(call.ended_at, Timestamp::from_second(1_798_022_293).ok());
        assert_eq!((&call.input, call.is_blocked), (&None, false));
        assert_eq!(call.target.as_deref(), Some("cargo build"));
        assert!(call.is_refused, "it never ran");
    }

    #[test]
    fn only_a_reason_of_ours_names_the_command() {
        let mut theirs = turned_away("c1", &json!([{ "kind": "feedback", "text": "Not here." }]));
        theirs["run"]["sourcePath"] = json!("/etc/codex/hooks.json");
        assert_eq!(call_of(&blocked_row(&theirs).unwrap()).target, None);
    }

    #[test]
    fn the_same_call_told_again_is_the_same_row() {
        let first = blocked_row(&turned_away("c1", &json!([]))).unwrap();
        assert_eq!(first.id, row_id("c1", TURN));
        let call = call_of(&first);
        assert_eq!((&call.output, &call.target), (&None, &None));
        let mut again = turned_away("c1", &json!([]));
        again["run"]["id"] = json!("pre-tool-use:1:/etc/codex/requirements.toml:c1");
        assert_eq!(blocked_row(&again).unwrap().id, first.id);
    }

    #[test]
    fn a_hook_that_broke_says_so_beside_its_words() {
        let entries = json!([
            { "kind": "error", "text": "hook exited with code 127" },
            { "kind": "context", "text": "for the model only" },
            { "kind": "feedback", "text": "PreToolUse hook failed. This hook is configured to block continuation on failure." },
        ]);
        let row = blocked_row(&turned_away("c1", &entries)).unwrap();
        assert_eq!(
            call_of(&row).output.as_deref(),
            Some(
                "hook exited with code 127\nPreToolUse hook failed. This hook is configured to block continuation on failure."
            )
        );
    }

    #[test]
    fn keeps_long_reasons_within_bounds() {
        let long = "字".repeat(MAX_TOOL_OUTPUT_BYTES);
        let entries = json!([{ "kind": "feedback", "text": long }]);
        let row = blocked_row(&turned_away("c1", &entries)).unwrap();
        let call = call_of(&row);
        assert!(call.output.as_ref().unwrap().len() <= MAX_TOOL_OUTPUT_BYTES);
        assert_eq!(call.output_total, u32::try_from(long.len()).ok());
        assert_eq!(row.full, Some(long));
    }

    #[test]
    fn any_other_hook_leaves_no_row() {
        let id = "pre-tool-use:0:/etc/codex/requirements.toml:c1";
        let nothing = json!([]);
        for other in [
            hook("preToolUse", "completed", id, &nothing),
            hook("preToolUse", "failed", id, &nothing),
            hook("postToolUse", "blocked", id, &nothing),
            hook(
                "userPromptSubmit",
                "blocked",
                "user-prompt-submit:0:/etc/codex/requirements.toml",
                &nothing,
            ),
            hook("preToolUse", "blocked", "pre-tool-use:0:", &nothing),
            hook("preToolUse", "blocked", "no parts", &nothing),
            json!({ "threadId": "th", "turnId": TURN }),
            json!({ "run": "text" }),
            Value::Null,
        ] {
            assert_eq!(blocked_row(&other), None, "{other}");
        }
    }
}
