//! A tool call as a row, whichever official item it is.

use cm_chat_proto::limits::{MAX_TOOL_OUTPUT_BYTES, bound_tool_input, head_and_tail, one_line};
use cm_chat_proto::{ItemBody, ToolCall, ToolState};
use serde_json::Value;

use super::{Official, Row};
use crate::codex::wire::{millis, text};
use crate::translate::{tool_category, tool_target};

/// The call of `tool` that `item` is, with nothing given back yet. One the person turned down never
/// began.
pub(super) fn begun(item: &Official<'_>, tool: &str, input: &Value, state: ToolState) -> ToolCall {
    let name = one_line(tool);
    ToolCall {
        call: item.id.clone(),
        category: tool_category(&name),
        name,
        group: item.id.clone(),
        target: tool_target(input)
            .map(|target| one_line(&target.short))
            .filter(|target| !target.is_empty()),
        state,
        is_blocked: false,
        is_refused: text(item.item, "status") == Some("declined"),
        file_change: None,
        input: Some(bound_tool_input(input)),
        output: None,
        output_total: None,
        detail: None,
        ended_at: item.ended().filter(|_| state != ToolState::Running),
        crew: None,
    }
}

/// The row of `call`. `output` is what it gave back, nothing at all of one that never came to an
/// end of its own; `whole` is its length before the relay cut it.
pub(super) fn row(
    item: &Official<'_>,
    mut call: ToolCall,
    output: Option<&str>,
    whole: Option<u64>,
) -> Row {
    let mut full = None;
    if let Some(output) = output {
        let shown = head_and_tail(output, MAX_TOOL_OUTPUT_BYTES);
        full = shown.total.map(|_| output.to_owned());
        call.output_total = whole.map(saturate).or(shown.total);
        call.output = Some(shown.text);
    }
    Row {
        full,
        ..item.row(ItemBody::Tool(Box::new(call)))
    }
}

/// `output` of a call that came to an end of its own: viewers tell by it that it did.
pub(super) fn ended(state: ToolState, output: &str) -> Option<&str> {
    matches!(state, ToolState::Done | ToolState::Error).then_some(output)
}

/// How a call stands. None but commands outlives its turn: what was still open then came to
/// nothing.
pub(super) fn state_of(item: &Official<'_>) -> ToolState {
    match text(item.item, "status") {
        Some("completed") => ToolState::Done,
        Some("failed" | "error") => ToolState::Error,
        Some("declined" | "interrupted" | "cancelled") => ToolState::Stopped,
        _ if item.ended().is_some() => ToolState::Done,
        _ if !item.place.is_over => ToolState::Running,
        // Old records have no times.
        None if millis(item.item, "startedAtMs").is_none() => ToolState::Done,
        _ => ToolState::Stopped,
    }
}

pub(super) fn saturate(count: u64) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::ToolCategory;
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;
    use crate::codex::rows::tests::{OVER, RUNS, TURN, call, item, only, open, time};

    /// What a call shows that is of a kind nobody knows, which stands by the rules of them all.
    fn odd(fields: Value) -> Value {
        item("oddCall", "call_0000000000000001", fields)
    }

    #[test]
    fn a_call_stands_as_the_server_says() {
        for (status, state) in [
            ("completed", ToolState::Done),
            ("failed", ToolState::Error),
            ("declined", ToolState::Stopped),
            ("interrupted", ToolState::Stopped),
            ("a word of later on", ToolState::Done),
        ] {
            let given = odd(json!({ "status": status }));
            for place in [RUNS, OVER] {
                let row = only(&given, place);
                assert_eq!(call(&row).state, state, "{status}");
                assert_eq!(call(&row).is_refused, status == "declined", "{status}");
                assert_eq!(call(&row).ended_at, Some(time(11)), "{status}");
            }
        }
    }

    #[test]
    fn a_call_that_is_open_runs_until_its_turn_is_over() {
        for given in [
            open(odd(json!({ "status": "inProgress" }))),
            open(odd(json!({ "status": "a word of later on" }))),
            open(odd(json!({}))),
        ] {
            let runs = only(&given, RUNS);
            assert_eq!(call(&runs).state, ToolState::Running, "{given}");
            let over = only(&given, OVER);
            assert_eq!(call(&over).state, ToolState::Stopped, "{given}");
            for row in [&runs, &over] {
                assert_eq!((&call(row).output, call(row).ended_at), (&None, None));
            }
        }
    }

    #[test]
    fn an_old_record_without_times_is_of_a_call_that_ended() {
        let mut given = open(odd(json!({})));
        given["startedAtMs"] = Value::Null;
        let row = only(&given, OVER);
        assert_eq!((call(&row).state, row.at), (ToolState::Done, None));
        assert_eq!(call(&row).output.as_deref(), Some(""));
    }

    #[test]
    fn a_call_is_known_by_its_row() {
        let row = only(
            &item("oddCall", "c1", json!({ "path": "/home/lab/a.txt" })),
            RUNS,
        );
        let id = format!("c1@{TURN}");
        let drawn = call(&row);
        assert_eq!((&row.id, &drawn.call, &drawn.group), (&id, &id, &id));
        assert_eq!(drawn.target.as_deref(), Some("a.txt"));
        assert_eq!(drawn.category, ToolCategory::Other);
        assert_eq!((row.at, &row.reference), (Some(time(0)), &None));
    }
}
