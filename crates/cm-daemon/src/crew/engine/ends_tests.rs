use cm_proto::{CrewStopCause, CrewStopReason};
use serde_json::json;

use super::super::Start;
use super::*;

/// Claude Code's words where the service itself holds requests back for a moment.
const PASSING_LIMIT: &str = "API Error: Server is temporarily limiting requests (not your usage \
     limit) · Number of request tokens has exceeded your per-minute rate limit";

/// One letter for what an end is, for the tables below.
fn kind(end: &End) -> &'static str {
    match end {
        End::Stopped => "stopped",
        End::Paused => "paused",
        End::Limit { .. } => "limit",
        End::Unavailable { problem, .. } => match problem {
            CrewProblem::SignedOut => "signed out",
            CrewProblem::VersionNotAllowed => "version",
            CrewProblem::NeedsAuthorization => "authorization",
            CrewProblem::ProgramMissing => "program",
            CrewProblem::CannotStart => "unavailable",
            CrewProblem::OrgSettings => "organization settings",
        },
        End::Refused { .. } => "refused",
        End::ChatsFull => "chats full",
        End::Transient { .. } => "transient",
        End::CannotStart { .. } => "cannot start",
        End::ConversationGone { .. } => "gone",
        End::Anew { .. } => "anew",
        End::Exited { .. } => "exited",
    }
}

#[test]
fn a_failed_turns_words_say_why() {
    let table: &[(&str, &str)] = &[
        // From feedback.
        (
            "NOT_FOUND (code 404): Requested entity was not found",
            "transient",
        ),
        (
            "This content was flagged for possible cybersecurity risk",
            "refused",
        ),
        (
            "Your access token could not be refreshed because you have since logged out or signed \
             in to another account. Please sign in again.",
            "signed out",
        ),
        ("Codex is not signed in on this computer", "signed out"),
        (
            "You've hit your usage limit. Upgrade to Pro or try again at Dec 2nd, 2099 1:31 AM.",
            "limit",
        ),
        (
            "Error: Claude Code 2.1.332 is newer than the maximum version (2.1.300) allowed by \
             your organization.",
            "version",
        ),
        ("git worktree took longer than a minute", "transient"),
        (
            "preparing the worktree takes longer than a minute",
            "transient",
        ),
        // Claude Code.
        ("Invalid API key · Please run /login", "signed out"),
        (
            "Failed to authenticate: OAuth session expired and could not be refreshed",
            "signed out",
        ),
        (
            "API Error: 401 {\"type\":\"error\",\"error\":{\"type\":\"authentication_error\"}}",
            "signed out",
        ),
        ("5-hour limit reached ∙ resets 7pm (Asia/Taipei)", "limit"),
        ("Claude AI usage limit reached|1700000000", "limit"),
        (
            "You've hit your weekly limit · resets Nov 24, 9am (Asia/Taipei)",
            "limit",
        ),
        (
            "You\u{2019}ve hit your Opus limit · resets Mon 9am · progress saved",
            "limit",
        ),
        ("Credit balance is too low", "limit"),
        (
            "You're out of usage credits. /model to switch models.",
            "limit",
        ),
        (
            "Your organization is out of usage credits. Contact your admin to add more.",
            "limit",
        ),
        (
            "The organization you're using is out of usage credits for Claude Code",
            "limit",
        ),
        ("API Error: Rate limit exceeded", "transient"),
        (
            "API Error: 429 {\"type\":\"error\",\"error\":{\"type\":\"rate_limit_error\"}}",
            "transient",
        ),
        // It names the plan's limit to say that it is not that.
        (PASSING_LIMIT, "transient"),
        (
            "API Error: Server is temporarily limiting requests (not your usage limit)",
            "transient",
        ),
        ("API Error: 529 Overloaded", "transient"),
        ("API Error: 500 Internal server error", "transient"),
        ("Unable to verify organization", "transient"),
        ("socket hang up", "transient"),
        (
            "API Error: Claude Code is unable to respond to this request, which appears to \
             violate our Usage Policy (https://www.anthropic.com/legal/aup).",
            "refused",
        ),
        ("Prompt is too long", "refused"),
        (
            "API Error: 400 {\"type\":\"error\",\"error\":{\"type\":\"invalid_request_error\",\
             \"message\":\"tools: too many\"}}",
            "refused",
        ),
        (
            "API Error: 400 messages.1.content.0: Invalid `signature` in `thinking` block",
            "gone",
        ),
        (
            "No conversation found with session ID: 2b3c4d5e-0000-4000-8000-000000000000",
            "gone",
        ),
        ("Error: ENOSPC: no space left on device, write", "exited"),
        // Codex.
        ("Error: 401 Unauthorized: run `codex login`", "signed out"),
        (
            "You've hit your usage limit. Upgrade to Pro or try again in 2 days 3 hours.",
            "limit",
        ),
        (
            "stream disconnected before completion: Connection reset by peer",
            "transient",
        ),
        (
            "{\"error\": {\"message\": \"The 'gpt-5.5' model is not supported when using Codex with a \
             ChatGPT account.\", \"code\": \"model_not_found\"}}",
            "refused",
        ),
        (
            "Selected model is at capacity. Please try a different model.",
            "transient",
        ),
        (
            "no rollout found for thread id 01a235a9-0000-7502-a2e1-e5c40098a081",
            "gone",
        ),
        // Antigravity, Gemini, the catalog's CLIs.
        (
            "Individual quota reached. Please upgrade your subscription to increase your limits. \
             Resets in 127h14m10s.",
            "limit",
        ),
        ("RESOURCE_EXHAUSTED (code 429): try again", "transient"),
        (
            "UNAVAILABLE (code 503): The model is overloaded.",
            "transient",
        ),
        (
            "You have exhausted your capacity on this model. Your quota will reset after 3h20m.",
            "limit",
        ),
        ("Please set an Auth method in your settings", "signed out"),
        (
            "Error: no providers configured - please run 'crush' to set up a provider",
            "signed out",
        ),
        // Not recognized: it may pass.
        ("TypeError: x is undefined", "transient"),
        ("", "transient"),
    ];
    for (said, expected) in table {
        assert_eq!(kind(&of_turn(said)), *expected, "{said}");
    }
}

#[test]
fn a_one_line_answer_that_only_mentions_such_things_is_an_answer() {
    for answer in [
        "Added rate limiting to the login endpoint.",
        "Fixed the usage limit banner and the /login page.",
        "The page now says when you're out of usage credits.",
        "The banner shows when the organization you're using is out of usage credits.",
        "The test failed at line 429.",
        "Done.",
    ] {
        assert_eq!(of_answer(answer), None, "{answer}");
    }
    let long = format!("Not logged in. {}", "x".repeat(400));
    assert_eq!(of_answer(&long), None);
    assert_eq!(of_answer("Not logged in\n\nis what the page said."), None);
    for (said, expected) in [
        ("Not logged in · Please run /login", "signed out"),
        ("You've hit your weekly limit · resets Mon 9am", "limit"),
        (
            "You're out of usage credits. /model to switch models.",
            "limit",
        ),
        (
            "Your organization is out of usage credits. Contact your admin to add more.",
            "limit",
        ),
        (
            "The organization you're using is out of usage credits for Claude Code",
            "limit",
        ),
        (
            "API Error: Claude Code is unable to respond to this request, which appears to violate \
             our Usage Policy",
            "refused",
        ),
        ("API Error: 529 Overloaded", "transient"),
        (PASSING_LIMIT, "transient"),
        (
            "Claude Code 2.1.332 is newer than the maximum version: 2.1.30.",
            "version",
        ),
    ] {
        assert_eq!(of_answer(said).as_ref().map(kind), Some(expected), "{said}");
    }
}

#[test]
fn a_limit_says_until_when_if_its_words_do() {
    let zone = jiff::tz::TimeZone::get("Asia/Taipei").unwrap();
    // 2026-12-01 10:00 in Taipei.
    let now: Timestamp = "2026-12-01T02:00:00Z".parse().unwrap();
    for (said, until) in [
        (
            "You\u{2019}ve hit your usage limit. Visit https://chatgpt.com/settings/usage to \
             purchase more credits or try again at Dec 2nd, 2026 1:31 AM.",
            Some("2026-12-01T17:32:00Z"),
        ),
        (
            "You've hit your usage limit. Upgrade to Pro or try again in 2 days 3 hours.",
            Some("2026-12-03T05:01:00Z"),
        ),
        (
            "5-hour limit reached ∙ resets 7pm (Asia/Taipei)",
            Some("2026-12-01T11:01:00Z"),
        ),
        (
            "Your quota will reset after 3h20m. You have exhausted your capacity on this model.",
            Some("2026-12-01T05:21:00Z"),
        ),
        (
            "Individual quota reached. Resets in 2h.",
            Some("2026-12-01T04:01:00Z"),
        ),
        ("usage limit reached, resets soon", None),
        ("You've hit your usage limit.", None),
        // Already over: nothing to wait for.
        ("Claude AI usage limit reached|1700000000", None),
    ] {
        assert_eq!(
            reset_of(said, now, &zone).map(|until| until.to_string()),
            until.map(str::to_owned),
            "{said}"
        );
    }
}

#[test]
fn a_program_that_ended_says_why_when_it_did() {
    assert_eq!(
        kind(&of_exit("exit code 1", "Error: 401 Unauthorized", true)),
        "signed out"
    );
    assert_eq!(
        of_exit("exit code 139", "\nSegmentation fault\nmore", true),
        End::Exited {
            detail: "it ended (exit code 139): Segmentation fault".into()
        }
    );
    assert_eq!(
        of_exit("exit code 0", "", false),
        End::CannotStart {
            detail: "it ended (exit code 0)".into()
        }
    );
    assert_eq!(
        of_start("the folder is not shared with Lucky"),
        End::CannotStart {
            detail: "the folder is not shared with Lucky".into()
        }
    );
    assert_eq!(
        of_start(NOT_MOUNTED),
        End::CannotStart {
            detail: NOT_MOUNTED.into()
        }
    );
    assert_eq!(
        kind(&of_start("git worktree took longer than 10 minutes")),
        "cannot start"
    );
    assert_eq!(
        kind(&of_start("is newer than the maximum version 2.1.300")),
        "version"
    );
}

#[test]
fn only_a_used_up_limit_is_one_whatever_else_was_said_before_it() {
    let used_up = "You've hit your weekly limit · resets Mon 9am";
    assert!(!is_limit(PASSING_LIMIT));
    assert!(is_limit(used_up));
    let both = format!("{PASSING_LIMIT}\n{used_up}");
    assert!(is_limit(&both));
    for (said, expected) in [(PASSING_LIMIT, "transient"), (both.as_str(), "limit")] {
        assert_eq!(
            kind(&of_exit("exit code 1", said, true)),
            expected,
            "{said}"
        );
    }
}

#[test]
fn a_start_that_may_only_have_taken_too_long_is_known_by_its_words() {
    for said in [
        NOT_READY_DETAIL,
        "Claude Code did not start",
        "Codex did not start",
        "the account's Codex service did not start",
        "Codex did not open the conversation",
        "Claude Code began no turn within 120 seconds of what it was given",
        "git worktree took longer than 10 minutes",
        "opening a session did not finish within 30s",
        "Linux was not ready within 90 s",
        "reading the account's files and shared folders took too long",
    ] {
        assert!(is_slow_start(said), "{said}");
    }
    for said in [
        "the folder is not shared with Lucky",
        "fatal: not a git repository",
        NOT_MOUNTED,
    ] {
        assert!(!is_slow_start(said), "{said}");
    }
}

/// As Codex 0.163.0's app server words them.
#[test]
fn codex_errors_go_by_their_code_first() {
    let limit = "You\u{2019}ve hit your usage limit. … try again at Dec 2nd, 2099 1:31 AM.";
    for (message, info, extra, expected) in [
        (limit, json!("usageLimitExceeded"), "", "limit"),
        (
            "This content was flagged for possible cybersecurity risk",
            json!("cyberPolicy"),
            "",
            "refused",
        ),
        (
            "This request was blocked due to a misalignment policy violation.",
            json!("other"),
            "",
            "refused",
        ),
        (
            "Selected model is at capacity. Please try a different model.",
            json!("serverOverloaded"),
            "",
            "transient",
        ),
        (
            "unexpected status 401 Unauthorized: …",
            json!({"httpConnectionFailed": {"httpStatusCode": 401}}),
            "",
            "signed out",
        ),
        (
            "Reconnecting... 5/5",
            json!({"responseStreamDisconnected": {"httpStatusCode": null}}),
            "stream closed before response.completed",
            "transient",
        ),
        (
            "{\"error\": {\"message\": \"The 'x' model is not supported when using Codex with a \
             ChatGPT account.\", \"code\": \"model_not_found\"}}",
            json!("other"),
            "",
            "refused",
        ),
        ("anything else", json!(null), "", "transient"),
        ("too long", json!("contextWindowExceeded"), "", "refused"),
    ] {
        assert_eq!(
            kind(&of_codex(message, &info, extra)),
            expected,
            "{message}"
        );
    }
}

#[test]
fn the_words_shown_are_short_and_out_of_their_json() {
    assert_eq!(
        detail("{\"error\": {\"message\": \"The 'x' model is not supported.\"}}"),
        "The 'x' model is not supported."
    );
    assert_eq!(detail("one\n\n two\nthree"), "one two");
    assert!(detail(&"x".repeat(5000)).chars().count() <= MAX_DETAIL_CHARS);
    assert!(!detail("a\u{1b}[31mb").contains('\u{1b}'));
}

#[test]
fn only_a_conversation_to_go_on_with_can_be_gone() {
    for said in [
        "No conversation found with session ID: 01a1d6aa-a4c0-72a2-b06f-ce07465de3e5",
        "Error: no rollout found for thread id 01a1d6aa",
        "Invalid session identifier \"x\".",
    ] {
        let end = of_exit("exit code 1", said, true);
        assert_eq!(kind(&end), "gone", "{said}");
        let resumed = Start::Resume {
            session: "x".into(),
            message: None,
        };
        assert_eq!(kind(&end.clone().of_run(&resumed)), "gone");
        let fresh = Start::Fresh { prompt: "x".into() };
        assert_eq!(kind(&end.of_run(&fresh)), "exited");
    }
}

#[test]
fn managed_settings_that_cannot_be_loaded_stop_the_whole_sign_in() {
    // As a terminal shows it, wrapped anywhere.
    for said in [
        "Your organization requires remote managed settings to load, but they could not be \
         loaded. Check your connection, and join your organization's network.",
        "Your organization requires remote mana\nged   sett\nings to load",
        "Claude Code couldn't load your organization's settings, which are required before a \
         session can start.",
        "Claude Code couldn’t load your organi\nzation’s settings.",
    ] {
        for end in [
            of_turn(said),
            of_exit("exit code 1", said, false),
            of_start(said),
        ] {
            assert_eq!(kind(&end), "organization settings", "{said}");
        }
    }
    // What those settings forbid is no failure to load them.
    let forbidden = "This tool is restricted by your organization's settings.";
    assert!(!is_org_settings(forbidden));
    assert_ne!(kind(&of_turn(forbidden)), "organization settings");
    // What the lead and the person read says what to check, and is known again as this.
    for fix in ["network or proxy", "sign in again", "admin"] {
        assert!(ORG_SETTINGS_DETAIL.contains(fix), "{fix}");
    }
    assert!(is_org_settings(ORG_SETTINGS_DETAIL));
    assert_eq!(
        cause_of(CrewStopReason::Exited, ORG_SETTINGS_DETAIL),
        Some(CrewStopCause::OrgSettings)
    );
}

#[test]
fn a_conversation_another_window_writes_is_not_tried_again() {
    for said in [
        "thread 01a235a9 already has an active writer",
        "Error: thread-store conflict: thread 01a235a9",
        "failed to acquire thread writer lock",
    ] {
        for end in [
            of_turn(said),
            of_exit("exit code 1", said, true),
            of_start(said),
            of_codex(said, &json!("other"), ""),
        ] {
            let End::Exited { detail } = end else {
                panic!("{said}: {end:?}");
            };
            assert_eq!(
                cause_of(CrewStopReason::Exited, &detail),
                Some(CrewStopCause::OpenElsewhere)
            );
        }
        assert!(is_open_elsewhere(said));
    }
}

#[test]
fn a_stop_names_its_cause_when_the_app_has_one_sentence_for_it() {
    use CrewStopCause as Cause;
    use CrewStopReason as Reason;
    for (reason, detail, cause) in [
        (
            Reason::Refused,
            "Prompt is too long",
            Some(Cause::ContextFull),
        ),
        (Reason::Refused, "This content was flagged", None),
        (
            Reason::Exited,
            "Error: ENOSPC: no space left on device, write",
            Some(Cause::DiskFull),
        ),
        (Reason::Error, "socket hang up", Some(Cause::Network)),
        // One failed start is not enough to blame the network.
        (Reason::CannotStart, "socket hang up", None),
        (
            Reason::CannotStart,
            "Codex is not signed in on this computer",
            Some(Cause::SignedOut),
        ),
        (Reason::Exited, "it ended (exit code 1)", None),
        (Reason::ByYou, "no space left on device", None),
        (
            Reason::CannotStart,
            NOT_MOUNTED,
            Some(Cause::RecordsNotMounted),
        ),
        (Reason::ByYou, NOT_MOUNTED, None),
        (
            Reason::CannotStart,
            "git worktree list failed: fatal: failed to read .git/worktrees/cm-task-t1/commondir: Too many open files",
            Some(Cause::OpenFiles),
        ),
        (
            Reason::Exited,
            "Error: EMFILE: too many open files, watch",
            Some(Cause::OpenFiles),
        ),
    ] {
        assert_eq!(cause_of(reason, detail), cause, "{detail}");
    }
    let End::Refused { detail } = of_codex("too long", &json!("contextWindowExceeded"), "") else {
        panic!("not refused");
    };
    assert_eq!(cause_of(Reason::Refused, &detail), Some(Cause::ContextFull));
    // The telling line is kept, wherever it stood.
    let said = "something went wrong\nand then\nENOSPC: no space left on device";
    let End::Exited { detail } = of_turn(said) else {
        panic!("not exited");
    };
    assert_eq!(cause_of(Reason::Exited, &detail), Some(Cause::DiskFull));
}

/// Phones go by these very words, so they are written out here. The folder may be called like
/// another cause.
#[test]
fn a_disk_that_moves_or_is_missing_is_known_before_any_other_cause() {
    use CrewStopCause as Cause;
    use CrewStopReason as Reason;
    let busy = cm_instance::InstanceError::Busy(cm_instance::KeptStopped::REASON);
    let missing = |root: &str| {
        let gone = std::io::Error::from(std::io::ErrorKind::NotFound);
        Away::told_by(&gone)
            .error("claude1", std::path::Path::new(root))
            .message
    };
    for (said, words, cause) in [
        (
            disk_move::in_progress("claude1").message,
            "the account's Linux disk is being moved",
            Cause::DiskMoving,
        ),
        (
            crate::runtime::real::mapping::instance_error(busy, "claude1").message,
            "the account is busy: the account's Linux disk is being moved",
            Cause::DiskMoving,
        ),
        (
            missing("/Volumes/T7/Claude Manager Linux"),
            "the folder with the account's Linux disk can't be reached: /Volumes/T7/Claude Manager Linux",
            Cause::DiskMissing,
        ),
        (
            missing("/Volumes/login backup/Claude Manager Linux"),
            "the folder with the account's Linux disk can't be reached: /Volumes/login backup/Claude Manager Linux",
            Cause::DiskMissing,
        ),
    ] {
        assert_eq!(said, words);
        let detail = said.clone();
        assert_eq!(of_start(&said), End::CannotStart { detail });
        for reason in [Reason::CannotStart, Reason::Exited, Reason::Error] {
            assert_eq!(cause_of(reason, &said), Some(cause), "{said}");
        }
        assert_eq!(cause_of(Reason::ByYou, &said), None, "{said}");
    }
}
