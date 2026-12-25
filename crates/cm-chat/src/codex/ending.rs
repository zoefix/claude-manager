//! How a turn ended, as the rows that close it, and what went wrong.

use std::collections::BTreeMap;

use cm_chat_proto::desktop::DesktopUsageLimit;
use cm_chat_proto::limits::cut_chars;
use cm_chat_proto::{FileChange, ItemBody, TurnEndReason, TurnTokens, notice};
use serde_json::Value;

use super::CodexRefusal;
use super::rows::Row;
use super::wire::{seconds, text};
use crate::conversation::limit::params_of;

/// The server's own words, as far as they are shown.
const MAX_WORDS: usize = 2000;

/// A used-up limit nothing more is known of.
const UNTOLD: DesktopUsageLimit = DesktopUsageLimit {
    window: None,
    resets_at: None,
};

/// Of the words the desktop knows a failed turn by (`turnErrors.ts`), those the server may use
/// itself.
const KNOWN_WORDS: [&str; 6] = [
    "not logged in",
    "overloaded",
    "internal server error",
    "request timed out",
    "connection refused",
    "connection closed",
];

/// Ways the server says that nobody is signed in, or no longer.
const SIGNED_OUT: [&str; 4] = [
    "not logged in",
    "sign in again",
    "authentication required",
    "401 unauthorized",
];

/// Why a turn failed, as its notice tells it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Failure {
    pub(crate) detail: String,
    /// A used-up limit ended it.
    pub(crate) limit: Option<DesktopUsageLimit>,
}

/// What only the running conversation knows of a turn that ends.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Heard {
    /// What the used-up limit is and when it is over, as `account/rateLimits/updated` told.
    pub(crate) limit: Option<DesktopUsageLimit>,
    pub(crate) tokens: Option<TurnTokens>,
    /// Somebody here asked it to stop.
    pub(crate) is_stopped: bool,
    /// Commands that go on after a stop.
    pub(crate) left_running: usize,
    /// It was stopped only so that the person's message goes at once.
    pub(crate) is_for_person: bool,
}

/// `error`: `{message, codexErrorInfo, additionalDetails}`.
pub(crate) fn failure_of(error: &Value, heard: Option<&DesktopUsageLimit>) -> Failure {
    let cause = Cause::of(error);
    let said = words_of(error, cause.name);
    if cause.name == "usageLimitExceeded" {
        let told = heard.filter(|_| is_own_window(&said)).cloned();
        return Failure {
            detail: shown(&said),
            limit: Some(told.unwrap_or(UNTOLD)),
        };
    }
    let detail = match cause.kind(&said) {
        Some(kind) => format!("{kind} · {said}"),
        None => said,
    };
    Failure {
        detail: shown(&detail),
        limit: None,
    }
}

/// How an official turn that is over ended: `completed`, `interrupted` or `failed`.
pub(crate) fn reason_of(turn: &Value) -> TurnEndReason {
    match text(turn, "status") {
        Some("interrupted") => TurnEndReason::Stopped,
        Some("failed") => TurnEndReason::Error,
        _ => TurnEndReason::Done,
    }
}

/// An interrupted turn without an end is none that somebody stopped: the server died on it, or,
/// for a moment, it has yet to begin.
pub(crate) fn is_unended(turn: &Value) -> bool {
    text(turn, "status") == Some("interrupted") && seconds(turn, "completedAt").is_none()
}

/// The rows that close an official turn that is over: its notice, if any, then the end itself.
/// The same from a `turn/completed` as from history, but for what `heard` adds.
pub(crate) fn end_rows(turn: &Value, files: Vec<FileChange>, heard: &Heard) -> Vec<Row> {
    let reason = reason_of(turn);
    let said = match reason {
        TurnEndReason::Error => Some(failed(turn, heard)),
        TurnEndReason::Stopped if is_unended(turn) && !heard.is_stopped => Some(cut_off()),
        TurnEndReason::Stopped => Some(stopped(heard)),
        TurnEndReason::Done | TurnEndReason::Unknown => None,
    };
    let end = ItemBody::TurnEnd {
        reason,
        files,
        duration_ms: duration_of(turn),
        tokens: heard.tokens,
        cost_usd: None,
    };
    let id = text(turn, "id").unwrap_or_default();
    let at = seconds(turn, "completedAt");
    said.map(|body| ("notice", body))
        .into_iter()
        .chain([("end", end)])
        .map(|(kind, body)| Row {
            id: format!("{kind}-{id}"),
            at,
            body,
            full: None,
            reference: None,
        })
        .collect()
}

/// Why the server did not open the conversation: the error it answered `thread/start`,
/// `thread/resume` or `thread/fork` with.
pub(crate) fn refusal_of(error: &Value) -> CodexRefusal {
    let said = shown(text(error, "message").unwrap_or_default().trim());
    let data = error.get("data").unwrap_or(&Value::Null);
    let has_to_sign_in = text(data, "action") == Some("relogin");
    if has_to_sign_in || Cause::of(data).is_signed_out() {
        return CodexRefusal::SignedOut;
    }
    // What a workspace sets for its members comes over the network: no file is broken.
    let is_fetched = text(data, "reason") == Some("cloudConfigBundle");
    if said.starts_with("failed to load configuration") && !is_fetched {
        return CodexRefusal::SettingsBroken(said);
    }
    if has_any(&said, &SIGNED_OUT) {
        return CodexRefusal::SignedOut;
    }
    if said.contains("already has an active writer") {
        return CodexRefusal::BusyElsewhere(said);
    }
    absence(&said).unwrap_or(CodexRefusal::ServerFailed(said))
}

/// Whether the server says that it has the conversation in its archive, or not at all. All that
/// it says of a conversation has the code of any bad request, and no kind: only the words tell.
fn absence(said: &str) -> Option<CodexRefusal> {
    if said.starts_with("session ") && said.contains(" is archived") {
        return Some(CodexRefusal::Archived);
    }
    let has_no_file = said.starts_with("no ") && said.contains("rollout found for thread id");
    (has_no_file || said.starts_with("thread not loaded: ")).then_some(CodexRefusal::Missing)
}

/// Whether the server lets go of the conversation at this moment, as it does once nobody has had
/// it open for a while: it opens it again a little later. Only the words tell this, too.
pub(crate) fn is_letting_go(error: &Value) -> bool {
    text(error, "message").is_some_and(|said| said.contains(" is closing; retry "))
}

/// Whether the server keeps a conversation it was told to delete: another was forked from it,
/// and has its past from there. Only the words tell this, too.
pub fn is_needed_by_forks(error: &Value) -> bool {
    text(error, "message").is_some_and(|said| said.contains("forked history still references it"))
}

/// The turn that runs takes nothing more, neither a message nor a new turn: the server compacts
/// or reviews. What was sent waits.
pub(crate) fn is_not_steerable(error: &Value) -> bool {
    let data = error.get("data").unwrap_or(&Value::Null);
    Cause::of(data).name == "activeTurnNotSteerable"
        || text(error, "message").is_some_and(|said| said.contains("ActiveTurnNotSteerable"))
}

/// What the server calls the trouble, `codexErrorInfo`: a name alone, or with what it knows.
struct Cause<'a> {
    /// Empty where it says none.
    name: &'a str,
    /// The HTTP status the model's service answered with.
    status: Option<u64>,
}

impl<'a> Cause<'a> {
    fn of(error: &'a Value) -> Self {
        let info = error.get("codexErrorInfo").unwrap_or(&Value::Null);
        let told = info.as_object().and_then(|fields| fields.iter().next());
        let name = told.map(|(name, _)| name.as_str()).or(info.as_str());
        Self {
            name: name.unwrap_or_default(),
            status: told.and_then(|(_, more)| more.get("httpStatusCode")?.as_u64()),
        }
    }

    fn is_signed_out(&self) -> bool {
        self.name == "unauthorized" || self.status == Some(401)
    }

    /// What to put before the server's words so that the desktop knows the kind of trouble: it
    /// goes by Claude Code's words for it (`turnErrors.ts`). None where it knows the server's
    /// already, or shows them as they are.
    fn kind(&self, said: &str) -> Option<String> {
        if has_any(said, &KNOWN_WORDS) {
            return None;
        }
        let kind = match (self.name, self.status) {
            _ if self.is_signed_out() => "API Error: 401",
            ("rateLimitExceeded", _) | (_, Some(429)) => "API Error: 429",
            (_, Some(status @ 500..=599)) => return Some(format!("API Error: {status}")),
            ("serverOverloaded" | "flexUnavailable" | "policyCapacityUnavailable", _) => {
                "Overloaded"
            }
            ("internalServerError", _) => "Internal server error",
            ("contextWindowExceeded", _) => "Prompt is too long",
            (
                "httpConnectionFailed"
                | "responseStreamConnectionFailed"
                | "responseStreamDisconnected",
                None,
            ) => "Connection lost",
            _ if said.starts_with("stream disconnected before completion") => "Connection lost",
            _ => return None,
        };
        Some(kind.to_owned())
    }
}

/// The server's words for `error`, whatever part of it has some; else its `name` for it.
fn words_of(error: &Value, name: &str) -> String {
    let given = |key| {
        text(error, key)
            .map(str::trim)
            .filter(|words| !words.is_empty())
    };
    let message = given("message").or_else(|| given("additionalDetails"));
    let Some(message) = message else {
        return name.to_owned();
    };
    said_in(message).unwrap_or_else(|| message.to_owned())
}

/// The words inside `message` where it is the raw answer of the model's service.
fn said_in(message: &str) -> Option<String> {
    let answer: Value = serde_json::from_str(message).ok()?;
    let said = answer.pointer("/error/message")?.as_str()?.trim();
    (!said.is_empty()).then(|| said.to_owned())
}

/// Whether the words are those of the account's own window, which is over by itself. By the same
/// name the server says that the plan is without Codex, that the credits ran out, that a
/// workspace set a cap, or that one model's own limit is used up.
fn is_own_window(said: &str) -> bool {
    let said = said.replace('\u{2019}', "'").to_lowercase();
    said.strip_prefix("you've hit your usage limit")
        .is_some_and(|rest| !rest.starts_with(" for "))
}

fn has_any(said: &str, phrases: &[&str]) -> bool {
    let said = said.to_lowercase();
    phrases.iter().any(|phrase| said.contains(phrase))
}

fn shown(words: &str) -> String {
    cut_chars(words, MAX_WORDS).to_owned()
}

fn failed(turn: &Value, heard: &Heard) -> ItemBody {
    let error = turn.get("error").unwrap_or(&Value::Null);
    let failure = failure_of(error, heard.limit.as_ref());
    let mut params = BTreeMap::from([(notice::DETAIL.to_owned(), failure.detail)]);
    params.extend(failure.limit.iter().flat_map(params_of));
    ItemBody::Notice {
        code: notice::TURN_ERROR.to_owned(),
        params,
    }
}

/// As a Claude conversation says it of a turn that ended with what it ran on.
fn cut_off() -> ItemBody {
    ItemBody::Notice {
        code: notice::TURN_INTERRUPTED.to_owned(),
        params: BTreeMap::new(),
    }
}

fn stopped(heard: &Heard) -> ItemBody {
    if heard.is_for_person {
        return ItemBody::Notice {
            code: notice::TURN_STOPPED_FOR_PERSON.to_owned(),
            params: BTreeMap::new(),
        };
    }
    let left = (heard.left_running > 0).then(|| heard.left_running.to_string());
    ItemBody::Notice {
        code: notice::TURN_STOPPED.to_owned(),
        params: left
            .map(|tasks| (notice::TASKS.to_owned(), tasks))
            .into_iter()
            .collect(),
    }
}

fn duration_of(turn: &Value) -> Option<u32> {
    let millis = turn.get("durationMs")?.as_u64()?;
    Some(u32::try_from(millis).unwrap_or(u32::MAX))
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::Timestamp;
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    const WINDOW_USED_UP: &str = "You’ve hit your usage limit. Upgrade to Pro (https://chatgpt.com/explore/pro), visit https://chatgpt.com/settings/usage to purchase more credits or try again at 8:28 PM.";
    const SIGN_IN_OVER: &str = "Your access token could not be refreshed because your refresh token has expired. Please log out and sign in again.";

    fn error(info: &Value, message: &str) -> Value {
        json!({
            "message": message,
            "codexErrorInfo": info,
            "additionalDetails": null,
            "misalignment": null,
        })
    }

    fn detail(info: &Value, message: &str) -> String {
        failure_of(&error(info, message), None).detail
    }

    fn five_hours() -> DesktopUsageLimit {
        DesktopUsageLimit {
            window: Some("five_hour".to_owned()),
            resets_at: Timestamp::from_second(1_798_025_311).ok(),
        }
    }

    #[test]
    fn begins_with_words_the_desktop_knows_the_trouble_by() {
        for (info, message, kind) in [
            (
                json!({ "httpConnectionFailed": { "httpStatusCode": 401 } }),
                "unexpected status 401 Unauthorized: made up by the test bed, url: http://127.0.0.1:8123/v1/responses",
                "API Error: 401",
            ),
            (json!("unauthorized"), SIGN_IN_OVER, "API Error: 401"),
            (
                json!({ "responseTooManyFailedAttempts": { "httpStatusCode": 429 } }),
                "exceeded retry limit, last status: 429 Too Many Requests. Try again later. If this keeps happening, check your provider's rate limits.",
                "API Error: 429",
            ),
            (
                json!({ "responseTooManyFailedAttempts": { "httpStatusCode": 503 } }),
                "exceeded retry limit, last status: 503 Service Unavailable",
                "API Error: 503",
            ),
            (
                json!("serverOverloaded"),
                "Selected model is at capacity. Please try a different model.",
                "Overloaded",
            ),
            (
                json!("internalServerError"),
                "We’re currently experiencing high demand, which may cause temporary errors.",
                "Internal server error",
            ),
            (
                json!("contextWindowExceeded"),
                "Codex ran out of room in the model's context window. Start a new thread or clear earlier history before retrying.",
                "Prompt is too long",
            ),
            (
                json!("other"),
                "stream disconnected before completion: stream closed before response.completed",
                "Connection lost",
            ),
            (
                json!({ "responseStreamDisconnected": { "httpStatusCode": null } }),
                "Connection failed: error sending request",
                "Connection lost",
            ),
        ] {
            assert_eq!(detail(&info, message), format!("{kind} · {message}"));
        }
    }

    #[test]
    fn leaves_the_servers_words_as_they_are_where_they_say_it() {
        for (info, message) in [
            (json!("cyberPolicy"), "This request was blocked"),
            (json!("modelNotFound"), "made up by the test bed"),
            (
                json!("other"),
                "Invalid prompt: we've limited access to this content",
            ),
            (
                json!("other"),
                "Incomplete response returned, reason: max_output_tokens",
            ),
            (
                json!({ "httpConnectionFailed": { "httpStatusCode": 403 } }),
                "unexpected status 403 Forbidden",
            ),
            // The desktop knows these by themselves.
            (json!("serverOverloaded"), "Our servers are overloaded"),
            (json!("unauthorized"), "Not logged in"),
        ] {
            let failure = failure_of(&error(&info, message), Some(&five_hours()));
            assert_eq!(failure.detail, message);
            assert_eq!(failure.limit, None, "{message}");
        }
    }

    #[test]
    fn finds_the_words_wherever_they_are() {
        let raw = "{\"error\": {\"message\": \"made up by the test bed\", \"type\": \"invalid_request_error\"}}";
        assert_eq!(detail(&json!("other"), raw), "made up by the test bed");
        let bare = "{\"error\": {}}";
        assert_eq!(detail(&json!("other"), bare), bare);

        let mut beside = error(&json!("other"), " ");
        beside["additionalDetails"] = json!("made up by the test bed");
        assert_eq!(failure_of(&beside, None).detail, "made up by the test bed");

        assert_eq!(detail(&json!("badRequest"), ""), "badRequest");
        for nothing in [Value::Null, json!({}), json!([1]), json!("text")] {
            assert_eq!(failure_of(&nothing, None).detail, "");
        }
    }

    #[test]
    fn cuts_long_words_between_characters() {
        let long = "字".repeat(MAX_WORDS + 1);
        assert_eq!(
            detail(&json!("other"), &long),
            "字".repeat(MAX_WORDS),
            "the words alone"
        );
        let begun = detail(&json!("serverOverloaded"), &long);
        assert!(begun.starts_with("Overloaded · 字"));
        assert_eq!(begun.chars().count(), MAX_WORDS);
    }

    #[test]
    fn a_used_up_window_says_which_and_until_when() {
        let error = error(&json!("usageLimitExceeded"), WINDOW_USED_UP);
        let failure = failure_of(&error, Some(&five_hours()));
        assert_eq!(failure.detail, WINDOW_USED_UP);
        assert_eq!(failure.limit, Some(five_hours()));
        assert_eq!(failure_of(&error, None).limit, Some(UNTOLD));
    }

    #[test]
    fn what_is_not_over_by_itself_borrows_no_time_from_a_window() {
        for message in [
            "To use Codex with your ChatGPT plan, upgrade to Plus: https://chatgpt.com/explore/plus.",
            "Quota exceeded. Check your plan and billing details.",
            "Your workspace is out of credits. Add credits to continue.",
            "You’ve hit your usage limit for codex_other. Switch to another model now, or try again at 11:51 PM.",
        ] {
            let error = error(&json!("usageLimitExceeded"), message);
            let failure = failure_of(&error, Some(&five_hours()));
            assert_eq!(failure.detail, message);
            assert_eq!(failure.limit, Some(UNTOLD), "{message}");
        }
    }

    fn turn(status: &str, error: &Value) -> Value {
        json!({
            "id": "01a2",
            "clientTurnId": null,
            "rootTurnId": "01a2",
            "items": [],
            "itemsView": "notLoaded",
            "status": status,
            "error": error,
            "startedAt": 1_798_021_712,
            "completedAt": 1_798_021_713,
            "durationMs": 66,
        })
    }

    /// The rows as (id, time, code and what it says), the end's own but for its reason.
    fn told(rows: &[Row]) -> Vec<(&str, Option<i64>, String)> {
        rows.iter()
            .map(|row| {
                let body = match &row.body {
                    ItemBody::Notice { code, params } => format!("{code} {params:?}"),
                    ItemBody::TurnEnd { reason, .. } => format!("{reason:?}"),
                    other => format!("{other:?}"),
                };
                let at = row.at.map(|at| at.as_second());
                (row.id.as_str(), at, body)
            })
            .collect()
    }

    #[test]
    fn a_turn_that_went_through_ends_without_a_word() {
        let files = vec![FileChange {
            path: "/home/lab/work/one.txt".to_owned(),
            added: 1,
            removed: 1,
            is_created: false,
        }];
        let tokens = TurnTokens {
            input: 11,
            output: 7,
            cache_read: 0,
            cache_write: 0,
        };
        let heard = Heard {
            tokens: Some(tokens),
            ..Heard::default()
        };
        let rows = end_rows(&turn("completed", &Value::Null), files.clone(), &heard);
        assert_eq!(
            rows,
            [Row {
                id: "end-01a2".to_owned(),
                at: Timestamp::from_second(1_798_021_713).ok(),
                body: ItemBody::TurnEnd {
                    reason: TurnEndReason::Done,
                    files,
                    duration_ms: Some(66),
                    tokens: Some(tokens),
                    cost_usd: None,
                },
                full: None,
                reference: None,
            }]
        );
    }

    #[test]
    fn a_failed_turn_says_why_before_it_ends() {
        let limit = turn("failed", &error(&json!("usageLimitExceeded"), "Used up"));
        let heard = Heard::default();
        assert_eq!(
            told(&end_rows(&limit, Vec::new(), &heard)),
            [
                (
                    "notice-01a2",
                    Some(1_798_021_713),
                    r#"turn_error {"detail": "Used up", "kind": "usage_limit"}"#.to_owned()
                ),
                ("end-01a2", Some(1_798_021_713), "Error".to_owned()),
            ]
        );
    }

    #[test]
    fn a_window_heard_of_goes_into_the_notice() {
        let limit = turn(
            "failed",
            &error(&json!("usageLimitExceeded"), WINDOW_USED_UP),
        );
        let heard = Heard {
            limit: Some(five_hours()),
            ..Heard::default()
        };
        let rows = end_rows(&limit, Vec::new(), &heard);
        let Some(ItemBody::Notice { params, .. }) = rows.first().map(|row| &row.body) else {
            panic!("no notice: {rows:?}");
        };
        assert_eq!(params["window"], "five_hour");
        assert_eq!(params["resetsAt"], "2026-12-23T11:28:31Z");
    }

    #[test]
    fn a_stopped_turn_says_what_goes_on() {
        let stopped = turn("interrupted", &Value::Null);
        let codes = |heard: &Heard| -> Vec<String> {
            told(&end_rows(&stopped, Vec::new(), heard))
                .into_iter()
                .map(|(.., said)| said)
                .collect()
        };
        assert_eq!(codes(&Heard::default()), ["turn_stopped {}", "Stopped"]);
        let mut heard = Heard {
            left_running: 2,
            ..Heard::default()
        };
        assert_eq!(codes(&heard), [r#"turn_stopped {"tasks": "2"}"#, "Stopped"]);
        heard.is_for_person = true;
        assert_eq!(codes(&heard), ["turn_stopped_for_person {}", "Stopped"]);
    }

    #[test]
    fn a_turn_nobody_stopped_was_cut_off() {
        let mut unended = turn("interrupted", &Value::Null);
        unended["completedAt"] = Value::Null;
        for (is_stopped, code) in [(false, "turn_interrupted {}"), (true, "turn_stopped {}")] {
            let heard = Heard {
                is_stopped,
                ..Heard::default()
            };
            let rows = end_rows(&unended, Vec::new(), &heard);
            let said: Vec<String> = told(&rows).into_iter().map(|(.., said)| said).collect();
            assert_eq!(said, [code, "Stopped"]);
        }
    }

    #[test]
    fn a_turn_the_server_died_on_has_no_end_of_its_own() {
        let mut cut_short = turn("interrupted", &Value::Null);
        cut_short["completedAt"] = Value::Null;
        for (given, expected) in [
            (Value::Null, None),
            (json!(-5), None),
            (json!("66"), None),
            (json!(5_000_000_000_u64), Some(u32::MAX)),
        ] {
            cut_short["durationMs"] = given;
            let rows = end_rows(&cut_short, Vec::new(), &Heard::default());
            assert!(rows.iter().all(|row| row.at.is_none()));
            let ends: Vec<Option<u32>> = rows
                .iter()
                .filter_map(|row| match &row.body {
                    ItemBody::TurnEnd { duration_ms, .. } => Some(*duration_ms),
                    _ => None,
                })
                .collect();
            assert_eq!(ends, [expected]);
        }
    }

    #[test]
    fn takes_an_end_it_does_not_know_for_a_good_one() {
        for odd in [
            json!({ "status": "new" }),
            json!({ "status": 3 }),
            Value::Null,
        ] {
            assert_eq!(reason_of(&odd), TurnEndReason::Done);
            assert_eq!(end_rows(&odd, Vec::new(), &Heard::default()).len(), 1);
        }
    }

    #[test]
    fn tells_a_broken_settings_file_from_an_account_that_is_signed_out() {
        let broken = "failed to load configuration: /home/lab/.codex/config.toml:1:6: key with no value, expected `=`";
        assert_eq!(
            refusal_of(&json!({ "code": -32600, "message": broken })),
            CodexRefusal::SettingsBroken(broken.to_owned())
        );
        // A workspace's sign-in that ran out: its own settings could not be fetched.
        let over = json!({
            "code": -32600,
            "message": format!("failed to load configuration: {SIGN_IN_OVER}"),
            "data": {
                "reason": "cloudConfigBundle",
                "errorCode": "Auth",
                "detail": SIGN_IN_OVER,
                "statusCode": 401,
                "action": "relogin",
            },
        });
        assert_eq!(refusal_of(&over), CodexRefusal::SignedOut);
        for error in [
            json!({ "code": -32600, "message": SIGN_IN_OVER }),
            json!({ "code": -32600, "message": "Not logged in" }),
            json!({ "code": -32603, "message": "no", "data": { "codexErrorInfo": "unauthorized" } }),
        ] {
            assert_eq!(refusal_of(&error), CodexRefusal::SignedOut, "{error}");
        }
    }

    #[test]
    fn a_workspaces_settings_that_do_not_come_are_no_broken_file() {
        let message = "failed to load configuration: Failed to load cloud config bundle (workspace-managed policies).";
        let error = json!({
            "code": -32600,
            "message": message,
            "data": {
                "reason": "cloudConfigBundle",
                "errorCode": "RequestFailed",
                "detail": "Failed to load cloud config bundle (workspace-managed policies).",
                "statusCode": 500,
            },
        });
        assert_eq!(
            refusal_of(&error),
            CodexRefusal::ServerFailed(message.to_owned())
        );
    }

    #[test]
    fn gives_any_other_refusal_in_the_servers_words() {
        let message = "invalid cursor: 01a2";
        assert_eq!(
            refusal_of(&json!({ "code": -32600, "message": message })),
            CodexRefusal::ServerFailed(message.to_owned())
        );
        for odd in [Value::Null, json!({ "message": 3 }), json!("text")] {
            assert_eq!(refusal_of(&odd), CodexRefusal::ServerFailed(String::new()));
        }
    }

    #[test]
    fn knows_a_conversation_that_is_archived_or_gone_by_the_words_for_it() {
        const ID: &str = "01a2a5b0-1dad-7f70-a177-de70cc159190";
        let refusal = |said: String| refusal_of(&json!({ "code": -32600, "message": said }));
        assert_eq!(
            refusal(format!(
                "session {ID} is archived. Run `codex unarchive {ID}` to unarchive it first."
            )),
            CodexRefusal::Archived
        );
        for gone in [
            format!("no rollout found for thread id {ID}"),
            format!("no archived rollout found for thread id {ID}"),
            format!("thread not loaded: {ID}"),
        ] {
            assert_eq!(refusal(gone.clone()), CodexRefusal::Missing, "{gone}");
        }
        for other in [
            format!("cannot delete thread {ID}: forked history still references it"),
            "no model is archived".to_owned(),
        ] {
            assert_eq!(refusal(other.clone()), CodexRefusal::ServerFailed(other));
        }
    }

    #[test]
    fn knows_a_conversation_that_a_terminal_is_at_work_in() {
        let said = "thread 01a2a5b0-1dad-7f70-a177-de70cc159190 already has an active writer";
        assert_eq!(
            refusal_of(&json!({ "code": -32600, "message": said })),
            CodexRefusal::BusyElsewhere(said.to_owned())
        );
    }

    #[test]
    fn knows_a_conversation_that_others_were_forked_from() {
        const ID: &str = "01a2a5b0-1dad-7f70-a177-de70cc159190";
        let is_needed = |said: String| is_needed_by_forks(&json!({ "message": said }));
        assert!(is_needed(format!(
            "cannot delete thread {ID}: forked history still references it"
        )));
        assert!(!is_needed(format!("no rollout found for thread id {ID}")));
        assert!(!is_needed_by_forks(&json!({ "code": -32600 })));
    }

    #[test]
    fn knows_a_turn_that_takes_no_message_by_both_its_answers() {
        let steer = json!({
            "code": -32600,
            "data": {
                "message": "cannot steer a compact turn",
                "codexErrorInfo": { "activeTurnNotSteerable": { "turnKind": "compact" } },
                "additionalDetails": null,
                "misalignment": null,
            },
            "message": "cannot steer a compact turn",
        });
        assert!(is_not_steerable(&steer));
        let start = json!({
            "code": -32603,
            "message": "failed to submit turn input: ActiveTurnNotSteerable { turn_kind: Compact }",
        });
        assert!(is_not_steerable(&start));
        for other in [
            json!({ "code": -32600, "message": "no active turn to steer" }),
            json!({ "code": -32600, "data": { "codexErrorInfo": "other" }, "message": "no" }),
            Value::Null,
        ] {
            assert!(!is_not_steerable(&other), "{other}");
        }
    }
}
