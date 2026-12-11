//! Verification and a task that makes no progress, as the pilot is told of them (cm-daemon
//! `crew/news/verify_text.rs`), read back (`VERIFY_READERS` of `newsLines.ts`).

use std::sync::LazyLock;

use regex::{Captures, Regex};

use crate::js::{at, pattern};
use crate::said::{Said, VerifyStep};

/// A task's title and id: `“登入頁” (t00001)`.
macro_rules! title {
    () => {
        r"“(.*)” \(t[a-z0-9]{4,5}\)"
    };
}

type Read = fn(&Captures<'_>) -> Option<Said>;

static READERS: LazyLock<Vec<(Regex, Read)>> = LazyLock::new(|| {
    let readers: [(&str, Read); 6] = [
        (
            concat!(r"^(.+?) is verifying ", title!(), r", round (\d+) of 3\.$"),
            |found| {
                Some(Said::Verify {
                    step: VerifyStep::Started,
                    verifier: at(found, 1).into(),
                    title: at(found, 2).into(),
                    member: None,
                    round: Some(at(found, 3).parse().ok()?),
                })
            },
        ),
        (
            concat!(
                "^",
                title!(),
                r" waits for its verifier (.+), which has no free seat; nobody else takes it\.$"
            ),
            |found| {
                Some(Said::Verify {
                    step: VerifyStep::Waiting,
                    verifier: at(found, 2).into(),
                    title: at(found, 1).into(),
                    member: None,
                    round: None,
                })
            },
        ),
        (
            concat!(r"^(.+?) verified ", title!(), r": ready\.$"),
            |found| {
                Some(Said::Verify {
                    step: VerifyStep::Passed,
                    verifier: at(found, 1).into(),
                    title: at(found, 2).into(),
                    member: None,
                    round: None,
                })
            },
        ),
        (
            concat!(
                r"^(.+?) sent ",
                title!(),
                r" back to (.+) with its comments, round (\d+) of 3\.$"
            ),
            |found| {
                Some(Said::Verify {
                    step: VerifyStep::SentBack,
                    verifier: at(found, 1).into(),
                    title: at(found, 2).into(),
                    member: Some(at(found, 3).into()),
                    round: Some(at(found, 4).parse().ok()?),
                })
            },
        ),
        (
            concat!(
                r"^(.+?)'s verification of ",
                title!(),
                r" needs your judgment\.$"
            ),
            |found| {
                Some(Said::Verify {
                    step: VerifyStep::ToLead,
                    verifier: at(found, 1).into(),
                    title: at(found, 2).into(),
                    member: None,
                    round: None,
                })
            },
        ),
        (
            concat!(
                r"^(.+?) has gone (\d+) turns on ",
                title!(),
                r" without changing a file, committing or reporting\.$"
            ),
            |found| {
                Some(Said::NoProgress {
                    member: at(found, 1).into(),
                    title: at(found, 3).into(),
                    turns: at(found, 2).parse().ok()?,
                })
            },
        ),
    ];
    readers
        .into_iter()
        .map(|(source, read)| (pattern(source), read))
        .collect()
});

/// What the first line says; none for any other line.
pub(crate) fn said(line: &str) -> Option<Said> {
    READERS
        .iter()
        .find_map(|(pattern, read)| read(&pattern.captures(line)?))
}
