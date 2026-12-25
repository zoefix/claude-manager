//! `commandExecution`: a command, as Claude's `Bash` shows one.

use cm_chat_proto::limits::cut_chars;
use cm_chat_proto::{ToolDetail, ToolState};
use serde_json::{Value, json};

use super::call::{self, saturate};
use super::{Official, Row};
use crate::codex::shell;
use crate::codex::wire::{cut_total, text};

/// What the detail holds of an output, its start, as the bridge's plugin bounds Claude's.
pub(crate) const MAX_STDOUT_CHARS: usize = 65_536;
/// How a command ends that was stopped: with no code of its own, or with that of a signal.
const STOPPED: [i64; 3] = [-1, 137, 143];

pub(super) fn row(item: &Official<'_>) -> Row {
    let input = json!({ "command": shell::plain(item.text("command")) });
    let exit = item.item.get("exitCode").and_then(Value::as_i64);
    let (state, has_ended) = standing(item, exit);
    let mut call = call::begun(item, "Bash", &input, state);
    let output = item.text("aggregatedOutput");
    let whole = cut_total(item.item, "/aggregatedOutput");
    let told = match (state, exit) {
        // In the words Claude's `Bash` has for it.
        (ToolState::Error, Some(code)) if code > 0 => {
            format!("Exit code {code}\n{output}").trim_end().to_owned()
        }
        _ => output.to_owned(),
    };
    if has_ended && state == ToolState::Done {
        call.detail = Some(detail_of(output, whole));
    }
    call::row(item, call, has_ended.then_some(told.as_str()), whole)
}

/// How a command stands, and whether it came to an end after it ran.
fn standing(item: &Official<'_>, exit: Option<i64>) -> (ToolState, bool) {
    match text(item.item, "status") {
        // It goes on without its turn, as one that Claude puts in the background.
        Some("inProgress") if item.place.is_over => (ToolState::Done, false),
        Some("inProgress") => (ToolState::Running, false),
        Some("declined") => (ToolState::Stopped, false),
        Some("failed") if was_stopped(item, exit) => (ToolState::Stopped, true),
        Some("failed") => (ToolState::Error, true),
        _ if exit.is_some_and(|code| code != 0) => (ToolState::Error, true),
        _ => (ToolState::Done, true),
    }
}

/// A command the server could not even start ends as one it gave up on, but had no process and
/// says what went wrong. What a person has the server run never has one.
fn was_stopped(item: &Official<'_>, exit: Option<i64>) -> bool {
    let never_began = exit == Some(-1)
        && text(item.item, "processId").is_none()
        && item.text("source") != "userShell"
        && !item.text("aggregatedOutput").is_empty();
    exit.is_some_and(|code| STOPPED.contains(&code)) && !never_began
}

fn detail_of(output: &str, whole: Option<u64>) -> ToolDetail {
    let stdout = cut_chars(output, MAX_STDOUT_CHARS);
    let count = |text: &str| text.chars().count() as u64;
    let whole = whole.unwrap_or_else(|| count(output));
    ToolDetail::Bash {
        stdout: stdout.to_owned(),
        stderr: String::new(),
        is_interrupted: false,
        note: String::new(),
        cut_chars: saturate(whole.saturating_sub(count(stdout))),
    }
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::limits::MAX_TOOL_OUTPUT_BYTES;
    use cm_chat_proto::{ToolCall, ToolCategory};
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::codex::rows::tests::{OVER, RUNS, TURN, call, item, only, open, time, with};

    fn command(fields: Value) -> Value {
        let script = "for i in 1 2 3; do echo line $i; done";
        let common = json!({
            "pluginId": null,
            "scriptPath": null,
            "command": format!("/bin/bash -lc '{script}'"),
            "cwd": "/home/lab/work",
            "processId": "25234",
            "source": "unifiedExecStartup",
            "status": "completed",
            "commandActions": [{ "type": "unknown", "command": script }],
            "aggregatedOutput": "line 1\nline 2\nline 3\n",
            "exitCode": 0,
            "durationMs": 760,
        });
        item("commandExecution", "c1", with(common, fields))
    }

    fn ended(status: &str, exit: Value, output: Value) -> Value {
        command(json!({ "status": status, "exitCode": exit, "aggregatedOutput": output }))
    }

    /// The call as it is shown, the same whether its turn goes on or is over.
    fn drawn(given: &Value) -> ToolCall {
        let row = only(given, RUNS);
        assert_eq!(row, only(given, OVER), "{given}");
        call(&row).clone()
    }

    fn stdout_of(call: &ToolCall) -> Option<(&str, u32)> {
        match call.detail.as_ref()? {
            ToolDetail::Bash {
                stdout, cut_chars, ..
            } => Some((stdout.as_str(), *cut_chars)),
            _ => None,
        }
    }

    #[test]
    fn a_command_shows_what_the_model_asked_for_and_what_came_of_it() {
        let row = only(&command(json!({})), RUNS);
        assert_eq!((row.at, &row.full), (Some(time(0)), &None));
        let call = call(&row);
        assert_eq!(
            (call.name.as_str(), call.category),
            ("Bash", ToolCategory::Command)
        );
        let script = "for i in 1 2 3; do echo line $i; done";
        assert_eq!(call.input, Some(json!({ "command": script })));
        assert_eq!(call.target.as_deref(), Some(script));
        assert_eq!(
            (call.state, call.ended_at),
            (ToolState::Done, Some(time(11)))
        );
        assert_eq!(call.output.as_deref(), Some("line 1\nline 2\nline 3\n"));
        assert_eq!(stdout_of(call), Some(("line 1\nline 2\nline 3\n", 0)));
    }

    #[test]
    fn a_command_without_output_still_says_that_it_ended() {
        let call = drawn(&ended("completed", json!(0), Value::Null));
        assert_eq!(
            (call.state, call.output.as_deref()),
            (ToolState::Done, Some(""))
        );
        assert_eq!(stdout_of(&call), Some(("", 0)));
    }

    #[test]
    fn a_command_that_failed_says_its_code_as_claudes_does() {
        for (exit, output, shown) in [
            (
                json!(1),
                json!("Command denied by sandbox"),
                "Exit code 1\nCommand denied by sandbox",
            ),
            (json!(128), Value::Null, "Exit code 128"),
            (json!(-2), json!("odd\n"), "odd\n"),
            (Value::Null, json!("lost"), "lost"),
        ] {
            let call = drawn(&ended("failed", exit, output));
            assert_eq!(
                (call.state, call.output.as_deref()),
                (ToolState::Error, Some(shown))
            );
            assert_eq!(call.detail, None);
        }
        let call = drawn(&ended("completed", json!(2), json!("two\n")));
        assert_eq!(
            (call.state, call.output.as_deref()),
            (ToolState::Error, Some("Exit code 2\ntwo"))
        );
    }

    #[test]
    fn a_command_that_was_stopped_is_no_failure() {
        for (exit, output, shown) in [
            (-1, Value::Null, ""),
            (137, json!("ready\nlate\n"), "ready\nlate\n"),
            (143, Value::Null, ""),
        ] {
            let call = drawn(&ended("failed", json!(exit), output));
            assert_eq!(
                (call.state, call.output.as_deref()),
                (ToolState::Stopped, Some(shown))
            );
            assert_eq!((&call.detail, call.ended_at), (&None, Some(time(11))));
        }
    }

    #[test]
    fn a_command_that_never_began_is_a_failure() {
        let words = "Failed to create unified exec process: No such file or directory (os error 2)";
        let fields = json!({
            "status": "failed", "exitCode": -1, "processId": null, "aggregatedOutput": words,
        });
        let call = drawn(&command(fields.clone()));
        assert_eq!(
            (call.state, call.output.as_deref()),
            (ToolState::Error, Some(words))
        );
        let by_person = with(fields, json!({ "source": "userShell" }));
        assert_eq!(drawn(&command(by_person)).state, ToolState::Stopped);
    }

    #[test]
    fn a_command_nobody_let_run_was_stopped_and_gave_nothing_back() {
        let fields = json!({
            "processId": null, "source": "agent", "status": "declined",
            "aggregatedOutput": null, "exitCode": null, "durationMs": null,
        });
        let call = drawn(&command(fields));
        assert_eq!(
            (call.state, &call.output, &call.detail),
            (ToolState::Stopped, &None, &None)
        );
    }

    #[test]
    fn a_command_goes_on_without_its_turn() {
        let fields = json!({
            "status": "inProgress", "aggregatedOutput": null, "exitCode": null, "durationMs": null,
        });
        let given = open(command(fields));
        for (place, state) in [(RUNS, ToolState::Running), (OVER, ToolState::Done)] {
            let row = only(&given, place);
            assert_eq!(
                (row.id.as_str(), row.at),
                (&*format!("c1@{TURN}"), Some(time(0)))
            );
            let call = call(&row);
            assert_eq!((call.state, call.ended_at), (state, None));
            assert_eq!((&call.output, &call.detail), (&None, &None));
        }
    }

    #[test]
    fn a_long_output_keeps_its_start_and_its_end_and_is_whole_beside_the_item() {
        let output = format!("{}end\n", "字\n".repeat(MAX_STDOUT_CHARS));
        let row = only(&ended("completed", json!(0), json!(output)), RUNS);
        let call = call(&row);
        let shown = call.output.as_deref().expect("an output");
        assert!(shown.len() <= MAX_TOOL_OUTPUT_BYTES && shown.ends_with("end\n"));
        assert_eq!(call.output_total, Some(output.len() as u32));
        assert_eq!(row.full.as_deref(), Some(output.as_str()));
        let (stdout, cut) = stdout_of(call).expect("a detail");
        assert_eq!(stdout.chars().count(), MAX_STDOUT_CHARS);
        assert_eq!(cut as usize, MAX_STDOUT_CHARS + 4);

        let row = only(&ended("failed", json!(1), json!(output)), RUNS);
        assert_eq!(
            row.full,
            Some(format!("Exit code 1\n{}", output.trim_end()))
        );
    }

    #[test]
    fn what_the_relay_cut_is_counted_as_it_was() {
        let mut given = command(json!({ "aggregatedOutput": "x".repeat(196_608) }));
        given["_cut"] = json!([{ "at": "/aggregatedOutput", "total": 1_048_607 }]);
        let call = drawn(&given);
        assert_eq!(call.output_total, Some(1_048_607));
        let (stdout, cut) = stdout_of(&call).expect("a detail");
        assert_eq!((stdout.len(), cut), (MAX_STDOUT_CHARS, 1_048_607 - 65_536));
    }

    #[test]
    fn a_command_without_words_is_still_a_row() {
        let call = drawn(&command(
            json!({ "command": null, "exitCode": "0", "status": null }),
        ));
        assert_eq!(call.input, Some(json!({ "command": "" })));
        assert_eq!((call.state, &call.target), (ToolState::Done, &None));
    }
}
