//! One file of an official `fileChange`: its unified text read into the hunks the contract has.

use cm_chat_proto::PatchHunk;
use cm_chat_proto::limits::cut_chars;
use serde_json::Value;

use super::wire;

/// What an item holds of a change, as the bridge's plugin bounds Claude's.
const MAX_HUNKS: usize = 40;
const MAX_LINES: usize = 2000;
const MAX_LINE_CHARS: usize = 1000;
const MAX_CHARS: usize = 200_000;
/// The server's own words below the change of a file that moves.
const MOVED: &str = "\n\nMoved to: ";
const NO_LAST_NEWLINE: &str = "\\ No newline at end of file\n";
/// Lines that name the file ahead of its first hunk, as git writes them.
const FILE_HEADS: [&str; 4] = ["--- ", "+++ ", "diff ", "index "];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PatchKind {
    Added,
    Deleted,
    Updated,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FilePatch {
    pub(crate) path: String,
    pub(crate) kind: PatchKind,
    /// Where an updated file went, when it was moved as well.
    pub(crate) moved_to: Option<String>,
    pub(crate) hunks: Vec<PatchHunk>,
    /// Lines added and removed, those `hunks` leaves out included.
    pub(crate) added: u32,
    pub(crate) removed: u32,
    /// Lines `hunks` leaves out to stay within what an item may hold.
    pub(crate) cut_lines: u32,
    /// The change as unified text, whole, for a card's detail; of one the relay cut, the start.
    pub(crate) text: String,
    /// The relay cut the text: what is here is not all of what is asked for.
    pub(crate) is_cut: bool,
}

/// One entry of `changes`: `{path, kind: {type: add | update | delete, move_path}, diff}`.
/// `cut_total` is the whole text's length when the relay cut it.
pub(crate) fn read(change: &Value, cut_total: Option<u64>) -> Option<FilePatch> {
    let path = wire::text(change, "path").filter(|path| !path.is_empty())?;
    let diff = wire::text(change, "diff").unwrap_or_default();
    let (kind, moved_to) = kind_of(change);
    let is_cut = cut_total.is_some();
    // Nobody can say where in the file the end of a cut text belongs: it is only counted.
    let (start, end) = if is_cut {
        broken_off(diff)
    } else {
        (diff.to_owned(), "")
    };
    let text = unified(&start, kind, moved_to);
    let end = unified(end, kind, moved_to);
    let (hunks, unplaced) = (hunks_of(&text), hunks_of(&end));
    let (kept, cut_lines) = bounded(&hunks);
    let count = |mark| count_of(&hunks, mark).saturating_add(count_of(&unplaced, mark));
    let unshown = [' ', '+', '-'].map(|mark| count_of(&unplaced, mark));
    let cut_lines = unshown.into_iter().fold(cut_lines, u32::saturating_add);
    Some(FilePatch {
        path: path.to_owned(),
        kind,
        moved_to: moved_to.map(str::to_owned),
        hunks: kept,
        added: count('+'),
        removed: count('-'),
        // How many lines the relay left out nobody knows, but there are more than these.
        cut_lines: cut_lines.max(u32::from(is_cut)),
        text,
        is_cut,
    })
}

/// What becomes of the file, and where it goes when that is somewhere else.
fn kind_of(change: &Value) -> (PatchKind, Option<&str>) {
    let kind = change.get("kind").unwrap_or(&Value::Null);
    match wire::text(kind, "type") {
        Some("add") => (PatchKind::Added, None),
        Some("delete") => (PatchKind::Deleted, None),
        _ => {
            let moved_to = wire::text(kind, "move_path").filter(|to| !to.is_empty());
            (PatchKind::Updated, moved_to)
        }
    }
}

/// What the relay kept of either end of a text it cut in its middle: twice as much of the start.
pub(super) fn kept_ends(text: &str) -> (&str, &str) {
    let start = text.chars().count() / 3 * 2;
    let end = text.char_indices().nth(start);
    text.split_at(end.map_or(text.len(), |(at, _)| at))
}

/// The start of a text the relay cut, with a mark where a line is not all there, and its end.
fn broken_off(text: &str) -> (String, &str) {
    let (start, end) = kept_ends(text);
    let mark = if start.ends_with('\n') { "" } else { "…\n" };
    (format!("{start}{mark}"), end)
}

impl FilePatch {
    /// What stood there and what comes in its place, hunk by hunk, as a card draws a change.
    /// A file that is new or goes is one such pair, whatever it holds.
    pub(crate) fn edits(&self) -> Vec<(String, String)> {
        let mut edits: Vec<_> = hunks_of(&self.text).iter().map(Hunk::sides).collect();
        if edits.is_empty() && self.kind != PatchKind::Updated {
            edits.push(Default::default());
        }
        edits
    }
}

/// `diff` as unified text. That of a file that is new or goes is what it holds, without any marks.
fn unified(diff: &str, kind: PatchKind, moved_to: Option<&str>) -> String {
    match kind {
        PatchKind::Added => whole_file(diff, '+'),
        PatchKind::Deleted => whole_file(diff, '-'),
        PatchKind::Updated => without_move(diff, moved_to).to_owned(),
    }
}

/// The lines of `content`, each with `mark` before it, as a change of the whole file.
fn whole_file(content: &str, mark: char) -> String {
    let lines = content.split_terminator('\n');
    let count = lines.clone().count();
    let mut text = match (count, mark) {
        (0, _) => String::new(),
        (_, '-') => format!("@@ -1,{count} +0,0 @@\n"),
        _ => format!("@@ -0,0 +1,{count} @@\n"),
    };
    for line in lines {
        text.push(mark);
        text.push_str(line);
        text.push('\n');
    }
    if count > 0 && !content.ends_with('\n') {
        text.push_str(NO_LAST_NEWLINE);
    }
    text
}

fn without_move<'a>(diff: &'a str, moved_to: Option<&str>) -> &'a str {
    moved_to
        .and_then(|to| diff.strip_suffix(to)?.strip_suffix(MOVED))
        .unwrap_or(diff)
}

/// A line of a change: ` `, `+`, `-`, or `\` before a remark about the line above it.
#[derive(Debug, Clone, Copy)]
struct Line<'a> {
    mark: char,
    text: &'a str,
}

impl<'a> Line<'a> {
    fn of(line: &'a str) -> Self {
        let mut rest = line.chars();
        match rest.next() {
            Some(mark @ (' ' | '+' | '-' | '\\')) => Self {
                mark,
                text: rest.as_str(),
            },
            // The space before an empty line is easily lost.
            _ => Self {
                mark: ' ',
                text: line,
            },
        }
    }

    fn is_remark(self) -> bool {
        self.mark == '\\'
    }

    fn is_old(self) -> bool {
        matches!(self.mark, ' ' | '-')
    }

    fn is_new(self) -> bool {
        matches!(self.mark, ' ' | '+')
    }

    /// As an item holds it.
    fn shown(self) -> String {
        format!("{}{}", self.mark, cut_chars(self.text, MAX_LINE_CHARS - 1))
    }
}

#[derive(Debug)]
struct Hunk<'a> {
    old_start: u32,
    new_start: u32,
    lines: Vec<Line<'a>>,
}

impl<'a> Hunk<'a> {
    fn count(&self, is_there: impl Fn(Line<'a>) -> bool) -> u32 {
        saturate(self.lines.iter().filter(|line| is_there(**line)).count())
    }

    /// Its text before the change and after it.
    fn sides(&self) -> (String, String) {
        let (mut old, mut new) = (String::new(), String::new());
        let mut above = None;
        for line in &self.lines {
            for (side, is_there) in [(&mut old, line.is_old()), (&mut new, line.is_new())] {
                if is_there {
                    side.push_str(line.text);
                    side.push('\n');
                }
            }
            if line.is_remark() {
                let has_old = above.is_some_and(Line::is_old);
                let has_new = above.is_some_and(Line::is_new);
                for (side, is_there) in [(&mut old, has_old), (&mut new, has_new)] {
                    if is_there && side.ends_with('\n') {
                        side.pop();
                    }
                }
            }
            above = Some(*line);
        }
        (old, new)
    }
}

/// The hunks of a unified text, however long. One without a header is a hunk from line 1 on.
fn hunks_of(text: &str) -> Vec<Hunk<'_>> {
    let mut hunks: Vec<Hunk<'_>> = Vec::new();
    for line in text.split_terminator('\n') {
        if line.starts_with("@@") {
            hunks.push(Hunk {
                old_start: start_after('-', line),
                new_start: start_after('+', line),
                lines: Vec::new(),
            });
        } else if let Some(hunk) = hunks.last_mut() {
            hunk.lines.push(Line::of(line));
        } else if !FILE_HEADS.iter().any(|head| line.starts_with(head)) {
            hunks.push(Hunk {
                old_start: 1,
                new_start: 1,
                lines: vec![Line::of(line)],
            });
        }
    }
    hunks.retain(|hunk| !hunk.lines.is_empty());
    hunks
}

/// The line a side of a hunk starts at, from `@@ -3,2 +3,4 @@`; 0 where it does not say.
fn start_after(mark: char, header: &str) -> u32 {
    header
        .split_whitespace()
        .find_map(|word| word.strip_prefix(mark))
        .and_then(|range| range.split(',').next()?.parse().ok())
        .unwrap_or(0)
}

/// As much of `hunks` as an item holds, in order and without a gap, and how many lines it leaves
/// out.
fn bounded(hunks: &[Hunk<'_>]) -> (Vec<PatchHunk>, u32) {
    let mut kept = Vec::new();
    let (mut lines, mut chars, mut cut) = (0, 0, 0);
    let mut is_full = false;
    for (index, hunk) in hunks.iter().enumerate() {
        is_full |= index >= MAX_HUNKS;
        let mut shown = Vec::new();
        for line in &hunk.lines {
            if !is_full {
                let text = line.shown();
                chars += text.chars().count();
                is_full = lines >= MAX_LINES || chars > MAX_CHARS;
                if !is_full {
                    lines += 1;
                    shown.push(text);
                    continue;
                }
            }
            cut += usize::from(!line.is_remark());
        }
        if !shown.is_empty() {
            kept.push(PatchHunk {
                old_start: hunk.old_start,
                old_lines: hunk.count(Line::is_old),
                new_start: hunk.new_start,
                new_lines: hunk.count(Line::is_new),
                lines: shown,
            });
        }
    }
    (kept, saturate(cut))
}

fn count_of(hunks: &[Hunk<'_>], mark: char) -> u32 {
    let lines = hunks.iter().flat_map(|hunk| &hunk.lines);
    saturate(lines.filter(|line| line.mark == mark).count())
}

fn saturate(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    fn change(kind: Value, diff: &str) -> Value {
        json!({ "path": "/home/lab/work/f.txt", "kind": kind, "diff": diff })
    }

    fn patch(kind: Value, diff: &str) -> FilePatch {
        read(&change(kind, diff), None).expect("a change")
    }

    fn updated(diff: &str) -> FilePatch {
        patch(json!({ "type": "update", "move_path": null }), diff)
    }

    fn added(content: &str) -> FilePatch {
        patch(json!({ "type": "add" }), content)
    }

    fn deleted(content: &str) -> FilePatch {
        patch(json!({ "type": "delete" }), content)
    }

    fn hunk(at: [u32; 4], lines: &[&str]) -> PatchHunk {
        let [old_start, old_lines, new_start, new_lines] = at;
        PatchHunk {
            old_start,
            old_lines,
            new_start,
            new_lines,
            lines: lines.iter().map(|line| (*line).to_owned()).collect(),
        }
    }

    fn pair(old: &str, new: &str) -> (String, String) {
        (old.to_owned(), new.to_owned())
    }

    #[test]
    fn reads_an_update_into_its_hunks() {
        let diff = "@@ -2,3 +2,3 @@\n line 2\n-line 3\n+LINE 3\n line 4\n\
                    @@ -30,4 +30,5 @@\n line 30\n-line 31\n-line 32\n+LINE 31\n\
                    +more\n+and more\n line 33\n";
        let patch = updated(diff);
        assert_eq!(patch.path, "/home/lab/work/f.txt");
        assert_eq!((patch.kind, &patch.moved_to), (PatchKind::Updated, &None));
        assert_eq!(
            patch.hunks,
            [
                hunk([2, 3, 2, 3], &[" line 2", "-line 3", "+LINE 3", " line 4"]),
                hunk(
                    [30, 4, 30, 5],
                    &[
                        " line 30",
                        "-line 31",
                        "-line 32",
                        "+LINE 31",
                        "+more",
                        "+and more",
                        " line 33"
                    ]
                ),
            ]
        );
        assert_eq!((patch.added, patch.removed, patch.cut_lines), (4, 3, 0));
        assert_eq!((patch.text.as_str(), patch.is_cut), (diff, false));
        assert_eq!(
            patch.edits(),
            [
                pair("line 2\nline 3\nline 4\n", "line 2\nLINE 3\nline 4\n"),
                pair(
                    "line 30\nline 31\nline 32\nline 33\n",
                    "line 30\nLINE 31\nmore\nand more\nline 33\n"
                ),
            ]
        );
    }

    #[test]
    fn a_header_may_leave_out_a_count_of_one() {
        let patch = updated("@@ -1 +1,2 @@\n+zero\n line 1\n");
        assert_eq!(patch.hunks, [hunk([1, 1, 1, 2], &["+zero", " line 1"])]);
    }

    #[test]
    fn a_new_file_is_all_added() {
        let patch = added("one\n\nthree\n");
        assert_eq!(patch.kind, PatchKind::Added);
        assert_eq!(patch.hunks, [hunk([0, 0, 1, 3], &["+one", "+", "+three"])]);
        assert_eq!((patch.added, patch.removed), (3, 0));
        assert_eq!(patch.text, "@@ -0,0 +1,3 @@\n+one\n+\n+three\n");
        assert_eq!(patch.edits(), [pair("", "one\n\nthree\n")]);
    }

    #[test]
    fn a_file_that_goes_is_all_removed() {
        let patch = deleted("first\nsecond\n");
        assert_eq!(patch.kind, PatchKind::Deleted);
        assert_eq!(patch.hunks, [hunk([1, 2, 0, 0], &["-first", "-second"])]);
        assert_eq!((patch.added, patch.removed), (0, 2));
        assert_eq!(patch.text, "@@ -1,2 +0,0 @@\n-first\n-second\n");
        assert_eq!(patch.edits(), [pair("first\nsecond\n", "")]);
    }

    #[test]
    fn what_a_new_file_holds_is_never_taken_for_a_header() {
        let content = "@@ -1 +1 @@\n--- a\n\\ odd\n";
        let patch = added(content);
        assert_eq!(patch.hunks.len(), 1);
        assert_eq!((patch.added, patch.removed), (3, 0));
        assert_eq!(patch.edits(), [pair("", content)]);
    }

    #[test]
    fn an_empty_file_has_no_lines_to_show() {
        for patch in [added(""), deleted("")] {
            assert_eq!(patch.hunks, []);
            assert_eq!((patch.added, patch.removed), (0, 0));
            assert_eq!(patch.text, "");
            assert_eq!(patch.edits(), [pair("", "")]);
        }
    }

    #[test]
    fn a_file_may_move_and_change_at_once() {
        let to = "/home/lab/work/sub dir/new name.txt";
        let kind = json!({ "type": "update", "move_path": to });
        let diff = format!("@@ -1,3 +1,3 @@\n a\n-b\n+B\n c\n\n\nMoved to: {to}");
        let patch = patch(kind, &diff);
        assert_eq!(patch.moved_to.as_deref(), Some(to));
        assert_eq!(patch.text, "@@ -1,3 +1,3 @@\n a\n-b\n+B\n c\n");
        assert_eq!(patch.hunks, [hunk([1, 3, 1, 3], &[" a", "-b", "+B", " c"])]);
        assert_eq!(patch.edits(), [pair("a\nb\nc\n", "a\nB\nc\n")]);
    }

    #[test]
    fn a_file_that_only_moves_has_no_change() {
        let to = "/home/lab/work/moved.txt";
        let kind = json!({ "type": "update", "move_path": to });
        let patch = patch(kind, &format!("\n\nMoved to: {to}"));
        assert_eq!(patch.moved_to.as_deref(), Some(to));
        assert_eq!(
            (patch.text.as_str(), patch.added, patch.removed),
            ("", 0, 0)
        );
        assert!(patch.hunks.is_empty() && patch.edits().is_empty());
    }

    #[test]
    fn a_remark_about_the_last_newline_is_no_line() {
        let patch = updated("@@ -1,2 +1,2 @@\n x\n-y\n\\ No newline at end of file\n+z\n");
        assert_eq!((patch.added, patch.removed), (1, 1));
        let lines = [" x", "-y", "\\ No newline at end of file", "+z"];
        assert_eq!(patch.hunks, [hunk([1, 2, 1, 2], &lines)]);
        assert_eq!(patch.edits(), [pair("x\ny", "x\nz\n")]);

        let patch = updated("@@ -1,2 +1,2 @@\n-x\n+X\n y\n\\ No newline at end of file\n");
        assert_eq!(patch.edits(), [pair("x\ny", "X\ny")]);

        let patch = added("one\ntwo");
        let lines = ["+one", "+two", "\\ No newline at end of file"];
        assert_eq!(patch.hunks, [hunk([0, 0, 1, 2], &lines)]);
        assert_eq!((patch.added, patch.cut_lines), (2, 0));
        assert_eq!(patch.edits(), [pair("", "one\ntwo")]);
    }

    #[test]
    fn keeps_the_other_half_of_a_windows_line_end() {
        let patch = updated("@@ -1 +1 @@\n-one\r\n+two\r\n");
        assert_eq!(patch.hunks, [hunk([1, 1, 1, 1], &["-one\r", "+two\r"])]);
        assert_eq!(patch.edits(), [pair("one\r\n", "two\r\n")]);
    }

    #[test]
    fn a_change_without_a_header_starts_at_the_first_line() {
        let patch = updated("--- a/f.txt\n+++ b/f.txt\n-old\n+new\n\nstill here\n");
        let lines = ["-old", "+new", " ", " still here"];
        assert_eq!(patch.hunks, [hunk([1, 3, 1, 3], &lines)]);
        assert_eq!(
            patch.edits(),
            [pair("old\n\nstill here\n", "new\n\nstill here\n")]
        );
    }

    #[test]
    fn a_header_nobody_can_read_still_opens_a_hunk() {
        for (header, starts) in [
            ("@@", [0, 0]),
            ("@@ odd @@", [0, 0]),
            ("@@ -x,y +, @@", [0, 0]),
            ("@@ -99999999999999999999,1 +7 @@", [0, 7]),
            ("@@@ +3 -2 @@ fn main() {", [2, 3]),
        ] {
            let patch = updated(&format!("{header}\n-one\n+two\n"));
            let [old, new] = starts;
            assert_eq!(
                patch.hunks,
                [hunk([old, 1, new, 1], &["-one", "+two"])],
                "{header}"
            );
        }
        assert_eq!(updated("@@ -1 +1 @@\n@@ -5 +5 @@").hunks, []);
    }

    #[test]
    fn a_long_change_is_cut_but_counted_whole() {
        let patch = added(&"line\n".repeat(MAX_LINES + 5));
        assert_eq!(patch.hunks.len(), 1);
        assert_eq!(patch.hunks[0].lines.len(), MAX_LINES);
        assert_eq!(patch.hunks[0].new_lines as usize, MAX_LINES + 5);
        assert_eq!((patch.added as usize, patch.cut_lines), (MAX_LINES + 5, 5));

        let many: String = (1..=MAX_HUNKS + 2)
            .map(|at| format!("@@ -{at} +{at} @@\n-old\n+new\n"))
            .collect();
        let patch = updated(&many);
        assert_eq!(patch.hunks.len(), MAX_HUNKS);
        assert_eq!((patch.added as usize, patch.cut_lines), (MAX_HUNKS + 2, 4));
        assert_eq!(patch.edits().len(), MAX_HUNKS + 2);
    }

    #[test]
    fn long_lines_are_cut_and_take_their_share_of_the_room() {
        let line = "字".repeat(MAX_LINE_CHARS * 2);
        let patch = added(&format!("{line}\n").repeat(250));
        let shown = &patch.hunks[0].lines;
        assert_eq!(shown.len(), MAX_CHARS / MAX_LINE_CHARS);
        assert!(
            shown
                .iter()
                .all(|line| line.chars().count() == MAX_LINE_CHARS)
        );
        assert_eq!((patch.added, patch.cut_lines), (250, 50));
        assert_eq!(patch.edits()[0].1.lines().next(), Some(line.as_str()));
    }

    /// A change of which the relay kept `start` and `end`, as much of each as it does.
    fn cut(kind: Value, start: &str, end: &str) -> FilePatch {
        assert_eq!(start.chars().count(), end.chars().count() * 2);
        let kept = change(kind, &format!("{start}{end}"));
        read(&kept, Some(3_000_000)).expect("a change")
    }

    #[test]
    fn what_the_relay_cut_is_shown_as_far_as_its_start_goes() {
        let patch = cut(json!({ "type": "add" }), "one\ntwo\n字thr", "ee\ntw\n");
        assert!(patch.is_cut);
        let lines = ["+one", "+two", "+字thr…"];
        assert_eq!(patch.hunks, [hunk([0, 0, 1, 3], &lines)]);
        assert_eq!(patch.edits(), [pair("", "one\ntwo\n字thr…\n")]);
        // Two more lines are known of, and nobody knows how many there were between.
        assert_eq!((patch.added, patch.cut_lines), (5, 2));

        let kind = json!({ "type": "update", "move_path": null });
        let start = "@@ -1,9 +1,9 @@\n-a\n+b\n cc\n";
        let patch = cut(kind, start, "more\n+d\n-e\n+f");
        assert_eq!(patch.hunks, [hunk([1, 2, 1, 2], &["-a", "+b", " cc"])]);
        assert_eq!((patch.added, patch.removed), (3, 2));
        assert_eq!((patch.text.as_str(), patch.cut_lines), (start, 4));
    }

    #[test]
    fn what_the_relay_cut_never_looks_whole() {
        let patch = cut(json!({ "type": "add" }), "xx", "x");
        assert_eq!((patch.added, patch.cut_lines), (2, 1));
        for odd in ["", "\n", "字"] {
            let patch = read(&change(json!({}), odd), Some(3_000_000)).expect("a change");
            assert!(patch.is_cut && patch.cut_lines > 0, "{odd:?}");
        }
    }

    #[test]
    fn reads_what_it_can_of_an_odd_change() {
        for odd in [
            json!(null),
            json!("text"),
            json!([]),
            json!({}),
            json!({ "path": "" }),
            json!({ "path": 5, "kind": { "type": "add" }, "diff": "one\n" }),
        ] {
            assert_eq!(read(&odd, None), None, "{odd}");
        }
        for odd in [
            json!({ "path": "f" }),
            json!({ "path": "f", "kind": "add", "diff": 3 }),
            json!({ "path": "f", "kind": { "type": "later", "move_path": "" }, "diff": null }),
        ] {
            let patch = read(&odd, None).expect("a change");
            assert_eq!(
                (patch.kind, patch.moved_to),
                (PatchKind::Updated, None),
                "{odd}"
            );
            assert_eq!(
                (patch.hunks, patch.text),
                (Vec::new(), String::new()),
                "{odd}"
            );
        }
    }
}
