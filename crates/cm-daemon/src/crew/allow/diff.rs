//! What changed in a script since it was approved, as a unified diff of its lines: whole for the
//! approval card, cut short for 駕駛員's news.

/// Lines of context around each change.
const CONTEXT: usize = 3;
/// Most cells of the table that lines the two versions up; past it, what differs is shown as
/// all of it replaced.
const MAX_CELLS: usize = 4_000_000;
/// Longest diff the card shows.
const MAX_DIFF_BYTES: usize = 128 * 1024;
/// What of a diff, or of a new script, 駕駛員's news holds.
const MAX_TOLD_LINES: usize = 60;
const MAX_TOLD_CHARS: usize = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Line {
    Same(usize, usize),
    Gone(usize),
    Added(usize),
}

/// `old` to `new` as a unified diff; none when they are the same, or it would be too long to
/// show.
pub(in crate::crew) fn unified(old: &str, new: &str) -> Option<String> {
    let before: Vec<&str> = old.lines().collect();
    let after: Vec<&str> = new.lines().collect();
    let lines = lined_up(&before, &after);
    if lines.iter().all(|line| matches!(line, Line::Same(..))) {
        return None;
    }
    let mut text = String::new();
    for hunk in hunks(&lines) {
        let shown = &lines[hunk.0..hunk.1];
        let (first_old, first_new) = starts(&lines, hunk.0);
        let olds = shown
            .iter()
            .filter(|line| !matches!(line, Line::Added(_)))
            .count();
        let news = shown
            .iter()
            .filter(|line| !matches!(line, Line::Gone(_)))
            .count();
        text.push_str(&format!(
            "@@ -{} +{} @@\n",
            range(first_old, olds),
            range(first_new, news)
        ));
        for line in shown {
            let (mark, words) = match *line {
                Line::Same(_, at) => (' ', after[at]),
                Line::Gone(at) => ('-', before[at]),
                Line::Added(at) => ('+', after[at]),
            };
            text.push(mark);
            text.push_str(words);
            text.push('\n');
        }
        if text.len() > MAX_DIFF_BYTES {
            return None;
        }
    }
    text.pop();
    Some(text)
}

/// The first lines of `text`, as many as 駕駛員's news holds, and how many more there are.
pub(in crate::crew) fn told(text: &str) -> String {
    let mut kept = String::new();
    let mut lines = text.lines().enumerate();
    for (count, line) in lines.by_ref() {
        if count == MAX_TOLD_LINES || kept.chars().count() + line.chars().count() > MAX_TOLD_CHARS {
            let more = 1 + lines.count();
            kept.push_str(&format!("… {more} more lines"));
            return kept;
        }
        kept.push_str(line);
        kept.push('\n');
    }
    kept.pop();
    kept
}

/// Lines of both versions lined up: the longest run they share, the rest gone or added.
fn lined_up(before: &[&str], after: &[&str]) -> Vec<Line> {
    let head = before
        .iter()
        .zip(after)
        .take_while(|(old, new)| old == new)
        .count();
    let tail = before[head..]
        .iter()
        .rev()
        .zip(after[head..].iter().rev())
        .take_while(|(old, new)| old == new)
        .count();
    let old = &before[head..before.len() - tail];
    let new = &after[head..after.len() - tail];
    let mut lines: Vec<Line> = (0..head).map(|at| Line::Same(at, at)).collect();
    if old.len().saturating_mul(new.len()) > MAX_CELLS {
        lines.extend((0..old.len()).map(|at| Line::Gone(head + at)));
        lines.extend((0..new.len()).map(|at| Line::Added(head + at)));
    } else {
        lines.extend(middle(old, new, head));
    }
    let (old_end, new_end) = (before.len() - tail, after.len() - tail);
    lines.extend((0..tail).map(|at| Line::Same(old_end + at, new_end + at)));
    lines
}

/// The longest common run of `old` and `new`, from a table of what is shared after each pair.
fn middle(old: &[&str], new: &[&str], offset: usize) -> Vec<Line> {
    let width = new.len() + 1;
    let mut shared = vec![0_u32; (old.len() + 1) * width];
    for at_old in (0..old.len()).rev() {
        for at_new in (0..new.len()).rev() {
            shared[at_old * width + at_new] = if old[at_old] == new[at_new] {
                shared[(at_old + 1) * width + at_new + 1] + 1
            } else {
                shared[(at_old + 1) * width + at_new].max(shared[at_old * width + at_new + 1])
            };
        }
    }
    let (mut at_old, mut at_new) = (0, 0);
    let mut lines = Vec::with_capacity(old.len() + new.len());
    while at_old < old.len() && at_new < new.len() {
        if old[at_old] == new[at_new] {
            lines.push(Line::Same(offset + at_old, offset + at_new));
            at_old += 1;
            at_new += 1;
        } else if shared[(at_old + 1) * width + at_new] >= shared[at_old * width + at_new + 1] {
            lines.push(Line::Gone(offset + at_old));
            at_old += 1;
        } else {
            lines.push(Line::Added(offset + at_new));
            at_new += 1;
        }
    }
    lines.extend((at_old..old.len()).map(|at| Line::Gone(offset + at)));
    lines.extend((at_new..new.len()).map(|at| Line::Added(offset + at)));
    lines
}

/// Where each hunk starts and ends among the lines: the changes with their context, merged when
/// their context meets.
fn hunks(lines: &[Line]) -> Vec<(usize, usize)> {
    let mut hunks: Vec<(usize, usize)> = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        if matches!(line, Line::Same(..)) {
            continue;
        }
        let start = at.saturating_sub(CONTEXT);
        let end = (at + 1 + CONTEXT).min(lines.len());
        match hunks.last_mut() {
            Some(last) if start <= last.1 => last.1 = end,
            _ => hunks.push((start, end)),
        }
    }
    hunks
}

/// The first line of each version from `at` on, counted from one.
fn starts(lines: &[Line], at: usize) -> (usize, usize) {
    let olds = lines[..at]
        .iter()
        .filter(|line| !matches!(line, Line::Added(_)))
        .count();
    let news = lines[..at]
        .iter()
        .filter(|line| !matches!(line, Line::Gone(_)))
        .count();
    (olds + 1, news + 1)
}

/// A hunk's range as unified diffs write it: an empty one names the line before it.
fn range(first: usize, count: usize) -> String {
    match count {
        0 => format!("{},0", first - 1),
        1 => first.to_string(),
        _ => format!("{first},{count}"),
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    /// SRPTGR5E.
    #[test]
    fn a_changed_script_reads_as_a_unified_diff() {
        let old = "#!/bin/sh\nset -e\ncargo fmt\ncargo test\necho done\n";
        let new = "#!/bin/sh\nset -e\ncargo fmt\ncargo test --all\necho done\nrm -rf target\n";
        assert_eq!(
            unified(old, new).unwrap(),
            "@@ -1,5 +1,6 @@\n #!/bin/sh\n set -e\n cargo fmt\n-cargo test\n+cargo test --all\n\
             \x20echo done\n+rm -rf target"
        );
        assert_eq!(unified(old, old), None);
        assert_eq!(unified("", "echo\n").unwrap(), "@@ -0,0 +1 @@\n+echo");
        assert_eq!(unified("a\nb\n", "").unwrap(), "@@ -1,2 +0,0 @@\n-a\n-b");
    }

    #[test]
    fn far_apart_changes_are_hunks_of_their_own() {
        let old: Vec<String> = (1..=20).map(|line| line.to_string()).collect();
        let mut new = old.clone();
        new[1] = "two".into();
        new[17] = "eighteen".into();
        let diff = unified(&old.join("\n"), &new.join("\n")).unwrap();
        let heads: Vec<&str> = diff.lines().filter(|line| line.starts_with("@@")).collect();
        assert_eq!(heads, ["@@ -1,5 +1,5 @@", "@@ -15,6 +15,6 @@"]);
    }

    #[test]
    fn what_is_told_is_cut_short_with_how_much_more_there_is() {
        let long: Vec<String> = (1..=100).map(|line| format!("line {line}")).collect();
        let told = told(&long.join("\n"));
        assert!(told.starts_with("line 1\nline 2\n"));
        assert!(told.ends_with("line 60\n… 40 more lines"), "{told}");
        assert_eq!(super::told("a\nb"), "a\nb");
    }
}
