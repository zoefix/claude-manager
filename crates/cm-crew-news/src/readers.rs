//! The first line of each piece of news, read into what it says: the rules of `newsLines.ts`
//! (`READERS`, `REVIEW`), in the same order and with the same patterns.

use std::sync::LazyLock;

use regex::{Captures, Regex};

use crate::js::{at, exact, pattern};
use crate::named::{named_count, resting, whose};
use crate::said::{Kept, RuleDecision, Said, Standing, StopReason, Variant, Window};

/// A task's title and id: `“登入頁” (t00001)`.
macro_rules! title {
    () => {
        r"“(.*)” \(t[a-z0-9]{4,5}\)"
    };
}

const STANDINGS: [(&str, Standing); 5] = [
    ("reports done", Standing::Done),
    ("reports done, not verified yet", Standing::Unverified),
    (
        "reports that it waits for something outside it",
        Standing::WaitingExternal,
    ),
    (
        "reports that something must be decided first",
        Standing::NeedsDecision,
    ),
    ("reports that it could not do", Standing::Failed),
];

const STOPS: [(&str, StopReason); 8] = [
    (
        "its turns ended without a report or a question",
        StopReason::Quiet,
    ),
    ("its program ended by itself", StopReason::Exited),
    ("the same error three times in a row", StopReason::Error),
    (
        "the provider refuses this conversation, and would again for this member",
        StopReason::Refused,
    ),
    ("it could not start, three times", StopReason::CannotStart),
    ("the person stopped it", StopReason::ByYou),
    ("Claude Manager was updated", StopReason::Update),
    ("it was stopped", StopReason::Other),
];

const KEPT: [(&str, Kept); 3] = [
    ("its card is not in the project any more", Kept::Gone),
    ("its account cannot work now", Kept::Unavailable),
    ("the message could not reach it", Kept::Failed),
];

type Read = fn(&Captures<'_>) -> Option<Said>;

static REVIEW: LazyLock<Regex> =
    LazyLock::new(|| pattern(concat!("^Review of ", title!(), ": (.*)$")));

static READERS: LazyLock<Vec<(Regex, Read)>> = LazyLock::new(|| {
    let done = STANDINGS
        .iter()
        .map(|(words, _)| regex::escape(words))
        .collect::<Vec<_>>()
        .join("|");
    let readers: [(String, Read); 46] = [
        (
            concat!(r"^(.+?) asks to run a command for ", title!(), r"\. Read it whole:$").into(),
            |found| {
                Some(Said::Approval {
                    member: at(found, 1).into(),
                    title: at(found, 2).into(),
                })
            },
        ),
        (
            concat!(r"^(.+?) asks to run the same command for ", title!(), r"\.$").into(),
            |found| {
                Some(Said::ApprovalSame {
                    member: at(found, 1).into(),
                    title: at(found, 2).into(),
                })
            },
        ),
        (concat!(r"^(.+?) asks about ", title!(), ":$").into(), |found| {
            Some(Said::Question {
                member: at(found, 1).into(),
                title: at(found, 2).into(),
            })
        }),
        (
            format!(
                r"^(.+?) ({done}): {}(?: \(variant (\d+) of (\d+)\))?\.$",
                title!()
            ),
            |found| {
                let how = lookup(&STANDINGS, at(found, 2))?;
                let variant = match found.get(4) {
                    Some(number) => Some(Variant {
                        number: number.as_str().parse().ok()?,
                        of: at(found, 5).parse().ok()?,
                    }),
                    None => None,
                };
                Some(Said::Done {
                    how,
                    member: at(found, 1).into(),
                    title: at(found, 3).into(),
                    variant,
                    verdict: None,
                })
            },
        ),
        (
            concat!(r"^(.+?) stopped on ", title!(), r": plugin “([^”]*)” stopped it\.$").into(),
            |found| {
                Some(Said::StoppedByPlugin {
                    plugin: at(found, 3).into(),
                    member: at(found, 1).into(),
                    title: at(found, 2).into(),
                })
            },
        ),
        (concat!(r"^(.+?) stopped on ", title!(), r": (.+)\.$").into(), |found| {
            Some(Said::Stopped {
                reason: lookup(&STOPS, at(found, 3))?,
                member: at(found, 1).into(),
                title: at(found, 2).into(),
            })
        }),
        (
            concat!(
                "^",
                title!(),
                r" waits, and (.+), who was to do it, is not in the project any more\.$"
            )
            .into(),
            |found| {
                Some(Said::StuckGone {
                    title: at(found, 1).into(),
                    member: at(found, 2).into(),
                })
            },
        ),
        (
            concat!("^", title!(), r" waits for work that was discarded: (.+)\.$").into(),
            |found| {
                Some(Said::StuckDiscarded {
                    title: at(found, 1).into(),
                    count: named_count(at(found, 2))?,
                })
            },
        ),
        (r"^(.+) is at its usage limit until (\S+)\.$".into(), |found| {
            Some(Said::Resting {
                rest: resting(at(found, 1)),
                until: at(found, 2).into(),
            })
        }),
        (
            r"^(.+) is at its usage limit; when it resets is not known\.$".into(),
            |found| {
                Some(Said::RestingUnknown {
                    rest: resting(at(found, 1)),
                })
            },
        ),
        (r"^(.+) cannot work now; the person was told\.$".into(), |found| {
            Some(Said::Unavailable {
                rest: resting(at(found, 1)),
            })
        }),
        (r"^(.+) can work again\.$".into(), |found| {
            Some(Said::MemberBack {
                rest: resting(at(found, 1)),
            })
        }),
        (
            r"^The person applied your lineup\. The cards it set: (.*)\. Call members for the project's members now\.$".into(),
            |found| {
                Some(Said::LineupApplied {
                    cards: at(found, 1).split(", ").map(str::to_owned).collect(),
                })
            },
        ),
        (
            exact("The person dismissed your lineup. Go on with the members there are."),
            |_| Some(Said::LineupDismissed),
        ),
        (
            exact(
                "The person paused all work: nothing starts, merges or lands until it is resumed.",
            ),
            |_| Some(Said::Paused),
        ),
        (
            exact("The person resumed all work; what was paused goes on by itself."),
            |_| Some(Said::Resumed),
        ),
        (
            r"^Plugin “([^”]*)” paused all work: nothing starts, merges or lands until it is resumed\.$".into(),
            |found| {
                Some(Said::PausedByPlugin {
                    plugin: at(found, 1).into(),
                })
            },
        ),
        (
            r"^Plugin “([^”]*)” resumed all work; what was paused goes on by itself\.$".into(),
            |found| {
                Some(Said::ResumedByPlugin {
                    plugin: at(found, 1).into(),
                })
            },
        ),
        (
            // The pilot was called the lead, as news from before the rename says.
            r"^The (?:pilot|lead) of goal “(.*)” \(\S+\) moved these tasks to this goal: (.+)\. They are this goal's now\.$".into(),
            |found| {
                Some(Said::MovedIn {
                    title: at(found, 1).into(),
                    count: named_count(at(found, 2))?,
                })
            },
        ),
        (
            r"^Job \S+(?: of task t[a-z0-9]{4,5})? (was stopped|ended with exit code (-?\d+)|ended, and how is not known):$".into(),
            |found| {
                if let Some(code) = found.get(2) {
                    return Some(Said::JobExited {
                        code: code.as_str().parse().ok()?,
                    });
                }
                Some(if at(found, 1) == "was stopped" {
                    Said::JobStopped
                } else {
                    Said::JobUnknown
                })
            },
        ),
        (
            r"^What you watch \(.+\) ended: plugin “([^”]*)” cancelled it\.$".into(),
            |found| {
                Some(Said::WatchCancelledByPlugin {
                    plugin: at(found, 1).into(),
                })
            },
        ),
        (
            r"^What you watch \(.+\) (happened|ended: the person cancelled it|did not happen in time)\.$".into(),
            |found| {
                let how = at(found, 1);
                Some(if how == "happened" {
                    Said::WatchMet
                } else if how.starts_with("ended") {
                    Said::WatchCancelled
                } else {
                    Said::WatchMissed
                })
            },
        ),
        (
            r"^What you watch \(.+\) happened, (\d+) times? so far; it goes on\.$".into(),
            |found| {
                Some(Said::WatchAgain {
                    count: at(found, 1).parse().ok()?,
                })
            },
        ),
        (
            r"^What you watch \(.+\) ended as its time ran out; it happened (\d+) times?\.$".into(),
            |found| {
                Some(Said::WatchEnded {
                    count: at(found, 1).parse().ok()?,
                })
            },
        ),
        (
            concat!(r"^The project's queue merged ", title!(), r"(?: as (.+))?\.$").into(),
            |found| {
                Some(Said::HandInMerged {
                    title: at(found, 1).into(),
                    commit: Some(at(found, 2))
                        .filter(|commit| !commit.is_empty())
                        .map(str::to_owned),
                })
            },
        ),
        (
            concat!(r"^The project's queue rejected ", title!(), r"\.$").into(),
            |found| {
                Some(Said::HandInRejected {
                    title: at(found, 1).into(),
                })
            },
        ),
        (
            concat!(
                r"^The project's queue rejected ",
                title!(),
                r", so it went back to (.+) by itself \((\d+) of (\d+)\)\.$"
            )
            .into(),
            |found| {
                Some(Said::HandInReturned {
                    title: at(found, 1).into(),
                    member: at(found, 2).into(),
                    round: at(found, 3).parse().ok()?,
                    of: at(found, 4).parse().ok()?,
                })
            },
        ),
        (
            concat!(
                r"^The project's queue rejected ",
                title!(),
                r", and it did not go back to (.+?): (it already went back (\d+) times|.+)\.$"
            )
            .into(),
            |found| {
                let (why, times) = match found.get(4) {
                    Some(times) => (Kept::Rounds, Some(times.as_str().parse().ok()?)),
                    None => (lookup(&KEPT, at(found, 3))?, None),
                };
                Some(Said::HandInKept {
                    title: at(found, 1).into(),
                    member: at(found, 2).into(),
                    why,
                    times,
                })
            },
        ),
        (
            concat!(r"^The person withdrew ", title!(), r" from the project's queue\.$").into(),
            |found| {
                Some(Said::HandInWithdrawn {
                    title: at(found, 1).into(),
                })
            },
        ),
        (
            concat!(
                r"^The project's queue says it merged ",
                title!(),
                r", but it cannot be taken in here yet\.$"
            )
            .into(),
            |found| {
                Some(Said::HandInWaits {
                    title: at(found, 1).into(),
                })
            },
        ),
        (
            concat!(r"^(.+?) has put nothing out for (\d+) minutes on ", title!(), r"\.$").into(),
            |found| {
                Some(Said::Silent {
                    member: at(found, 1).into(),
                    title: at(found, 3).into(),
                    minutes: at(found, 2).parse().ok()?,
                })
            },
        ),
        (
            r"^(.+) has used (\d+)% of its (week|5-hour) limit(?:, resets (\S+))?\.$".into(),
            |found| {
                let (worker, members) = whose(at(found, 1));
                Some(Said::Quota {
                    worker,
                    members,
                    percent: at(found, 2).parse().ok()?,
                    window: if at(found, 3) == "week" {
                        Window::Weekly
                    } else {
                        Window::FiveHour
                    },
                    resets: given(found, 4),
                    is_held: false,
                })
            },
        ),
        (
            r"^(.+) runs out of its (.+) usage at about (\S+) at this rate(?:, before it resets (\S+))?\.$".into(),
            |found| {
                let window = WINDOW.captures(at(found, 2))?;
                let (worker, members) = whose(at(found, 1));
                Some(Said::QuotaRunsOut {
                    worker,
                    members,
                    window: if at(&window, 2) == "weekly" {
                        Window::Weekly
                    } else {
                        Window::FiveHour
                    },
                    window_name: given(&window, 1),
                    runs_out_at: at(found, 3).into(),
                    resets: given(found, 4),
                    room: None,
                })
            },
        ),
        (
            r"^One variant of “(.*)” is merged; still open: (.+)\.$".into(),
            |found| {
                Some(Said::VariantsMerged {
                    title: at(found, 1).into(),
                    count: named_count(at(found, 2))?,
                })
            },
        ),
        (r"^Every variant of “(.*)” is settled: (.+)\.$".into(), |found| {
            Some(Said::VariantsSettled {
                title: at(found, 1).into(),
                count: named_count(at(found, 2))?,
            })
        }),
        (
            concat!(r"^(.+?)'s changes to ", title!(), " go beyond its scope:$").into(),
            |found| {
                Some(Said::OutsideScope {
                    member: at(found, 1).into(),
                    title: at(found, 2).into(),
                })
            },
        ),
        (
            r"^Every conversation Claude Manager keeps for crews is in use, so these wait: (.+)\.$".into(),
            |found| {
                Some(Said::ChatsBusy {
                    count: named_count(at(found, 1))?,
                })
            },
        ),
        (exact("The person answered your question:"), |_| {
            Some(Said::UserAnswered)
        }),
        (
            exact("The person dismissed your question, so do as you think best:"),
            |_| Some(Said::UserDismissed),
        ),
        (
            exact("Nearly full, under 20 GB and a tenth free; nothing waits for it:"),
            |_| Some(Said::DisksLow),
        ),
        (
            r"^Your merge went on after it answered and is done now; merged: (\d+) of the (\d+) tasks it was still merging\.$".into(),
            |found| merges(found, true),
        ),
        (
            r"^Your merge is done, but its answer did not reach you; merged: (\d+) of its (\d+) tasks\.$".into(),
            |found| merges(found, false),
        ),
        (
            r"^The person confirmed your rule (r[0-9a-f]+); members of this goal now run what it covers without asking:$".into(),
            |found| rule_decided(found, RuleDecision::Confirmed),
        ),
        (
            r"^The person declined your rule (r[0-9a-f]+):$".into(),
            |found| rule_decided(found, RuleDecision::Declined),
        ),
        (
            r"^The person revoked your rule (r[0-9a-f]+); what it covered is asked about again:$".into(),
            |found| rule_decided(found, RuleDecision::Revoked),
        ),
        (
            concat!(
                "^",
                title!(),
                r" had not started, and (.+) is (at|close to) its usage limit, so it went to (.+) by itself\.$"
            )
            .into(),
            |found| {
                let (worker, members) = whose(at(found, 2));
                let (to, to_members) = whose(at(found, 4));
                Some(Said::NextAccount {
                    title: at(found, 1).into(),
                    worker,
                    members,
                    to,
                    to_members,
                    is_nearly: at(found, 3) == "close to",
                })
            },
        ),
    ];
    readers
        .into_iter()
        .map(|(source, read)| (pattern(&source), read))
        .collect()
});

/// A window of its own names its model family: `Claude/GPT 5-hour`.
static WINDOW: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(?:(.+) )?(5-hour|weekly)$"));
/// What the first line of a piece of news says; none for words not known here.
pub(crate) fn said(line: &str) -> Option<(Said, Option<String>)> {
    if let Some(found) = REVIEW.captures(line) {
        let words = Some(at(&found, 2))
            .filter(|words| !words.is_empty())
            .map(str::to_owned);
        let review = Said::Review {
            title: at(&found, 1).into(),
        };
        return Some((review, words));
    }
    READERS
        .iter()
        .find_map(|(pattern, read)| read(&pattern.captures(line)?))
        .map(|said| (said, None))
        .or_else(|| crate::posts::said(line).map(|said| (said, None)))
        .or_else(|| crate::verify::said(line).map(|said| (said, None)))
        .or_else(|| crate::board::said(line))
}

fn merges(found: &Captures<'_>, is_rest: bool) -> Option<Said> {
    Some(Said::Merges {
        merged: at(found, 1).parse().ok()?,
        count: at(found, 2).parse().ok()?,
        is_rest,
    })
}

fn given(found: &Captures<'_>, group: usize) -> Option<String> {
    Some(at(found, group))
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn rule_decided(found: &Captures<'_>, decision: RuleDecision) -> Option<Said> {
    Some(Said::RuleDecided {
        rule: at(found, 1).into(),
        decision,
    })
}

fn lookup<T: Copy>(table: &[(&str, T)], words: &str) -> Option<T> {
    table
        .iter()
        .find(|(known, _)| *known == words)
        .map(|(_, value)| *value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_rule_compiles() {
        assert_eq!(READERS.len(), 46);
        assert!(REVIEW.is_match("Review of “x” (t00001): "));
    }
}
