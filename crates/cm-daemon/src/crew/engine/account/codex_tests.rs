use cm_proto::chat::{ChatRef, ChatStatus, ConversationState};
use cm_proto::{CodexQuotaWindow, CodexSetup, CodexWindowKind, TeamQuotaWindow};
use jiff::SignedDuration;
use pretty_assertions::assert_eq;

use super::super::turns::UsedUp;
use super::*;
use crate::chat::runners::LaunchChoice;
use crate::mcp::session::{TOOLS_LATE, tools_late};

fn status(sign_in: CodexSignIn) -> CodexStatus {
    CodexStatus {
        setup: CodexSetup::Ready,
        version: Some("0.139.0".into()),
        sign_in,
        signing_in: None,
    }
}

fn signed_in() -> CodexSignIn {
    CodexSignIn::SignedIn {
        email: None,
        plan: Some("plus".into()),
        is_key: false,
    }
}

fn problem(end: End) -> Result<(CrewProblem, String), End> {
    match end {
        End::Unavailable { problem, detail } => Ok((problem, detail)),
        other => Err(other),
    }
}

fn after(hours: i64) -> Timestamp {
    Timestamp::now()
        .saturating_add(SignedDuration::from_hours(hours))
        .unwrap()
}

/// Its five hours are used up for two more, its week is not.
fn used_up() -> (CodexQuota, Timestamp) {
    let window = |minutes, percent, resets_at| CodexQuotaWindow {
        kind: CodexWindowKind::of(Some(minutes)),
        percent,
        resets_at: Some(resets_at),
        minutes: Some(minutes),
    };
    let soon = after(2);
    let quota = CodexQuota {
        windows: vec![window(300, 100, soon), window(10_080, 40, after(90))],
        is_reached: true,
        is_workspace_limit: false,
        plan: None,
        read_at: Some(Timestamp::now()),
    };
    (quota, soon)
}

fn failed(words: &str, limit: Option<UsedUp>) -> Failure {
    Failure {
        words: words.into(),
        limit,
    }
}

fn conversation(refused: Option<ErrorCode>, last_words: Option<&str>) -> RunnerStatus {
    RunnerStatus {
        host: "h".into(),
        is_linked: false,
        stuck: None,
        last_words: last_words.map(str::to_owned),
        is_compacting: false,
        is_cleared: false,
        chat: ChatRef {
            instance: cm_proto::chat::InstanceId::from(uuid::Uuid::nil()),
            session: "33333333-2222-4333-8444-555555555555".into(),
        },
        chain: Vec::new(),
        epoch: "e".into(),
        status: ChatStatus {
            state: ConversationState::Idle,
            need: None,
            is_live: false,
            turn_started_at: None,
            turn_tokens: 0,
            cannot_send: None,
            cannot_resume: None,
            is_unseen: false,
            engine_block: None,
            cannot_start: None,
            codex_block: None,
        },
        but_for_own_card: None,
        title: String::new(),
        cwd: "/p".into(),
        worktree: None,
        parent: None,
        origin: None,
        is_resumed: false,
        is_unseen: false,
        ended: None,
        refused,
        running: LaunchChoice::default(),
        kept: None,
        tasks: Vec::new(),
        updated_at: Timestamp::now(),
    }
}

#[test]
fn only_what_a_try_cannot_mend_is_known_before_it() {
    assert_eq!(known_problem(None), Some(CrewProblem::ProgramMissing));
    let known = |sign_in| known_problem(Some(&status(sign_in)));
    let ended = CodexSignIn::Ended { email: None };
    for out in [CodexSignIn::SignedOut, CodexSignIn::LeftBehind, ended] {
        assert_eq!(known(out.clone()), Some(CrewProblem::SignedOut), "{out:?}");
    }
    // Nobody read it yet, or a later version says something else: a try tells.
    for sign_in in [signed_in(), CodexSignIn::Unread, CodexSignIn::Unknown] {
        assert_eq!(known(sign_in.clone()), None, "{sign_in:?}");
    }
    let broken = CodexStatus {
        setup: CodexSetup::Failed {
            error: ApiError::new(ErrorCode::CodexNotInstalled, "no room on the disk"),
        },
        ..status(signed_in())
    };
    assert_eq!(known_problem(Some(&broken)), None, "it is installed anew");
}

#[test]
fn a_refused_start_says_what_to_mend_and_nothing_of_the_persons_settings() {
    let said = |code, words: &str| problem(of_error(&ApiError::new(code, words)));
    assert_eq!(
        said(ErrorCode::CodexSignedOut, "nobody is signed in to Codex"),
        Ok((
            CrewProblem::SignedOut,
            "Codex in this account is signed out".into()
        ))
    );
    for code in [ErrorCode::CodexNotInstalled, ErrorCode::ProviderMissing] {
        let (problem, detail) = said(code, "the npm registry is away").unwrap();
        assert_eq!(problem, CrewProblem::ProgramMissing);
        assert_eq!(detail, "Codex is not installed in this account");
    }
    let quoted = ApiError::new(
        ErrorCode::CodexSettingsBroken,
        "bearer_token = \"example-token\" at line 3",
    )
    .with_param("reason", "bearer_token = \"example-token\" at line 3");
    let (problem, detail) = problem(of_error(&quoted)).unwrap();
    assert_eq!(problem, CrewProblem::CannotStart);
    assert!(!detail.contains("example-token"), "{detail}");
    assert!(detail.contains("config.toml"), "{detail}");
}

/// `run::busy` knows it by these words alone, and tries the task again as it is.
#[test]
fn one_whose_tools_were_late_is_tried_again() {
    let late = End::CannotStart {
        detail: TOOLS_LATE.into(),
    };
    assert_eq!(of_error(&tools_late()), late);
    let refused = conversation(Some(ErrorCode::Busy), None);
    for went_live in [false, true] {
        let end = of_ended(&refused, Some(tools_late()), None, went_live);
        assert_eq!(end, late);
    }
    let busy = of_error(&ApiError::new(ErrorCode::Busy, "the account is stopping"));
    assert_ne!(busy, late);
}

#[test]
fn a_conversation_taken_away_is_gone_and_any_other_refusal_keeps_its_words() {
    for code in [
        ErrorCode::CodexConversationArchived,
        ErrorCode::CodexConversationMissing,
    ] {
        let end = of_error(&ApiError::new(code, "Codex does not have it any more"));
        assert!(matches!(end, End::ConversationGone { .. }), "{end:?}");
    }
    let end = of_error(&ApiError::new(
        ErrorCode::CodexServerFailed,
        "Codex did not open the conversation",
    ));
    let End::CannotStart { detail } = end else {
        panic!("{end:?}");
    };
    assert_eq!(detail, "Codex did not open the conversation");
    assert!(ends::is_slow_start(&detail), "it may only have been slow");
}

#[test]
fn a_used_up_limit_rests_it_as_long_as_the_notice_or_the_account_knows() {
    let (quota, soon) = used_up();
    let until = |failure: &Failure, quota: Option<&CodexQuota>| match of_turn(failure, quota) {
        End::Limit { until, .. } => Ok(until),
        other => Err(other),
    };
    let words = "You\u{2019}ve hit your usage limit.";
    let named = failed(
        words,
        Some(UsedUp {
            until: Some(after(5)),
            window: Some(TeamQuotaWindow::FiveHour),
        }),
    );
    assert_eq!(until(&named, Some(&quota)), Ok(named.limit.unwrap().until));
    let unnamed = failed(words, Some(UsedUp::default()));
    assert_eq!(until(&unnamed, Some(&quota)), Ok(Some(soon)));
    assert_eq!(until(&unnamed, None), Ok(None));
    let free = CodexQuota {
        is_reached: false,
        ..quota.clone()
    };
    assert_eq!(until(&unnamed, Some(&free)), Ok(None), "credits carry it");
    // What a key or a workspace may spend: only its words tell.
    for words in [
        "Your API key has reached its spend limit.",
        "You\u{2019}ve reached your spend limit. Ask your admin to raise it.",
    ] {
        assert_eq!(until(&failed(words, None), None), Ok(None), "{words}");
    }
}

#[test]
fn a_turn_that_failed_otherwise_goes_by_its_words() {
    let end = |words: &str| of_turn(&failed(words, None), Some(&used_up().0));
    let passing = end("stream disconnected before completion: 503 Service Unavailable");
    assert!(matches!(passing, End::Transient { .. }), "{passing:?}");
    let refused = end("This content was flagged for possible cybersecurity risk");
    assert!(matches!(refused, End::Refused { .. }), "{refused:?}");
}

#[test]
fn a_conversation_that_ended_by_itself_says_why_as_far_as_anybody_knows() {
    let account = status(signed_in());
    let out = status(CodexSignIn::SignedOut);
    let refusal = || Some(ApiError::new(ErrorCode::CodexConversationMissing, "gone"));

    let end = of_ended(&conversation(None, None), None, Some(&account), true);
    let End::Transient { detail } = end else {
        panic!("it was open, and is there still: {end:?}");
    };
    assert_eq!(detail, "the connection to its account's Codex was lost");

    let refused = conversation(Some(ErrorCode::CodexConversationMissing), None);
    let end = of_ended(&refused, refusal(), Some(&account), true);
    assert!(matches!(end, End::ConversationGone { .. }), "{end:?}");

    let end = of_ended(&conversation(None, None), None, Some(&out), true);
    assert_eq!(problem(end).unwrap().0, CrewProblem::SignedOut);

    let words = "no rollout found for thread id 33333333-2222-4333-8444-555555555555";
    let end = of_ended(
        &conversation(None, Some(words)),
        None,
        Some(&account),
        false,
    );
    assert!(matches!(end, End::ConversationGone { .. }), "{end:?}");

    let end = of_ended(&conversation(None, None), None, Some(&account), false);
    let End::CannotStart { detail } = end else {
        panic!("it never was open: {end:?}");
    };
    assert_eq!(detail, "Codex did not start");
}
