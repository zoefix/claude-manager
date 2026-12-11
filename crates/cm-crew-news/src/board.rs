//! The board's news (`docs/crew-board.md`, cm-daemon `crew/news/board_text.rs`) read back: a
//! question passed up to the pilot and why, a post that reached only the pilot, a warning to
//! tasks that are done or stopped, the hour's budget running out, and a line of Claude Manager's
//! (`BOARD_READERS` of `newsLines.ts`).

use std::sync::LazyLock;

use regex::Regex;

use crate::js::{at, pattern};
use crate::said::{PassUp, Role, Said};

static QUESTION: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^(.+?)(?: \(t[a-z0-9]{4,5}\))? asks you on the board:$"));
static ANSWERED: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^(.+?)(?: \(t[a-z0-9]{4,5}\))? answered your board question:$"));
static POST: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^(.+?)(?: \(t[a-z0-9]{4,5}\))? posts on the board for you:$"));
static SETTLED: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"^A board warning reached tasks that are done or stopped: (.+?)(?: and (\d+) more)?\. They read it if they go on\.$",
    )
});
static BRAKED: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"^The board caused (\d+) turns this hour, its limit: members' posts reach only you until (\S+)\.$",
    )
});
static LINE: LazyLock<Regex> = LazyLock::new(|| pattern(r"^Board: (.*)$"));
static MEANT: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"^It was for (.+?)(?: \(t[a-z0-9]{4,5}\))?, which (cannot answer now|did not answer in time|was moved, stopped or closed before it read it)\.$",
    )
});
static LEFT: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"^(\d+) more owners of its paths were not told: a post reaches six at most\.$")
});
static TASK_ID: LazyLock<Regex> = LazyLock::new(|| pattern(r" \(t[a-z0-9]{4,5}\)$"));

/// Said of a post read from a member's last words (`CM-POST`).
const FROM_TEXT: &str = "Read from the member's text, not posted with the tool.";

/// Who a question was meant for when the daemon does not know.
const OWNER: &str = "its owner";

/// What the first line says, and the words it carries; none for any other line.
pub(crate) fn said(line: &str) -> Option<(Said, Option<String>)> {
    if let Some(found) = QUESTION.captures(line) {
        let member = at(&found, 1);
        let said = Said::BoardQuestion {
            member: member.into(),
            role: Role::of(member),
            why: PassUp::Named,
            meant_for: None,
            is_from_text: false,
        };
        return Some((said, None));
    }
    if let Some(found) = ANSWERED.captures(line) {
        let member = at(&found, 1);
        let said = Said::BoardAnswered {
            member: member.into(),
            role: Role::of(member),
        };
        return Some((said, None));
    }
    if let Some(found) = POST.captures(line) {
        let member = at(&found, 1);
        let said = Said::BoardPost {
            member: member.into(),
            role: Role::of(member),
            is_from_text: false,
            left: None,
        };
        return Some((said, None));
    }
    if let Some(found) = SETTLED.captures(line) {
        let names: Vec<String> = at(&found, 1)
            .split(", ")
            .map(|named| TASK_ID.replace(named, "").into_owned())
            .filter(|name| !name.is_empty())
            .collect();
        let more: u32 = match found.get(2) {
            Some(more) => more.as_str().parse().ok()?,
            None => 0,
        };
        let count = u32::try_from(names.len()).ok()?.checked_add(more)?;
        return Some((Said::BoardSettled { names, count }, None));
    }
    if let Some(found) = BRAKED.captures(line) {
        let said = Said::BoardBraked {
            turns: at(&found, 1).parse().ok()?,
            until: at(&found, 2).into(),
        };
        return Some((said, None));
    }
    let found = LINE.captures(line)?;
    let words = Some(at(&found, 1))
        .filter(|words| !words.is_empty())
        .map(str::to_owned);
    Some((Said::BoardLine, words))
}

/// A line of the daemon's own that says more of a board question or post.
pub(crate) fn read_line(said: &mut Said, line: &str) -> bool {
    if line == FROM_TEXT {
        if let Said::BoardQuestion { is_from_text, .. } | Said::BoardPost { is_from_text, .. } =
            said
        {
            *is_from_text = true;
            return true;
        }
        return false;
    }
    match said {
        Said::BoardQuestion { why, meant_for, .. } => {
            if let Some(found) = MEANT.captures(line) {
                *why = match at(&found, 2) {
                    "cannot answer now" => PassUp::CannotAnswer,
                    "did not answer in time" => PassUp::Unanswered,
                    _ => PassUp::Withdrawn,
                };
                let meant = at(&found, 1);
                *meant_for = (meant != OWNER).then(|| meant.to_owned());
                return true;
            }
            let read = match line {
                "Its thread went past four posts of members." => PassUp::TooLong,
                "The board reaches only you for now." => PassUp::LeadOnly,
                "The person passed it to you." => PassUp::ByYou,
                _ => return false,
            };
            *why = read;
            true
        }
        Said::BoardPost { left, .. } => match LEFT.captures(line) {
            Some(found) => match at(&found, 1).parse() {
                Ok(count) => {
                    *left = Some(count);
                    true
                }
                Err(_) => false,
            },
            None => false,
        },
        _ => false,
    }
}
