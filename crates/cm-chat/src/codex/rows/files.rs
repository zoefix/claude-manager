//! `fileChange`: a row for each file, as Claude's `Write` and `Edit` show theirs.

use cm_chat_proto::limits::{MAX_TOOL_STRING_BYTES, bound_tool_input};
use cm_chat_proto::{FileChange, ToolDetail, ToolState};
use serde_json::{Map, Value};

use super::call::{self, state_of};
use super::{Official, Row};
use crate::codex::patch::{self, FilePatch, PatchKind};
use crate::codex::wire::{cut_total, list};

pub(super) fn rows(item: &Official<'_>) -> Vec<Row> {
    let state = state_of(item);
    let changes = list(item.item, "changes").iter().enumerate();
    let patches = changes.filter_map(|(index, change)| {
        patch::read(
            change,
            cut_total(item.item, &format!("/changes/{index}/diff")),
        )
    });
    let row_of = |(place, patch): (usize, FilePatch)| {
        let id = match place {
            0 => item.id.clone(),
            place => format!("{}#{place}", item.id),
        };
        row(&Official { id, ..*item }, patch, state)
    };
    patches.enumerate().map(row_of).collect()
}

/// The row of one file, under the name it has now.
fn row(item: &Official<'_>, patch: FilePatch, state: ToolState) -> Row {
    let is_new = patch.kind == PatchKind::Added;
    let tool = if is_new { "Write" } else { "Edit" };
    let mut call = call::begun(item, tool, &input_of(&patch), state);
    // Only a change that was made counts among what a turn changed.
    if state == ToolState::Done {
        let path = patch.moved_to.unwrap_or(patch.path);
        call.file_change = Some(FileChange {
            path: path.clone(),
            added: patch.added,
            removed: patch.removed,
            is_created: is_new,
        });
        call.detail = Some(ToolDetail::Patch {
            path,
            hunks: patch.hunks,
            is_new_file: is_new,
            cut_lines: patch.cut_lines,
        });
    }
    call::row(item, call, call::ended(state, ""), None)
}

/// What Claude's call would have been given: viewers draw the change from it until it is made,
/// and again once the detail of an old one is let go. Of a new file that is long it holds the
/// start, as Claude's does.
fn input_of(patch: &FilePatch) -> Value {
    let path = patch.moved_to.as_ref().unwrap_or(&patch.path);
    let mut input = Map::from_iter([("file_path".to_owned(), Value::from(path.as_str()))]);
    if patch.moved_to.is_some() {
        input.insert("moved_from".to_owned(), Value::from(patch.path.as_str()));
    }
    let edits = patch.edits();
    let changes = match patch.kind {
        PatchKind::Added => edits
            .into_iter()
            .next()
            .map(|(_, content)| vec![("content", content)]),
        PatchKind::Deleted | PatchKind::Updated => {
            whole_edits(edits).map(|(old, new)| vec![("old_string", old), ("new_string", new)])
        }
    };
    let mut whole = input.clone();
    whole.extend(
        changes
            .into_iter()
            .flatten()
            .map(|(key, text)| (key.to_owned(), Value::from(text))),
    );
    let whole = Value::Object(whole);
    if bound_tool_input(&whole).get("file_path").is_some() {
        whole
    } else {
        Value::Object(input)
    }
}

/// As many of the first `edits` as fit, one behind the other: a part of one would read as another
/// change.
fn whole_edits(edits: Vec<(String, String)>) -> Option<(String, String)> {
    edits
        .into_iter()
        .scan((0_usize, 0_usize), |(old_len, new_len), (old, new)| {
            *old_len += old.len();
            *new_len += new.len();
            let fits = (*old_len).max(*new_len) <= MAX_TOOL_STRING_BYTES;
            fits.then_some((old, new))
        })
        .reduce(|(all_old, all_new), (old, new)| (all_old + &old, all_new + &new))
        .filter(|(old, new)| old != new)
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::{PatchHunk, ToolCall, ToolCategory};
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;
    use crate::codex::rows::rows_of;
    use crate::codex::rows::tests::{OVER, RUNS, TURN, call, item, open, time, with};

    const PATH: &str = "/home/lab/work/f.txt";

    fn added(path: &str, content: &str) -> Value {
        json!({ "path": path, "kind": { "type": "add" }, "diff": content })
    }

    fn updated(path: &str, diff: &str) -> Value {
        json!({ "path": path, "kind": { "type": "update", "move_path": null }, "diff": diff })
    }

    fn changed(status: &str, changes: Value) -> Value {
        item(
            "fileChange",
            "f2",
            json!({ "changes": changes, "status": status }),
        )
    }

    /// The rows, the same whether their turn goes on or is over.
    fn drawn(given: &Value) -> Vec<Row> {
        let rows = rows_of(given, RUNS);
        assert_eq!(rows, rows_of(given, OVER), "{given}");
        rows
    }

    fn only(given: &Value) -> ToolCall {
        let rows = drawn(given);
        assert_eq!(rows.len(), 1, "{rows:?}");
        call(&rows[0]).clone()
    }

    #[test]
    fn a_change_shows_as_claudes_edit() {
        let call = only(&changed(
            "completed",
            json!([updated(PATH, "@@ -1 +1 @@\n-one\n+two\n")]),
        ));
        assert_eq!(
            (call.name.as_str(), call.category),
            ("Edit", ToolCategory::Edit)
        );
        assert_eq!(call.target.as_deref(), Some("f.txt"));
        assert_eq!(
            call.input,
            Some(json!({ "file_path": PATH, "old_string": "one\n", "new_string": "two\n" }))
        );
        assert_eq!(
            (call.state, call.ended_at),
            (ToolState::Done, Some(time(11)))
        );
        assert_eq!(call.output.as_deref(), Some(""));
        let made = FileChange {
            path: PATH.to_owned(),
            added: 1,
            removed: 1,
            is_created: false,
        };
        assert_eq!(call.file_change, Some(made));
        let hunk = PatchHunk {
            old_start: 1,
            old_lines: 1,
            new_start: 1,
            new_lines: 1,
            lines: vec!["-one".to_owned(), "+two".to_owned()],
        };
        assert_eq!(
            call.detail,
            Some(ToolDetail::Patch {
                path: PATH.to_owned(),
                hunks: vec![hunk],
                is_new_file: false,
                cut_lines: 0,
            })
        );
    }

    #[test]
    fn a_new_file_shows_as_claudes_write() {
        let call = only(&changed("completed", json!([added(PATH, "one\n")])));
        assert_eq!(
            (call.name.as_str(), call.category),
            ("Write", ToolCategory::Create)
        );
        assert_eq!(
            call.input,
            Some(json!({ "file_path": PATH, "content": "one\n" }))
        );
        let made = FileChange {
            path: PATH.to_owned(),
            added: 1,
            removed: 0,
            is_created: true,
        };
        assert_eq!(call.file_change, Some(made));
        assert!(matches!(
            call.detail,
            Some(ToolDetail::Patch {
                is_new_file: true,
                ..
            })
        ));
    }

    #[test]
    fn every_file_of_a_change_has_a_row() {
        let gone = json!({
            "path": "/home/lab/work/c.txt", "kind": { "type": "delete" }, "diff": "first\nsecond\n",
        });
        let changes = json!([
            added("/home/lab/work/b.txt", "one\n\nthree\n"),
            { "path": null, "kind": { "type": "add" }, "diff": "lost" },
            updated(PATH, "@@ -1 +1 @@\n-one\n+two\n"),
            gone,
        ]);
        let rows = drawn(&changed("completed", changes));
        let id = format!("f2@{TURN}");
        let ids: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, [id.clone(), format!("{id}#1"), format!("{id}#2")]);
        let calls: Vec<&ToolCall> = rows.iter().map(call).collect();
        assert!(calls.iter().zip(&ids).all(|(call, id)| call.call == **id));
        let names: Vec<&str> = calls.iter().map(|call| call.name.as_str()).collect();
        assert_eq!(names, ["Write", "Edit", "Edit"]);
        let sums: Vec<(u32, u32)> = calls
            .iter()
            .filter_map(|call| call.file_change.as_ref())
            .map(|change| (change.added, change.removed))
            .collect();
        assert_eq!(sums, [(3, 0), (1, 1), (0, 2)]);
    }

    #[test]
    fn a_change_that_was_not_made_changed_no_file() {
        let changes = json!([updated(PATH, "@@ -1 +1 @@\n-one\n+two\n")]);
        for (status, state, output) in [
            ("declined", ToolState::Stopped, None),
            ("failed", ToolState::Error, Some("")),
        ] {
            let call = only(&changed(status, changes.clone()));
            assert_eq!((call.state, call.output.as_deref()), (state, output));
            assert_eq!((&call.file_change, &call.detail), (&None, &None));
            // What was asked for is still there to see.
            assert_eq!(
                call.input
                    .as_ref()
                    .and_then(|input| input["new_string"].as_str()),
                Some("two\n")
            );
        }
        let asked = open(changed("inProgress", changes));
        for (place, state) in [(RUNS, ToolState::Running), (OVER, ToolState::Stopped)] {
            let rows = rows_of(&asked, place);
            let call = call(&rows[0]);
            assert_eq!(
                (call.state, &call.output, call.ended_at),
                (state, &None, None)
            );
            assert_eq!((&call.file_change, &call.detail), (&None, &None));
        }
    }

    #[test]
    fn a_file_that_moved_is_shown_where_it_is_now() {
        let to = "/home/lab/work/sub dir/new name.txt";
        let from = "/home/lab/work/old name.txt";
        let moved = json!({ "type": "update", "move_path": to });
        let only_moved = json!([{
            "path": from, "kind": moved, "diff": format!("\n\nMoved to: {to}"),
        }]);
        let call = only(&changed("completed", only_moved));
        assert_eq!(
            call.input,
            Some(json!({ "file_path": to, "moved_from": from }))
        );
        assert_eq!(call.target.as_deref(), Some("new name.txt"));
        let made = call.file_change.expect("a change");
        assert_eq!((made.path.as_str(), made.added, made.removed), (to, 0, 0));
    }

    #[test]
    fn what_a_call_was_given_holds_whole_hunks_only() {
        let hunk = |at: usize| {
            let line = "x".repeat(MAX_TOOL_STRING_BYTES / 3);
            format!("@@ -{at} +{at} @@\n-{at} old\n+{at} {line}\n")
        };
        let diff: String = (1..=4).map(hunk).collect();
        let call = only(&changed("completed", json!([updated(PATH, &diff)])));
        let input = call.input.expect("an input");
        assert_eq!(input["old_string"], json!("1 old\n2 old\n"));
        let new = input["new_string"].as_str().expect("the new lines");
        assert_eq!((new.lines().count(), new.ends_with("x\n")), (2, true));
        assert_eq!(call.file_change.map(|made| made.added), Some(4));
    }

    #[test]
    fn a_call_keeps_its_file_where_the_change_does_not_fit() {
        // In JSON every quote takes two bytes.
        let content = "\"".repeat(MAX_TOOL_STRING_BYTES);
        let gone =
            json!({ "path": PATH, "kind": { "type": "delete" }, "diff": "gone\n".repeat(9000) });
        for change in [added(PATH, &content), gone] {
            let call = only(&changed("completed", json!([change])));
            assert_eq!(call.input, Some(json!({ "file_path": PATH })));
            assert!(call.detail.is_some());
        }
    }

    #[test]
    fn a_change_the_relay_cut_says_that_there_is_more() {
        let mut given = changed(
            "completed",
            json!([added("/home/lab/work/a.txt", ""), added(PATH, "one\ntwo\n")]),
        );
        given["_cut"] = json!([{ "at": "/changes/1/diff", "total": 3_000_000 }]);
        let cut: Vec<u32> = drawn(&given)
            .iter()
            .filter_map(|row| match &call(row).detail {
                Some(ToolDetail::Patch { cut_lines, .. }) => Some(*cut_lines),
                _ => None,
            })
            .collect();
        assert_eq!(cut, [0, 1]);
    }

    #[test]
    fn a_change_of_nothing_has_no_row() {
        for given in [
            changed("completed", json!([])),
            changed("completed", json!(null)),
            changed("inProgress", json!([null, 3, "x", {}, { "path": "" }])),
            with(
                changed("completed", json!([])),
                json!({ "changes": { "path": PATH } }),
            ),
        ] {
            assert_eq!(rows_of(&given, RUNS), [], "{given}");
        }
    }
}
