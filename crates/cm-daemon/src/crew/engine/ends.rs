//! Why a run ended, from what its program, its Claude Code or the provider said: one place that
//! reads their words. What is not recognized in a turn that failed is taken for something that
//! passes (the crew tries it again a few times, then stops it with these words); a program that
//! ended without a word of why just ended.

mod words;

use cm_proto::{CrewProblem, CrewStopCause, CrewStopReason};
use jiff::Timestamp;
use serde_json::Value;

use self::words::{
    CONTEXT_FULL, CONVERSATION_GONE, DISK_FULL, LIMIT, NETWORK, NOT_THE_PLANS, OPEN_ELSEWHERE,
    OPEN_FILES, PASSING, REFUSED, SIGNED_OUT,
};
use super::End;
use crate::chat_host::NOT_MOUNTED;
use crate::disk_locations::Away;
use crate::disk_move;
use crate::team::stream;
use crate::team::{cause, recovery};

const MAX_DETAIL_CHARS: usize = 300;
/// A "success" this long or with more than one line is an answer, whatever it mentions.
const MAX_LINE_CHARS: usize = 300;
/// What Claude Code says when its organization allows only older versions than this one.
const VERSION_REFUSED: &str = "newer than the maximum version";
/// A member's Claude Code that did not get going once its terminal opened.
pub(in crate::crew) const NOT_READY_DETAIL: &str =
    "Claude Code did not get ready in time after it started";
/// What a start says that may only have taken too long.
const SLOW: &[&str] = &[
    NOT_READY_DETAIL,
    "Claude Code did not start",
    "Codex did not start",
    "Codex service did not start",
    "Codex did not open the conversation",
    "began no turn within",
    "did not finish within",
    "was not ready within",
    "took longer than",
    "took too long",
];
/// What a task waits for whose start took too long in a Linux with more to do than it can; the
/// app knows it by these words (`crew/model/taskWords.ts`).
pub(in crate::crew) const LINUX_BUSY_DETAIL: &str =
    "The account's Linux is too busy to start this now; it is tried again later";
/// What 駕駛員 and the person read when Claude Code cannot load the settings its organization
/// requires. It keeps the words "remote managed settings", by which a stop is known as one.
pub(in crate::crew) const ORG_SETTINGS_DETAIL: &str = "Claude Code could not load the remote \
    managed settings its organization requires, so it does not start. Most often it cannot reach \
    Anthropic through the network or proxy, or must sign in again; if the settings themselves \
    are wrong, the organization's admin fixes them.";
/// What 駕駛員 and the person read first of a task stopped by `CrewStopCause::OpenFiles`, before
/// what the program said.
pub(in crate::crew) const OPEN_FILES_DETAIL: &str = "This account's Linux has as many files open \
    in shared folders at once as Claude Manager lets it. The tasks running on it at the same time \
    hold them, not the worktrees of closed tasks: run fewer tasks on this account at once, then \
    send the task a message to go on.";
const OPEN_ELSEWHERE_DETAIL: &str = "the conversation is open in another Codex window or app (it \
                                     already has an active writer)";

/// What words say, apart from where they were said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Says {
    VersionNotAllowed,
    /// Claude Code does nothing without the settings its organization requires.
    OrgSettings,
    /// Another process writes the conversation, such as the person's own Codex app.
    OpenElsewhere,
    SignedOut,
    Limit,
    Refused,
    /// The conversation to go on with cannot be resumed.
    ConversationGone,
    /// No room on the disk, which does not pass by itself.
    DiskFull,
    Passing,
}

fn says(said: &str) -> Option<Says> {
    let lowered = said.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| lowered.contains(word));
    if lowered.contains(VERSION_REFUSED) {
        return Some(Says::VersionNotAllowed);
    }
    // Before what passes: its words mention the network.
    if says_org_settings(&lowered) {
        return Some(Says::OrgSettings);
    }
    if has(OPEN_ELSEWHERE) {
        return Some(Says::OpenElsewhere);
    }
    if has(DISK_FULL) {
        return Some(Says::DiskFull);
    }
    if has(CONVERSATION_GONE) || cause::is_conversation_missing(said) {
        return Some(Says::ConversationGone);
    }
    // Before the sign-in: a refusal may mention an account.
    if has(REFUSED) {
        return Some(Says::Refused);
    }
    if names_limit(&lowered) {
        return Some(Says::Limit);
    }
    if has(SIGNED_OUT) || says_401(&lowered) {
        return Some(Says::SignedOut);
    }
    if has(PASSING) || recovery::is_transient(said) {
        return Some(Says::Passing);
    }
    // The provider will not take this request, whatever is wrong with it.
    if lowered.contains("invalid_request_error") || lowered.contains("api error: 400") {
        return Some(Says::Refused);
    }
    None
}

/// Matched without any space: a terminal wraps the words anywhere. Newer versions say they
/// could not load the organization's settings; what those settings forbid is another matter.
fn says_org_settings(lowered: &str) -> bool {
    let joined: String = lowered.split_whitespace().collect();
    let letters: String = lowered.chars().filter(|c| c.is_alphanumeric()).collect();
    joined.contains("remotemanagedsettings")
        || ["couldntload", "couldnotload"]
            .iter()
            .any(|could| letters.contains(&format!("{could}yourorganizationssettings")))
}

/// The same of words from outside a member's run, such as 駕駛員's conversation.
pub(in crate::crew) fn is_org_settings(said: &str) -> bool {
    says_org_settings(&said.to_lowercase())
}

/// A refusal that passes may name the plan's limit only to say that it is not that.
fn names_limit(lowered: &str) -> bool {
    let named = lowered.replace(NOT_THE_PLANS, "");
    LIMIT.iter().any(|words| named.contains(words))
}

/// Whether `said`, of a failed turn, says that the plan's limit is used up.
pub(in crate::crew) fn is_limit(said: &str) -> bool {
    names_limit(&said.to_lowercase())
}

fn says_401(lowered: &str) -> bool {
    ["status 401", "http 401", "api error: 401", "(code 401)"]
        .iter()
        .any(|word| lowered.contains(word))
}

fn end(says: Says, said: &str, now: Timestamp) -> End {
    let detail = detail(said);
    match says {
        Says::VersionNotAllowed => End::Unavailable {
            problem: CrewProblem::VersionNotAllowed,
            detail,
        },
        Says::OrgSettings => End::Unavailable {
            problem: CrewProblem::OrgSettings,
            detail: ORG_SETTINGS_DETAIL.into(),
        },
        Says::OpenElsewhere => End::Exited {
            detail: OPEN_ELSEWHERE_DETAIL.into(),
        },
        Says::SignedOut => End::Unavailable {
            problem: CrewProblem::SignedOut,
            detail,
        },
        Says::Limit => End::Limit {
            until: reset_of(said, now, &jiff::tz::TimeZone::system()),
            detail,
        },
        Says::Refused => End::Refused {
            detail: telling(said, CONTEXT_FULL),
        },
        Says::ConversationGone => End::ConversationGone {
            detail: format!("its conversation could not be resumed: {detail}"),
        },
        Says::DiskFull => End::Exited {
            detail: telling(said, DISK_FULL),
        },
        Says::Passing => End::Transient { detail },
    }
}

/// A turn that failed with `said`.
pub(super) fn of_turn(said: &str) -> End {
    let now = Timestamp::now();
    match says(said) {
        Some(says) => end(says, said, now),
        None => End::Transient {
            detail: detail(said),
        },
    }
}

/// Whether a turn that failed with `said` may well go on as it is in a while.
pub(in crate::crew) fn passes(said: &str) -> bool {
    !said.trim().is_empty() && matches!(of_turn(said), End::Transient { .. })
}

/// A turn that ended well on one line that is really a sign-in, limit or refusal message in the
/// program's own words ("Not logged in · Please run /login"); `None` for an answer, also one
/// that only mentions such a thing.
pub(super) fn of_answer(said: &str) -> Option<End> {
    let said = said.trim();
    if said.lines().count() > 1 || said.chars().count() > MAX_LINE_CHARS {
        return None;
    }
    let lowered = said.to_lowercase();
    let is_own_words = [
        "not logged in",
        "invalid api key",
        "please run /login",
        "oauth token has expired",
        "oauth session expired",
        "authentication_error",
        "you've hit your",
        "you\u{2019}ve hit your",
        "usage limit reached",
        "limit reached \u{2219}",
        "limit reached \u{b7}",
        "out of extra usage",
        "appears to violate our usage policy",
        "flagged for possible cybersecurity",
        VERSION_REFUSED,
    ]
    .iter()
    .any(|phrase| lowered.contains(phrase))
        || [
            "api error",
            "you're out of usage credits",
            "your organization is out of usage credits",
            "the organization you're using is out of usage credits",
        ]
        .iter()
        .any(|start| lowered.starts_with(start));
    if !is_own_words {
        return None;
    }
    Some(of_turn(said))
}

/// A program that ended on its own with `status`, `said` being what it wrote to say why (its
/// errors, its last complaint). `has_started`: it had a conversation to go on with.
pub(super) fn of_exit(status: &str, said: &str, has_started: bool) -> End {
    let now = Timestamp::now();
    match says(said) {
        Some(says) => end(says, said, now),
        None => {
            let why = cause::reason(said);
            let detail = match why {
                Some(why) => format!("it ended ({status}): {why}"),
                None => format!("it ended ({status})"),
            };
            if has_started {
                End::Exited { detail }
            } else {
                End::CannotStart { detail }
            }
        }
    }
}

/// Whether a start that failed with these words may only have taken too long.
pub(in crate::crew) fn is_slow_start(detail: &str) -> bool {
    SLOW.iter().any(|words| detail.contains(words))
}

/// What kept a run from getting going: its worktree, Linux or program.
pub(super) fn of_start(said: &str) -> End {
    let now = Timestamp::now();
    match says(said).filter(|_| of_disk(said).is_none()) {
        Some(Says::Passing) | None => End::CannotStart {
            detail: detail(said),
        },
        Some(says) => end(says, said, now),
    }
}

/// A Codex turn's error as its app server says it: a code, when there is one, before the words.
pub(super) fn of_codex(message: &str, info: &Value, extra: &str) -> End {
    let said = if extra.is_empty() {
        message.to_owned()
    } else {
        format!("{message}\n{extra}")
    };
    let detail = detail(message);
    let code = info.as_str().or_else(|| {
        info.as_object()
            .and_then(|fields| fields.keys().next().map(String::as_str))
    });
    let status = info
        .as_object()
        .and_then(|fields| fields.values().next())
        .and_then(|fields| fields.get("httpStatusCode"))
        .and_then(Value::as_u64);
    match code {
        Some("usageLimitExceeded") => end(Says::Limit, &said, Timestamp::now()),
        Some("cyberPolicy" | "misalignmentPolicyViolation") => End::Refused { detail },
        Some("contextWindowExceeded") => End::Refused {
            detail: if has_any(&detail, CONTEXT_FULL) {
                detail
            } else {
                format!("{detail} (its context window is full)")
            },
        },
        Some("unauthorized") => End::Unavailable {
            problem: CrewProblem::SignedOut,
            detail,
        },
        _ if matches!(status, Some(401 | 403)) => End::Unavailable {
            problem: CrewProblem::SignedOut,
            detail,
        },
        Some(
            "serverOverloaded" | "rateLimitExceeded" | "internalServerError" | "flexUnavailable",
        ) => End::Transient { detail },
        _ => of_turn(&said),
    }
}

/// Whether `said` is Codex refusing a conversation that another process writes.
pub(super) fn is_open_elsewhere(said: &str) -> bool {
    has_any(said, OPEN_ELSEWHERE)
}

fn has_any(said: &str, words: &[&str]) -> bool {
    let lowered = said.to_lowercase();
    words.iter().any(|word| lowered.contains(word))
}

/// [`detail`], or when that leaves them out, the line that says one of `words`.
fn telling(said: &str, words: &[&str]) -> String {
    let shown = detail(said);
    if has_any(&shown, words) {
        return shown;
    }
    said.lines()
        .find(|line| has_any(line, words))
        .map_or(shown, detail)
}

/// The disk of a Linux the run needs is on its way to another place, or can't be reached: Claude
/// Manager's own words, which come before every program's. The folder they name may be called
/// anything, `/Volumes/login` too.
pub(super) fn of_disk(said: &str) -> Option<CrewStopCause> {
    if said.contains(disk_move::IN_PROGRESS) {
        Some(CrewStopCause::DiskMoving)
    } else if said.contains(Away::WORDS) {
        Some(CrewStopCause::DiskMissing)
    } else {
        None
    }
}

/// Why a task stopped, where the app has one sentence for it and a button that helps. A full
/// chat limit never stops one: it waits.
pub(in crate::crew) fn cause_of(reason: CrewStopReason, detail: &str) -> Option<CrewStopCause> {
    use CrewStopReason as Reason;
    let lowered = detail.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| lowered.contains(word));
    match reason {
        Reason::Quiet | Reason::ByLead | Reason::ByYou | Reason::ByPlugin | Reason::Update => None,
        Reason::Refused => has(CONTEXT_FULL).then_some(CrewStopCause::ContextFull),
        Reason::Exited | Reason::Error | Reason::CannotStart => {
            if let Some(cause) = of_disk(detail) {
                Some(cause)
            } else if detail.contains(NOT_MOUNTED) {
                Some(CrewStopCause::RecordsNotMounted)
            } else if has(OPEN_ELSEWHERE) {
                Some(CrewStopCause::OpenElsewhere)
            } else if says_org_settings(&lowered) {
                Some(CrewStopCause::OrgSettings)
            } else if has(OPEN_FILES) {
                Some(CrewStopCause::OpenFiles)
            } else if has(DISK_FULL) {
                Some(CrewStopCause::DiskFull)
            } else if has(CONTEXT_FULL) {
                Some(CrewStopCause::ContextFull)
            } else if has(SIGNED_OUT) || says_401(&lowered) {
                Some(CrewStopCause::SignedOut)
            } else {
                (reason == Reason::Error && has(NETWORK)).then_some(CrewStopCause::Network)
            }
        }
    }
}

/// Whether `said` refuses the service tier a Codex was asked for, rather than the work: the model
/// or the plan does not offer it, or this version does not know it.
pub(super) fn refuses_tier(said: &str) -> bool {
    let lowered = said.to_lowercase();
    ["service_tier", "service tier", "servicetier"]
        .iter()
        .any(|word| lowered.contains(word))
}

/// The words worth showing, in a line or two: an error's own message out of the JSON it may come
/// in, without control characters.
pub(super) fn detail(said: &str) -> String {
    let message = said
        .find('{')
        .and_then(|at| serde_json::from_str::<Value>(said[at..].trim()).ok())
        .and_then(|value| {
            let error = value.get("error").unwrap_or(&value);
            error.get("message")?.as_str().map(str::to_owned)
        });
    let text = message.as_deref().unwrap_or(said);
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .take(2)
        .collect();
    stream::clean(&lines.join(" "), MAX_DETAIL_CHARS)
}

/// When the limit in `said` resets, if it says so in a way that can be read; a clock time is on
/// `zone`'s clock unless it names its own.
fn reset_of(said: &str, now: Timestamp, zone: &jiff::tz::TimeZone) -> Option<Timestamp> {
    let reset = gemini_reset(said).or_else(|| cause::reset_time(said))?;
    let until = cause::limit_until(Some(&reset), now, zone);
    // What it falls back to when the words cannot be read.
    let unread = cause::limit_until(None, now, zone);
    // The words leave out the seconds (Codex drops them).
    (until != unread && until > now).then(|| until + jiff::SignedDuration::from_mins(1))
}

/// `Your quota will reset after 13h20m5s.`
fn gemini_reset(said: &str) -> Option<String> {
    let (_, after) = said.split_once("reset after ")?;
    let time = after.split_whitespace().next()?;
    Some(format!("in {}", time.trim_end_matches('.')))
}

#[cfg(test)]
#[path = "ends_tests.rs"]
mod tests;
