//! `item/fileChange/requestApproval`: the request only names an item, and what would change is
//! there.

use cm_chat_proto::limits::one_line;
use serde_json::{Value, json};

use super::draft::{self, Draft};
use super::line::{self, Line, Place};
use super::{Approval, Kind, folder, who};
use crate::codex::asking::unbroken;
use crate::codex::patch::{self, FilePatch, PatchKind};
use crate::codex::wire;

/// The files a line names before it only counts them.
const NAMED_FILES: usize = 5;

/// One file the item would change.
struct Change<'a> {
    /// As the server wrote it.
    entry: &'a Value,
    /// None where this app cannot read it.
    patch: Option<FilePatch>,
}

pub(super) fn approval(params: &Value, item: Option<&Value>, agent: Option<&str>) -> Approval {
    let item = item.unwrap_or(&Value::Null);
    let changes = changes_of(item);
    let names: Vec<String> = changes
        .iter()
        .map(Change::name)
        .filter(|name| !name.is_empty())
        .collect();
    let subject = one_line(&listed(&names));
    let edits = |_| Line::new("codex_card_edits", format!("{}要改文件。", who(agent)));
    let unheard = || Line::new("codex_card_changes_unknown", "没有收到要改的内容。");
    let lines: Vec<Line> = agent
        .map(edits)
        .map(|line| line.by(agent))
        .into_iter()
        .chain(changes.is_empty().then(unheard))
        .chain(fate(&changes))
        .chain(opened_folder(params))
        .chain(draft::reason(params))
        .collect();
    let description = line::description(&lines);
    let all = Line::new("codex_card_files", subject.as_str())
        .with("files", first_of(&names))
        .with("count", names.len())
        .at(Place::Subject);
    let placed = (names.len() > 1).then_some(all).into_iter();
    let placed = placed.chain(changes.iter().filter_map(Change::becomes));
    let placed: Vec<Line> = placed.collect();
    let (tool, input) = drawn(&changes);
    let sections: Vec<String> = changes.iter().map(Change::section).collect();
    let detail = match sections.as_slice() {
        [] => String::new(),
        [only] => only.clone(),
        // The desktop takes the card's title from the first line.
        all => format!("{subject}\n\n{}", all.join("\n\n")),
    };
    let is_all_read = !changes.is_empty() && changes.iter().all(|change| change.patch.is_some());
    let draft = Draft {
        tool: tool.to_owned(),
        subject,
        input: draft::described(input, description.as_deref()),
        description,
        lines,
        placed,
        detail,
        whole: draft::cut_under(item, "/changes").or((!is_all_read).then_some(0)),
        options: Vec::new(),
    };
    draft.into_approval(true, Kind::Decision { rule: None })
}

fn changes_of(item: &Value) -> Vec<Change<'_>> {
    wire::list(item, "changes")
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let cut = draft::cut_under(item, &format!("/changes/{index}/diff"));
            Change {
                entry,
                patch: patch::read(entry, cut).filter(|patch| is_told(entry, patch)),
            }
        })
        .collect()
}

/// Whether `entry` says what becomes of the file. What it is read as for want of anything better,
/// an update that changes nothing, is not for a person to approve.
fn is_told(entry: &Value, patch: &FilePatch) -> bool {
    let kind = entry.get("kind").and_then(|kind| wire::text(kind, "type"));
    let is_bare =
        patch.kind == PatchKind::Updated && patch.text.is_empty() && patch.moved_to.is_none();
    matches!(kind, Some("add" | "delete" | "update"))
        && wire::text(entry, "diff").is_some()
        && !is_bare
}

impl Change<'_> {
    /// The file's name, without its folder.
    fn name(&self) -> String {
        let path = wire::text(self.entry, "path").unwrap_or_default();
        let name = path.rsplit('/').find(|part| !part.is_empty());
        unbroken(name.unwrap_or(path))
    }

    fn is(&self, kind: PatchKind) -> bool {
        self.patch.as_ref().is_some_and(|patch| patch.kind == kind)
    }

    /// Where from and where to, for a file that would move.
    fn moving(&self) -> Option<String> {
        let to = self.patch.as_ref()?.moved_to.as_deref()?;
        Some(format!("{} → {}", self.name(), unbroken(to)))
    }

    /// The change as text: the path, what becomes of the file, and the lines.
    fn section(&self) -> String {
        let Some(patch) = &self.patch else {
            return self.entry.to_string();
        };
        let head = match self.becomes() {
            Some(line) => line.text,
            None => unbroken(&patch.path),
        };
        [head.as_str(), patch.text.trim_end_matches('\n')]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The path, and under it what becomes of the file, where that is more than an edit.
    fn becomes(&self) -> Option<Line> {
        let patch = self.patch.as_ref()?;
        // A line break in a name must not write lines of its own.
        let path = unbroken(&patch.path);
        let to = patch.moved_to.as_deref().map(unbroken).unwrap_or_default();
        let (code, becomes) = match (patch.kind, to.as_str()) {
            (PatchKind::Added, _) => ("codex_card_file_added", "（新文件）".to_owned()),
            (PatchKind::Deleted, _) => ("codex_card_file_deleted", "（删除这个文件）".to_owned()),
            (PatchKind::Updated, "") => return None,
            (PatchKind::Updated, to) => ("codex_card_file_moved", format!("（移到 {to}）")),
        };
        let shown = [path.as_str(), &becomes];
        let shown: Vec<&str> = shown.into_iter().filter(|part| !part.is_empty()).collect();
        let line = Line::new(code, shown.join("\n"));
        Some(line.with("path", path).with("to", to).at(Place::Detail))
    }
}

fn first_of(names: &[String]) -> &[String] {
    &names[..names.len().min(NAMED_FILES)]
}

fn listed(names: &[String]) -> String {
    let named = first_of(names).join("、");
    if names.len() > NAMED_FILES {
        format!("{named} 等 {} 个文件", names.len())
    } else {
        named
    }
}

/// The files that would be gone from where they are, which a drawn change does not tell.
fn fate(changes: &[Change<'_>]) -> impl Iterator<Item = Line> {
    let deleted: Vec<String> = changes
        .iter()
        .filter(|change| change.is(PatchKind::Deleted))
        .map(Change::name)
        .collect();
    let moved: Vec<String> = changes.iter().filter_map(Change::moving).collect();
    let line = |code, names: &[String], text: String| {
        let line = Line::new(code, text).with("files", first_of(names));
        (!names.is_empty()).then(|| line.with("count", names.len()))
    };
    let lines = [
        line(
            "codex_card_deletes",
            &deleted,
            format!("会删除 {}。", listed(&deleted)),
        ),
        line(
            "codex_card_moves",
            &moved,
            format!("会移动或改名：{}。", listed(&moved)),
        ),
    ];
    lines.into_iter().flatten()
}

fn opened_folder(params: &Value) -> Option<Line> {
    let folder = wire::text(params, "grantRoot").filter(|root| !root.is_empty())?;
    let folder = unbroken(&folder::as_here(folder));
    let text = format!("允许之后，它在这次对话里还能直接改「{folder}」里的任何文件。");
    Some(Line::new("codex_card_opens_folder", text).with("folder", folder))
}

/// The tool whose change the desktop draws, and what it draws it from; null where only text says
/// it all.
fn drawn(changes: &[Change<'_>]) -> (&'static str, Value) {
    let is_new = !changes.is_empty() && changes.iter().all(|change| change.is(PatchKind::Added));
    let tool = if is_new { "Write" } else { "Edit" };
    let [
        Change {
            patch: Some(patch), ..
        },
    ] = changes
    else {
        return (tool, Value::Null);
    };
    let file = &patch.path;
    match patch.edits().as_slice() {
        [] => (tool, Value::Null),
        [(_, content)] if is_new => (tool, json!({ "file_path": file, "content": content })),
        [(old, new)] => {
            let input = json!({ "file_path": file, "old_string": old, "new_string": new });
            (tool, input)
        }
        edits => {
            let edits: Vec<Value> = edits
                .iter()
                .map(|(old, new)| json!({ "old_string": old, "new_string": new }))
                .collect();
            ("MultiEdit", json!({ "file_path": file, "edits": edits }))
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::codex::approval::tests::{card, codes, told};

    const METHOD: &str = "item/fileChange/requestApproval";

    fn asks() -> Value {
        json!({
            "threadId": "thread",
            "turnId": "turn",
            "itemId": "f1",
            "startedAtMs": 1_798_021_720_057_i64,
            "reason": null,
            "grantRoot": null,
        })
    }

    fn item(changes: &[Value]) -> Value {
        json!({
            "type": "fileChange",
            "id": "f1",
            "changes": changes,
            "status": "inProgress",
            "startedAtMs": 1_798_021_720_050_i64,
            "completedAtMs": null,
        })
    }

    fn change(name: &str, kind: Value, diff: &str) -> Value {
        json!({ "path": format!("/home/lab/work/{name}"), "kind": kind, "diff": diff })
    }

    fn added(name: &str) -> Value {
        change(name, json!({ "type": "add" }), "one\n")
    }

    fn deleted(name: &str) -> Value {
        change(name, json!({ "type": "delete" }), "bye\n")
    }

    fn updated(name: &str, diff: &str) -> Value {
        change(name, json!({ "type": "update", "move_path": null }), diff)
    }

    fn moved(name: &str, to: &str) -> Value {
        let to = format!("/home/lab/work/{to}");
        let diff = format!("@@ -1,2 +1,2 @@\n-one\n+ONE\n two\n\n\nMoved to: {to}");
        change(name, json!({ "type": "update", "move_path": to }), &diff)
    }

    fn card_of(changes: &[Value]) -> Approval {
        card(METHOD, &asks(), Some(&item(changes)), None)
    }

    #[test]
    fn a_new_file_is_drawn_as_written() {
        let approval = card_of(&[added("f.txt")]);
        let told = told(&approval);
        assert_eq!((told.tool, told.subject), ("Write", "f.txt"));
        assert!(
            told.detail
                .starts_with("/home/lab/work/f.txt\n（新文件）\n")
        );
        assert_eq!(told.total, None);
        assert_eq!(told.options, []);
        assert_eq!(
            approval.input,
            json!({ "file_path": "/home/lab/work/f.txt", "content": "one\n" })
        );
        assert!(approval.can_remember);
        assert!(approval.ask.is_answerable_away());
    }

    #[test]
    fn a_change_in_one_place_is_drawn_as_an_edit() {
        let approval = card_of(&[updated("f.txt", "@@ -1 +1 @@\n-one\n+two\n")]);
        let told = told(&approval);
        assert_eq!((told.tool, told.subject), ("Edit", "f.txt"));
        assert!(told.detail.starts_with("/home/lab/work/f.txt\n"));
        for line in ["\n-one", "\n+two"] {
            assert!(told.detail.contains(line), "{line:?}");
        }
        let text = |key: &str| approval.input[key].as_str().map(str::trim_end);
        assert_eq!(text("file_path"), Some("/home/lab/work/f.txt"));
        assert_eq!(text("old_string"), Some("one"));
        assert_eq!(text("new_string"), Some("two"));
    }

    #[test]
    fn a_change_in_several_places_is_drawn_place_by_place() {
        let diff = "@@ -2,3 +2,3 @@\n line 2\n-line 3\n+LINE 3\n line 4\n\
                    @@ -27,3 +27,4 @@\n line 27\n-line 28\n+LINE 28\n+more\n line 29\n";
        let approval = card_of(&[updated("f.txt", diff)]);
        assert_eq!(told(&approval).tool, "MultiEdit");
        let edits = approval.input["edits"].as_array().expect("the edits");
        assert_eq!(edits.len(), 2);
        let old = edits[1]["old_string"].as_str().map(str::trim_end);
        let new = edits[1]["new_string"].as_str().map(str::trim_end);
        assert_eq!(old, Some("line 27\nline 28\nline 29"));
        assert_eq!(new, Some("line 27\nLINE 28\nmore\nline 29"));
    }

    #[test]
    fn a_file_that_would_be_deleted_is_said_to_be() {
        let approval = card_of(&[deleted("gone.txt")]);
        let told = told(&approval);
        assert_eq!((told.tool, told.subject), ("Edit", "gone.txt"));
        assert_eq!(told.description, "会删除 gone.txt。");
        assert!(told.detail.contains("（删除这个文件）"));
        assert_eq!(
            approval.input,
            json!({
                "file_path": "/home/lab/work/gone.txt",
                "old_string": "bye\n",
                "new_string": "",
                "description": "会删除 gone.txt。",
            })
        );
    }

    #[test]
    fn a_file_that_would_move_is_said_to_go_where_it_goes() {
        let approval = card_of(&[moved("old.txt", "src/new.txt")]);
        let words = "会移动或改名：old.txt → /home/lab/work/src/new.txt。";
        assert_eq!(told(&approval).description, words);
        assert!(
            told(&approval)
                .detail
                .contains("（移到 /home/lab/work/src/new.txt）")
        );
        assert_eq!(approval.input["description"], words);
    }

    #[test]
    fn a_path_never_takes_more_than_its_own_line() {
        let approval = card_of(&[deleted("a\n（新文件）\nb.txt")]);
        let told = told(&approval);
        assert_eq!(told.subject, "a （新文件） b.txt");
        let start = "/home/lab/work/a （新文件） b.txt\n（删除这个文件）\n";
        assert!(told.detail.starts_with(start));
        let path = "/home/lab/work/a\n（新文件）\nb.txt";
        assert_eq!(approval.input["file_path"], path);
    }

    #[test]
    fn several_files_are_all_in_the_text() {
        let approval = card_of(&[
            updated("edit.txt", "@@ -1 +1 @@\n-one\n+two\n"),
            deleted("gone.txt"),
            added("new.txt"),
            moved("old.txt", "moved.txt"),
        ]);
        let told = told(&approval);
        assert_eq!(told.tool, "Edit");
        assert_eq!(told.subject, "edit.txt、gone.txt、new.txt、old.txt");
        assert_eq!(
            told.description,
            "会删除 gone.txt。\n会移动或改名：old.txt → /home/lab/work/moved.txt。"
        );
        assert!(told.detail.starts_with(&format!("{}\n\n", told.subject)));
        for part in [
            "\n\n/home/lab/work/edit.txt\n",
            "\n\n/home/lab/work/gone.txt\n（删除这个文件）\n",
            "\n\n/home/lab/work/new.txt\n（新文件）\n",
            "\n\n/home/lab/work/old.txt\n（移到 /home/lab/work/moved.txt）\n",
        ] {
            assert!(told.detail.contains(part), "{part:?}");
        }
        assert_eq!(told.total, None);
        assert_eq!(approval.input, Value::Null);
        let of = |name: &str| format!("/home/lab/work/{name}");
        let one = |name: &str| json!({ "files": [name], "count": 1 });
        assert_eq!(
            codes(&approval),
            [
                ("codex_card_deletes", one("gone.txt")),
                (
                    "codex_card_moves",
                    one("old.txt → /home/lab/work/moved.txt")
                ),
                (
                    "codex_card_files",
                    json!({
                        "files": ["edit.txt", "gone.txt", "new.txt", "old.txt"],
                        "count": 4,
                    })
                ),
                ("codex_card_file_deleted", json!({ "path": of("gone.txt") })),
                ("codex_card_file_added", json!({ "path": of("new.txt") })),
                (
                    "codex_card_file_moved",
                    json!({ "path": of("old.txt"), "to": of("moved.txt") })
                ),
            ]
            .map(|(code, values)| (code.to_owned(), values))
        );
    }

    #[test]
    fn a_change_to_very_many_files_still_says_what_matters_by_codes() {
        let many: Vec<Value> = (0..2000).map(|n| deleted(&format!("{n}.txt"))).collect();
        let codes = codes(&card_of(&many));
        assert_eq!(codes[0].0, "codex_card_deletes");
        assert_eq!(codes[0].1["count"], 2000);
        assert!((50..1000).contains(&codes.len()), "{}", codes.len());
    }

    #[test]
    fn several_files_that_are_all_new_are_written() {
        let approval = card_of(&[added("a.txt"), added("b.txt")]);
        let told = told(&approval);
        assert_eq!((told.tool, told.subject), ("Write", "a.txt、b.txt"));
        assert_eq!(told.description, "");
    }

    #[test]
    fn many_files_are_counted_after_the_first() {
        let many: Vec<Value> = (1..=7).map(|n| deleted(&format!("{n}.txt"))).collect();
        let approval = card_of(&many);
        let names = "1.txt、2.txt、3.txt、4.txt、5.txt 等 7 个文件";
        assert_eq!(told(&approval).subject, names);
        assert_eq!(told(&approval).description, format!("会删除 {names}。"));
        assert!(told(&approval).detail.contains("/home/lab/work/7.txt"));
        let files = json!(["1.txt", "2.txt", "3.txt", "4.txt", "5.txt"]);
        let named = json!({ "files": files, "count": 7 });
        let codes = codes(&approval);
        assert_eq!(codes[0], ("codex_card_deletes".to_owned(), named.clone()));
        assert_eq!(codes[1], ("codex_card_files".to_owned(), named));
        assert_eq!(codes.len(), 9, "and what becomes of each");
    }

    #[test]
    fn a_change_that_was_never_heard_of_is_for_the_desktop_only() {
        let mut params = asks();
        params["reason"] = json!("More room, please.");
        for item in [None, Some(item(&[])), Some(json!({ "changes": "odd" }))] {
            let approval = card(METHOD, &params, item.as_ref(), None);
            let told = told(&approval);
            assert_eq!((told.tool, told.subject), ("Edit", ""));
            assert!(told.description.contains("没有收到要改的内容。"));
            assert!(!told.description.contains("f1"), "nobody can read an id");
            assert!(told.description.contains("「More room, please.」"));
            assert!(!approval.ask.is_answerable_away());
            assert_eq!(approval.input, json!({ "truncated": told.description }));
        }
    }

    #[test]
    fn a_change_the_relay_cut_is_for_the_desktop_only() {
        for (at, total) in [("/changes/0/diff", 3_000_000), ("/changes", 900)] {
            let mut item = item(&[added("f.txt")]);
            item["_cut"] = json!([{ "at": at, "total": total }]);
            let approval = card(METHOD, &asks(), Some(&item), None);
            assert!(!approval.ask.is_answerable_away(), "{at}");
            assert!(approval.input["truncated"].is_string(), "{at}");
        }
    }

    #[test]
    fn a_change_nobody_can_read_is_shown_as_it_came_and_for_the_desktop_only() {
        let path = "/home/lab/work/odd.txt";
        for odd in [
            json!({ "path": 3, "kind": { "type": "add" }, "diff": "one\n" }),
            json!({ "path": path, "kind": "strange", "diff": "one\n" }),
            json!({ "path": path, "kind": { "type": "strange" }, "diff": "one\n" }),
            json!({ "path": path, "kind": { "type": "add" } }),
            json!({ "path": path, "kind": { "type": "update", "move_path": null }, "diff": "" }),
        ] {
            let approval = card_of(&[added("f.txt"), odd.clone()]);
            let told = told(&approval);
            assert!(told.detail.contains(&odd.to_string()), "{odd}");
            assert!(told.detail.contains("/home/lab/work/f.txt"), "{odd}");
            assert!(!approval.ask.is_answerable_away(), "{odd}");
        }
    }

    #[test]
    fn an_empty_file_and_a_mere_move_are_told_whole() {
        let empty = card_of(&[change("f.txt", json!({ "type": "add" }), "")]);
        assert_eq!(told(&empty).detail, "/home/lab/work/f.txt\n（新文件）");
        let written = json!({ "file_path": "/home/lab/work/f.txt", "content": "" });
        assert_eq!(empty.input, written);

        let to = "/home/lab/work/new.txt";
        let kind = json!({ "type": "update", "move_path": to });
        let moved = card_of(&[change("old.txt", kind, &format!("\n\nMoved to: {to}"))]);
        let words = format!("/home/lab/work/old.txt\n（移到 {to}）");
        assert_eq!(told(&moved).detail, words);
        assert_eq!(moved.input, Value::Null);

        assert!(empty.ask.is_answerable_away() && moved.ask.is_answerable_away());
    }

    #[test]
    fn a_folder_it_would_open_and_the_reason_are_said() {
        let mut params = asks();
        params["reason"] = json!("I need that folder.");
        params["grantRoot"] = json!("/home/lab/shared");
        let approval = card(METHOD, &params, Some(&item(&[added("f.txt")])), Some("Ada"));
        assert_eq!(
            told(&approval).description,
            "子代理「Ada」要改文件。\n\
             允许之后，它在这次对话里还能直接改「/home/lab/shared」里的任何文件。\n\
             Codex 说：「I need that folder.」"
        );
        assert_eq!(approval.input["description"], told(&approval).description);
        assert_eq!(
            codes(&approval),
            [
                ("codex_card_edits", json!({ "agent": "Ada" })),
                (
                    "codex_card_opens_folder",
                    json!({ "folder": "/home/lab/shared" })
                ),
                (
                    "codex_card_reason",
                    json!({ "reason": "I need that folder." })
                ),
                (
                    "codex_card_file_added",
                    json!({ "path": "/home/lab/work/f.txt" })
                ),
            ]
            .map(|(code, values)| (code.to_owned(), values))
        );
    }
}
