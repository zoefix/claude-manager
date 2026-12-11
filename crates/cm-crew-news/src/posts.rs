//! Claude Manager's own board posts (cm-daemon `crew/notices/words.rs`) read back: a merge or a
//! landing that changed a member's files, an overlap, a finished predecessor, and the rounds of a
//! review; and the lines of them the pilot gets (`Board: …`). As `POST_READERS` of
//! `newsLines.ts`; `newsLines.json` has each as the daemon writes it.

use std::sync::LazyLock;

use regex::{Captures, Regex};

use crate::js::{at, pattern};
use crate::said::{Files, Said};

/// A task as the daemon names it: `“登入頁” (t00001)`.
macro_rules! task {
    () => {
        r"“(.*?)” \(t[a-z0-9]{4,5}\)"
    };
}

type Read = fn(&Captures<'_>) -> Option<Said>;

static READERS: LazyLock<Vec<(Regex, Read)>> = LazyLock::new(|| {
    let readers: [(&str, Read); 13] = [
        (
            concat!(
                "^",
                task!(),
                r" was merged into the goal's branch (\S+), changing (.+), which you change too\. Merge \S+ into your branch before you report\.$"
            ),
            |found| {
                Some(Said::PostMerged {
                    title: at(found, 1).into(),
                    branch: at(found, 2).into(),
                    files: files(at(found, 3))?,
                })
            },
        ),
        (
            concat!(
                "^The goal's worktree just changed: ",
                task!(),
                r" was merged into it\.$"
            ),
            |found| {
                Some(Said::PostGoalMerged {
                    title: at(found, 1).into(),
                })
            },
        ),
        (
            r"^Goal “(.*)” landed on (\S+), changing (.+), which you change too\. Merge \S+ into your branch before you report\.$",
            |found| {
                Some(Said::PostLanded {
                    goal: at(found, 1).into(),
                    into: at(found, 2).into(),
                    files: files(at(found, 3))?,
                })
            },
        ),
        (
            concat!(
                "^",
                task!(),
                " and ",
                task!(),
                r" both change (.+?) \(scope of t[a-z0-9]{4,5}: .+; of t[a-z0-9]{4,5}: .+\)\. Who does what is the pilot's to decide\.$"
            ),
            |found| {
                Some(Said::PostOverlap {
                    one: at(found, 1).into(),
                    other: at(found, 2).into(),
                    files: files(at(found, 3))?,
                })
            },
        ),
        (
            concat!(
                "^",
                task!(),
                r", which this task waited for, is done: its conclusion, the files it changed and the warnings it posted are in this task's first message\.$"
            ),
            |found| {
                Some(Said::PostHandoff {
                    title: at(found, 1).into(),
                })
            },
        ),
        (
            concat!(
                r"^Review t[a-z0-9]{4,5} \((.+?)\) of ",
                task!(),
                r" reports (ready|fix_then_merge|no verdict), round (\d+) of 3\.$"
            ),
            |found| {
                let verdict = at(found, 3);
                Some(Said::ReviewVerdict {
                    reviewer: at(found, 1).into(),
                    title: at(found, 2).into(),
                    verdict: (verdict != "no verdict").then(|| verdict.to_owned()),
                    round: at(found, 4).parse().ok()?,
                })
            },
        ),
        (
            concat!(
                "^",
                task!(),
                r" went back to its author with (\d+) comments? of review t[a-z0-9]{4,5} \((.+?)\), round (\d+) of 3:$"
            ),
            |found| {
                Some(Said::ReviewSentBack {
                    title: at(found, 1).into(),
                    comments: at(found, 2).parse().ok()?,
                    reviewer: at(found, 3).into(),
                    round: at(found, 4).parse().ok()?,
                })
            },
        ),
        (
            concat!(
                "^",
                task!(),
                r" went back to its author with a note after review t[a-z0-9]{4,5} \((.+?)\), round (\d+) of 3\.$"
            ),
            |found| {
                Some(Said::ReviewNote {
                    title: at(found, 1).into(),
                    reviewer: at(found, 2).into(),
                    round: at(found, 3).parse().ok()?,
                })
            },
        ),
        (
            concat!(
                "^",
                task!(),
                r" reported its fix; it went back to review t[a-z0-9]{4,5} \((.+?)\) for round (\d+) of 3\.$"
            ),
            |found| {
                Some(Said::ReviewFixed {
                    title: at(found, 1).into(),
                    reviewer: at(found, 2).into(),
                    round: at(found, 3).parse().ok()?,
                })
            },
        ),
        (
            concat!(
                "^",
                task!(),
                r" reported its fix, but review t[a-z0-9]{4,5} \((.+?)\) has had its 3 rounds: the pilot reads the fix\.$"
            ),
            |found| {
                Some(Said::ReviewRoundsOver {
                    title: at(found, 1).into(),
                    reviewer: at(found, 2).into(),
                })
            },
        ),
        (
            concat!(
                "^Board: Merging ",
                task!(),
                r" changed files that open tasks change too: (.+)\. Each was told to take the goal's branch in\.$"
            ),
            |found| {
                Some(Said::BoardMerged {
                    title: at(found, 1).into(),
                    count: readers(at(found, 2))?,
                })
            },
        ),
        (
            r"^Board: Goal “(.*)” landed on (\S+) with files that tasks of this goal change too: (.+)\. Each was told to take \S+ in\.$",
            |found| {
                Some(Said::BoardLanded {
                    goal: at(found, 1).into(),
                    into: at(found, 2).into(),
                    count: readers(at(found, 3))?,
                })
            },
        ),
        (
            concat!(
                "^Board: ",
                task!(),
                " and ",
                task!(),
                r" both change (.+): who does what is yours to decide\.$"
            ),
            |found| {
                Some(Said::BoardOverlap {
                    one: at(found, 1).into(),
                    other: at(found, 2).into(),
                    files: files(at(found, 3))?,
                })
            },
        ),
    ];
    readers
        .into_iter()
        .map(|(source, read)| (pattern(source), read))
        .collect()
});

static MORE_FILES: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(.*) and (\d+) more$"));
static MORE_READERS: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(.*); and (\d+) more$"));

/// `a.rs`, `b.rs` and 3 more.
fn files(list: &str) -> Option<Files> {
    let (shown, more) = match MORE_FILES.captures(list) {
        Some(found) => (at(&found, 1), at(&found, 2).parse().ok()?),
        None => (list, 0),
    };
    let names: Vec<String> = shown
        .split("`, `")
        .map(|name| name.trim_matches('`').to_owned())
        .filter(|name| !name.is_empty())
        .collect();
    if names.is_empty() {
        return None;
    }
    Some(Files { names, more })
}

/// How many tasks `“A” (t1) (`a.rs`); “B” (t2) (`b.rs`); and 3 more` names.
fn readers(list: &str) -> Option<u32> {
    let (shown, more): (&str, u32) = match MORE_READERS.captures(list) {
        Some(found) => (at(&found, 1), at(&found, 2).parse().ok()?),
        None => (list, 0),
    };
    let listed = u32::try_from(shown.split("; ").filter(|item| !item.is_empty()).count()).ok()?;
    listed.checked_add(more)
}

/// What the first line of a post says; none for words not known here.
pub(crate) fn said(line: &str) -> Option<Said> {
    READERS
        .iter()
        .find_map(|(pattern, read)| read(&pattern.captures(line)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lists_keep_their_count() {
        assert_eq!(
            files("`a.rs`, `b.rs` and 3 more"),
            Some(Files {
                names: vec!["a.rs".into(), "b.rs".into()],
                more: 3,
            })
        );
        assert_eq!(files(""), None);
        assert_eq!(
            readers("“a” (t00001) (`a.rs`); “b” (t00002) (`b.rs`); and 4 more"),
            Some(6)
        );
        assert_eq!(readers("“a” (t00001) (`a.rs`, `b.rs`)"), Some(1));
        let back = crate::read_post(
            "“x” (t00001) went back to its author with 9 comments of review t00002 (審查), round 1 of 3:\n1. a.rs: long…\n… and 8 more",
        );
        assert!(matches!(
            back.said,
            Some(Said::ReviewSentBack { comments: 9, .. })
        ));
        assert_eq!(
            back.parts.last().map(|part| part.text.as_str()),
            Some("… and 8 more")
        );
    }
}
