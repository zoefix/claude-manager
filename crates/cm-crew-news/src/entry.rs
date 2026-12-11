//! One piece of news from its lines: what it says, and the words that came with it under what
//! each is (`entryOf` of `newsLines.ts`).

use std::sync::LazyLock;

use regex::Regex;

use crate::js::{at, pattern};
use crate::named::named_count;
use crate::readers::said;
use crate::said::{Said, Verdict};
use crate::{Entry, Label, Part};

/// Where the daemon tells Claude what to do next; nothing after it is news.
pub(crate) const NEXT: &str = "Next: ";

/// A line of the daemon's, or the words between a pair of data markers.
pub(crate) struct Piece {
    pub(crate) is_data: bool,
    pub(crate) text: String,
}

/// What a line before a member's words says they are.
const LABELS: [(&str, Label); 14] = [
    ("Options:", Label::Options),
    ("Why:", Label::Why),
    ("Its last lines:", Label::LastLines),
    ("Watched:", Label::Watched),
    ("Seen:", Label::Seen),
    ("Your note:", Label::Note),
    ("Its last step:", Label::Step),
    ("Their answer, the person's own words:", Label::Answer),
    ("Its summary, as the person reads it first:", Label::Summary),
    (
        "Its script, not approved before in this goal:",
        Label::ScriptNew,
    ),
    (
        "Its script, the same as when it was approved in this goal:",
        Label::ScriptSame,
    ),
    (
        "Its script, changed since it was approved in this goal:",
        Label::ScriptChanged,
    ),
    ("Its first lines:", Label::ScriptLines),
    ("What changed since then:", Label::Changes),
];

/// Where a done task's report says what, inside its members' words.
const REPORT: [(&str, Label); 4] = [
    ("Conclusion: ", Label::Conclusion),
    ("For you: ", Label::ForLead),
    ("For the person: ", Label::ForBoss),
    ("Report: ", Label::Report),
];

const HELD: &str = "New tasks on it wait for the reset.";
const STARTS: &str = "New tasks still start on it.";
const NO_ROOM: &str = "No card has room now.";

/// A task's own id, which only tools name it by.
static TASK_ID: LazyLock<Regex> = LazyLock::new(|| pattern(r" \(t[a-z0-9]{4,5}\)"));
static VERDICT: LazyLock<Regex> = LazyLock::new(|| pattern(r"^Verdict: (\S+), comments: (\d+)\.$"));
static READ_WHOLE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^read t[a-z0-9]{4,5} for the whole report\.$"));
static TASKS_WAIT: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^Its tasks here wait and go on by themselves: (.+)\.$"));
static TASKS_GO_ON: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^Its tasks here go on by themselves: (.+)\.$"));
static ROOM: LazyLock<Regex> = LazyLock::new(|| pattern(r"^Cards with room now: (.+)\.$"));
/// The task a watch gave the pilot's words to, or why it could not.
static SENT_TO: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^Your message went to “(.*)” \(t[a-z0-9]{4,5}\)\.$"));
static NOT_SENT: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^Your message to t[a-z0-9]{4,5} was not sent: (.+)\.$"));

pub(crate) fn entry(pieces: &[Piece]) -> Entry {
    let original = pieces
        .iter()
        .filter(|piece| piece.is_data || !piece.text.starts_with(NEXT))
        .map(|piece| {
            if piece.is_data {
                piece.text.clone()
            } else {
                TASK_ID.replace_all(&piece.text, "").into_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let unknown = |original| Entry {
        said: None,
        parts: Vec::new(),
        original,
    };
    let Some((head, rest)) = pieces.split_first() else {
        return unknown(original);
    };
    if head.is_data {
        return unknown(original);
    }
    let Some((mut said, words)) = said(&head.text) else {
        return unknown(original);
    };
    let mut parts: Vec<Part> = Vec::new();
    if let Some(text) = words {
        parts.push(Part { label: None, text });
    }
    let mut label = first_label(&said);
    let mut answer: Vec<&str> = Vec::new();
    let mut is_answer = false;
    for piece in rest {
        if piece.is_data {
            if piece.text.is_empty() {
                continue;
            }
            if matches!(said, Said::Done { .. }) && label.is_none() {
                parts.extend(report_parts(&piece.text));
            } else {
                parts.push(Part {
                    label,
                    text: piece.text.clone(),
                });
            }
            label = None;
        } else if piece.text.starts_with(NEXT) {
            break;
        } else if let Some(named) = label_of(&piece.text) {
            label = Some(named);
            is_answer = named == Label::Answer;
        } else if is_answer && let Some(line) = quoted(&piece.text) {
            answer.push(line);
        } else if let Some(part) = sent_part(&said, &piece.text) {
            parts.push(part);
        } else if !read_line(&mut said, &piece.text) {
            parts.push(Part {
                label: None,
                text: piece.text.clone(),
            });
        }
    }
    if !answer.is_empty() {
        parts.push(Part {
            label: Some(Label::Answer),
            text: answer.join("\n"),
        });
    }
    Entry {
        said: Some(said),
        parts,
        original,
    }
}

fn label_of(line: &str) -> Option<Label> {
    LABELS
        .iter()
        .find(|(words, _)| *words == line)
        .map(|(_, label)| *label)
}

/// A line of the person's answer: `> Yes.`, or `>` alone.
fn quoted(line: &str) -> Option<&str> {
    let rest = line.strip_prefix('>')?;
    if rest.is_empty() {
        return Some(rest);
    }
    rest.strip_prefix(' ')
}

/// The words that come first without a line saying what they are.
fn first_label(said: &Said) -> Option<Label> {
    match said {
        Said::Question { .. } | Said::UserAnswered | Said::UserDismissed => Some(Label::Question),
        Said::Approval { .. } | Said::JobExited { .. } | Said::JobStopped | Said::JobUnknown => {
            Some(Label::Command)
        }
        Said::Stopped { .. } => Some(Label::Detail),
        Said::Resting { .. }
        | Said::RestingUnknown { .. }
        | Said::Unavailable { .. }
        | Said::HandInWaits { .. } => Some(Label::Why),
        Said::HandInRejected { .. } | Said::HandInReturned { .. } | Said::HandInKept { .. } => {
            Some(Label::Reason)
        }
        Said::OutsideScope { .. } => Some(Label::Files),
        Said::DisksLow => Some(Label::Disks),
        Said::RuleDecided { .. } => Some(Label::Rule),
        _ => None,
    }
}

/// What a watch did with the pilot's words: the task's title, or why they were not sent.
fn sent_part(said: &Said, line: &str) -> Option<Part> {
    if !matches!(said, Said::WatchMet | Said::WatchAgain { .. }) {
        return None;
    }
    let (label, found) = match SENT_TO.captures(line) {
        Some(found) => (Label::SentTo, found),
        None => (Label::NotSent, NOT_SENT.captures(line)?),
    };
    Some(Part {
        label: Some(label),
        text: at(&found, 1).to_owned(),
    })
}

/// A line of the daemon's own that says something of the news it follows.
fn read_line(said: &mut Said, line: &str) -> bool {
    match said {
        Said::Done { verdict, .. } => {
            if let Some(found) = VERDICT.captures(line)
                && let Ok(comments) = at(&found, 2).parse()
            {
                *verdict = Some(Verdict {
                    verdict: at(&found, 1).to_owned(),
                    comments,
                });
                return true;
            }
            READ_WHOLE.is_match(line)
        }
        Said::Resting { rest, .. } | Said::RestingUnknown { rest } | Said::Unavailable { rest } => {
            let count = TASKS_WAIT
                .captures(line)
                .and_then(|found| named_count(at(&found, 1)));
            if let Some(count) = count {
                rest.count = count;
            }
            count.is_some()
        }
        Said::MemberBack { rest } => {
            let count = TASKS_GO_ON
                .captures(line)
                .and_then(|found| named_count(at(&found, 1)));
            if let Some(count) = count {
                rest.count = count;
            }
            count.is_some()
        }
        Said::Quota { is_held, .. } => {
            if line == HELD {
                *is_held = true;
            }
            line == HELD || line == STARTS
        }
        Said::QuotaRunsOut { room, .. } => {
            if let Some(found) = ROOM.captures(line) {
                *room = Some(at(&found, 1).split(", ").map(str::to_owned).collect());
            } else if line == NO_ROOM {
                *room = Some(Vec::new());
            } else {
                return false;
            }
            true
        }
        _ => false,
    }
}

/// A done task's report as its parts: its conclusion, what it says for whom.
fn report_parts(text: &str) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    for line in text.split('\n') {
        let found = REPORT
            .iter()
            .find_map(|(prefix, label)| Some((*label, line.strip_prefix(prefix)?)));
        match (found, parts.last_mut()) {
            (Some((label, said)), _) => parts.push(Part {
                label: Some(label),
                text: said.to_owned(),
            }),
            (None, Some(last)) => {
                last.text.push('\n');
                last.text.push_str(line);
            }
            (None, None) => parts.push(Part {
                label: None,
                text: line.to_owned(),
            }),
        }
    }
    parts
}
