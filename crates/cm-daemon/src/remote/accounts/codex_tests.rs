use cm_proto::{ApiError, CodexWindowKind, ErrorCode};
use cm_remote::api::{CODEX_FIVE_HOUR, CODEX_OTHER, CODEX_WEEKLY};
use pretty_assertions::assert_eq;

use super::*;

const WEEK: u32 = 7 * 24 * 60;
const MONTH: u32 = 30 * 24 * 60;

fn at(minutes: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + minutes * 60).unwrap()
}

fn status(setup: CodexSetup, sign_in: CodexSignIn) -> CodexStatus {
    CodexStatus {
        setup,
        version: Some("0.180.0".to_owned()),
        sign_in,
        signing_in: None,
    }
}

fn signed_in(is_key: bool) -> CodexSignIn {
    CodexSignIn::SignedIn {
        email: (!is_key).then(|| "work.account@example.com".to_owned()),
        plan: (!is_key).then(|| "plus".to_owned()),
        is_key,
    }
}

fn window(minutes: u32, percent: u8, resets: Option<i64>) -> CodexQuotaWindow {
    CodexQuotaWindow {
        kind: CodexWindowKind::of(Some(minutes)),
        percent,
        resets_at: resets.map(at),
        minutes: Some(minutes),
    }
}

fn read(windows: Vec<CodexQuotaWindow>, is_reached: bool) -> CodexQuota {
    CodexQuota {
        windows,
        is_reached,
        is_workspace_limit: false,
        plan: None,
        read_at: Some(at(0)),
    }
}

/// The state, the window that decides it and until when.
fn comes_to(quota: &AccountQuota) -> (QuotaState, Option<&str>, Option<Timestamp>) {
    (quota.state, quota.window.as_deref(), quota.until)
}

fn kinds(quota: &AccountQuota) -> Vec<&str> {
    let windows = quota.windows.iter();
    windows.map(|window| window.kind.as_str()).collect()
}

#[test]
fn it_stands_as_far_as_it_is_set_up_and_signed_in() {
    let failed = CodexSetup::Failed {
        error: ApiError::new(ErrorCode::CodexNotInstalled, "no network at /Users/me"),
    };
    let ended = CodexSignIn::Ended { email: None };
    for (setup, sign_in, standing) in [
        (
            CodexSetup::Waiting,
            CodexSignIn::Unread,
            CodexStanding::SettingUp,
        ),
        (
            CodexSetup::Installing { percent: Some(40) },
            signed_in(false),
            CodexStanding::SettingUp,
        ),
        (failed, signed_in(false), CodexStanding::Failed),
        (
            CodexSetup::Ready,
            CodexSignIn::Unread,
            CodexStanding::Unread,
        ),
        (
            CodexSetup::Ready,
            CodexSignIn::SignedOut,
            CodexStanding::SignedOut,
        ),
        (
            CodexSetup::Ready,
            CodexSignIn::LeftBehind,
            CodexStanding::SignedOut,
        ),
        (CodexSetup::Ready, signed_in(false), CodexStanding::Ready),
        (CodexSetup::Ready, signed_in(true), CodexStanding::Ready),
        (CodexSetup::Ready, ended, CodexStanding::SignInEnded),
        (
            CodexSetup::Ready,
            CodexSignIn::Unknown,
            CodexStanding::Unknown,
        ),
        (
            CodexSetup::Unknown,
            signed_in(false),
            CodexStanding::Unknown,
        ),
    ] {
        let status = status(setup, sign_in);
        assert_eq!(standing_of(&status), standing, "{status:?}");
        assert_eq!(codex_of(&status, None, at(0)).standing, standing);
    }
}

#[test]
fn whose_it_is_leaves_masked_and_a_key_names_nobody() {
    let quota = read(vec![window(300, 40, Some(60))], false);
    let person = codex_of(
        &status(CodexSetup::Ready, signed_in(false)),
        Some(&quota),
        at(0),
    );
    assert_eq!(person.identity.unwrap().masked, "w•••@example.com");
    assert_eq!(
        (person.plan.as_deref(), person.is_key),
        (Some("plus"), false)
    );
    assert_eq!(kinds(&person.quota), [CODEX_FIVE_HOUR]);

    let key = codex_of(
        &status(CodexSetup::Ready, signed_in(true)),
        Some(&quota),
        at(0),
    );
    let bare = AccountCodex {
        standing: CodexStanding::Ready,
        is_key: true,
        ..AccountCodex::default()
    };
    assert_eq!(key, bare);

    // Whose it was is what the person needs to sign in again.
    let ended = CodexSignIn::Ended {
        email: Some("work.account@example.com".to_owned()),
    };
    let ended = codex_of(&status(CodexSetup::Ready, ended), Some(&quota), at(0));
    assert_eq!(ended.identity.unwrap().masked, "w•••@example.com");
    assert_eq!(kinds(&ended.quota), [CODEX_FIVE_HOUR]);
}

#[test]
fn a_window_counts_until_it_starts_afresh() {
    let quota = read(
        vec![
            window(300, 40, Some(120)),
            window(WEEK, 61, Some(4000)),
            window(MONTH, 12, None),
        ],
        false,
    );
    let soon = quota_of(&quota, at(29));
    assert_eq!(kinds(&soon), [CODEX_FIVE_HOUR, CODEX_WEEKLY, CODEX_OTHER]);
    assert_eq!(comes_to(&soon), (QuotaState::Available, None, None));
    assert_eq!(soon.windows[1].span, QuotaSpan::Weekly);
    assert_eq!(soon.windows[1].used_percent, Some(61));
    assert_eq!(soon.windows[1].observed_at, at(0));
    // One that names no reset counts for half an hour.
    assert_eq!(
        kinds(&quota_of(&quota, at(30))),
        [CODEX_FIVE_HOUR, CODEX_WEEKLY]
    );
    assert_eq!(kinds(&quota_of(&quota, at(120))), [CODEX_WEEKLY]);
    assert_eq!(quota_of(&quota, at(4000)), AccountQuota::default());
    let unread = CodexQuota {
        read_at: None,
        ..quota
    };
    assert_eq!(quota_of(&unread, at(0)), AccountQuota::default());
}

#[test]
fn a_reached_limit_decides_and_the_one_that_ends_last_wins() {
    let both = |five: u8, week: u8, is_reached| {
        let windows = vec![window(300, five, Some(60)), window(WEEK, week, Some(3000))];
        quota_of(&read(windows, is_reached), at(0))
    };
    let one = both(100, 70, true);
    assert_eq!(
        comes_to(&one),
        (QuotaState::Limited, Some(CODEX_FIVE_HOUR), Some(at(60)))
    );
    assert!(one.windows[0].is_limited && !one.windows[1].is_limited);
    assert_eq!(
        comes_to(&both(100, 100, true)),
        (QuotaState::Limited, Some(CODEX_WEEKLY), Some(at(3000)))
    );
    // Credits carry it past a full window.
    let on_credits = both(100, 70, false);
    assert_eq!(on_credits.state, QuotaState::NearlyFull);
    assert!(!on_credits.windows[0].is_limited);
}

#[test]
fn a_limit_is_over_with_its_window() {
    let quota = read(
        vec![window(300, 100, Some(60)), window(WEEK, 70, Some(3000))],
        true,
    );
    let after = quota_of(&quota, at(60));
    assert_eq!(comes_to(&after), (QuotaState::Available, None, None));
    // Nobody said which window it is, or when it ends: it is believed for a while.
    let nameless = read(vec![window(WEEK, 70, Some(3000))], true);
    assert_eq!(
        comes_to(&quota_of(&nameless, at(29))),
        (QuotaState::Limited, None, None)
    );
    assert_eq!(quota_of(&nameless, at(30)).state, QuotaState::Available);
    assert_eq!(
        comes_to(&quota_of(&read(Vec::new(), true), at(0))),
        (QuotaState::Limited, None, None)
    );
}

/// Nobody can say when what a workspace allows ends, so it holds until a reading says otherwise.
#[test]
fn a_workspaces_limit_has_a_name_of_its_own_and_no_end() {
    let quota = CodexQuota {
        is_workspace_limit: true,
        ..read(vec![window(300, 100, Some(6000))], true)
    };
    for minutes in [0, 5000] {
        let shown = quota_of(&quota, at(minutes));
        assert_eq!(
            comes_to(&shown),
            (QuotaState::Limited, Some(CODEX_WORKSPACE), None)
        );
        assert_eq!(kinds(&shown), [CODEX_FIVE_HOUR, CODEX_WORKSPACE]);
        let [plans, workspaces] = &shown.windows[..] else {
            panic!("{shown:?}");
        };
        assert!(!plans.is_limited, "the plan's window is not what holds it");
        assert!(workspaces.is_limited);
        assert_eq!(
            (workspaces.used_percent, workspaces.resets_at),
            (None, None)
        );
    }
}

#[test]
fn nearly_full_follows_claudes_two_lines() {
    for (windows, decides) in [
        (
            vec![window(300, 90, Some(60)), window(WEEK, 94, Some(900))],
            Some((CODEX_FIVE_HOUR, 60)),
        ),
        (
            vec![window(300, 95, Some(60)), window(WEEK, 95, Some(900))],
            Some((CODEX_WEEKLY, 900)),
        ),
        (
            vec![window(300, 89, Some(60)), window(WEEK, 94, Some(900))],
            None,
        ),
        (vec![window(MONTH, 94, Some(9000))], None),
        (
            vec![window(MONTH, 95, Some(9000))],
            Some((CODEX_OTHER, 9000)),
        ),
    ] {
        let shown = quota_of(&read(windows, false), at(0));
        let expected = match decides {
            Some((kind, resets)) => (QuotaState::NearlyFull, Some(kind), Some(at(resets))),
            None => (QuotaState::Available, None, None),
        };
        assert_eq!(comes_to(&shown), expected);
    }
}

#[test]
fn of_two_windows_that_share_a_name_the_fuller_is_shown() {
    let day = 24 * 60;
    for windows in [
        vec![window(300, 20, Some(60)), window(day, 80, Some(600))],
        vec![window(300, 80, Some(600)), window(day, 20, Some(60))],
    ] {
        let shown = quota_of(&read(windows, false), at(0));
        assert_eq!(kinds(&shown), [CODEX_FIVE_HOUR]);
        assert_eq!(shown.windows[0].used_percent, Some(80));
        assert_eq!(shown.windows[0].resets_at, Some(at(600)));
    }
}
