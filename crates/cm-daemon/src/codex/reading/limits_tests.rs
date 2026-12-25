use cm_proto::CodexWindowKind::{self, FiveHour, Other, Weekly};
use serde_json::{Value, json};

use super::super::tests::changes;
use super::*;

/// What Codex answered to `account/rateLimits/read`, and what its updates said.
fn told(how: &str, when: &str) -> Value {
    let all: Value = serde_json::from_str(include_str!("fixtures/limits.json")).unwrap();
    all[how][when].clone()
}

fn read(when: &str) -> Limits {
    Limits::read(&told("read", when)).unwrap()
}

/// An `account/rateLimits/updated` that says no more than `bucket`.
fn saying(bucket: Value) -> Value {
    json!({ "rateLimits": bucket })
}

fn second(second: i64) -> Timestamp {
    Timestamp::from_second(second).unwrap()
}

/// Before every reset in the answers.
fn before() -> Timestamp {
    second(1_798_020_000)
}

fn shares(limits: &Limits) -> Vec<(CodexWindowKind, u8, Option<u32>)> {
    let windows = limits.quota(before()).windows.into_iter();
    windows
        .map(|window| (window.kind, window.percent, window.minutes))
        .collect()
}

fn is_reached(limits: &Limits) -> bool {
    limits.quota(before()).is_reached
}

const FIVE_HOURS: Option<u32> = Some(300);
const WEEK: Option<u32> = Some(10_080);
const MONTH: Option<u32> = Some(43_200);

#[test]
fn a_window_goes_by_its_length_wherever_it_stands() {
    let answer = told("read", "twoWindows");
    let quota = Limits::read(&answer).unwrap().quota(before());
    assert_eq!(
        quota,
        CodexQuota {
            windows: vec![
                CodexQuotaWindow {
                    kind: FiveHour,
                    percent: 42,
                    resets_at: Some(second(1_798_048_447)),
                    minutes: FIVE_HOURS,
                },
                CodexQuotaWindow {
                    kind: Weekly,
                    percent: 5,
                    resets_at: Some(second(1_798_566_847)),
                    minutes: WEEK,
                },
            ],
            is_reached: false,
            is_workspace_limit: false,
            plan: Some("plus".to_owned()),
            read_at: Some(before()),
        }
    );

    let mut turned = answer;
    let bucket = &mut turned["rateLimitsByLimitId"]["codex"];
    let (primary, secondary) = (bucket["primary"].clone(), bucket["secondary"].clone());
    bucket["primary"] = secondary;
    bucket["secondary"] = primary;
    assert_eq!(Limits::read(&turned).unwrap().quota(before()), quota);
    assert_eq!(shares(&read("weekAlone")), [(Weekly, 17, WEEK)]);
}

#[test]
fn a_length_nobody_heard_of_is_kept() {
    assert_eq!(shares(&read("monthAlone")), [(Other, 9, MONTH)]);
    let odd = saying(json!({
        "primary": {"usedPercent": 7},
        "secondary": {"usedPercent": 8.4, "windowDurationMins": 77},
    }));
    assert_eq!(
        shares(&Limits::read(&odd).unwrap()),
        [(FiveHour, 8, Some(77)), (Other, 7, None)]
    );
}

#[test]
fn only_the_accounts_own_bucket_counts() {
    let mut limits = read("anotherBucket");
    assert_eq!(shares(&limits), shares(&read("twoWindows")));
    let other = json!({"limitId": "codex_other", "planType": "pro",
        "primary": {"usedPercent": 100, "windowDurationMins": 300}});
    assert!(!limits.update(&saying(other.clone())));
    assert_eq!(limits, read("twoWindows"));
    assert_eq!(Limits::read(&saying(other)), None);
}

#[test]
fn an_account_without_a_window_still_has_a_plan() {
    let quota = read("noWindow").quota(before());
    assert_eq!((quota.windows.len(), quota.is_reached), (0, false));
    assert_eq!(quota.plan.as_deref(), Some("plus"));
}

#[test]
fn an_update_changes_no_more_than_it_says() {
    let mut limits = read("twoWindows");
    assert!(limits.update(&told("updated", "oneWindow")));
    let both = [(FiveHour, 44, FIVE_HOURS), (Weekly, 5, WEEK)];
    assert_eq!(shares(&limits), both);
    assert_eq!(limits.quota(before()).plan.as_deref(), Some("plus"));

    // Told again, and one of the many that say nothing.
    assert!(!limits.update(&told("updated", "oneWindow")));
    assert!(!limits.update(&told("updated", "nothing")));
    assert_eq!(shares(&limits), both);

    assert!(limits.update(&saying(json!({"planType": "pro"}))));
    assert_eq!(limits.quota(before()).plan.as_deref(), Some("pro"));
    assert_eq!(shares(&limits), both);
}

#[test]
fn an_update_finds_its_window_by_the_length() {
    let mut limits = read("twoWindows");
    let week = json!({"usedPercent": 43, "windowDurationMins": 10_080});
    assert!(limits.update(&saying(json!({ "primary": week }))));
    assert_eq!(
        shares(&limits),
        [(FiveHour, 42, FIVE_HOURS), (Weekly, 43, WEEK)]
    );
    // Without a length it is the one last told there.
    assert!(limits.update(&saying(json!({"primary": {"usedPercent": 50}}))));
    assert_eq!(
        shares(&limits),
        [(FiveHour, 42, FIVE_HOURS), (Weekly, 50, WEEK)]
    );
}

#[test]
fn an_update_may_say_part_of_a_window() {
    let mut limits = read("twoWindows");
    let part = |fields: Value| saying(json!({ "primary": fields }));
    let first = |limits: &Limits| limits.quota(before()).windows[0];
    let reset = first(&limits).resets_at;

    assert!(limits.update(&part(json!({"usedPercent": 50, "resetsAt": null}))));
    assert_eq!(
        (first(&limits).percent, first(&limits).resets_at),
        (50, reset)
    );
    assert!(limits.update(&part(
        json!({"usedPercent": "many", "resetsAt": 1_798_060_000})
    )));
    assert_eq!(
        (first(&limits).percent, first(&limits).resets_at),
        (50, Some(second(1_798_060_000)))
    );
    for nothing in [json!({}), json!(5), json!([]), json!({"resetsAt": "soon"})] {
        assert!(!limits.update(&part(nothing.clone())), "{nothing}");
    }
    assert_eq!(limits.windows.len(), 2);

    // A length told only later is that of the window it is told of.
    let mut nameless = Limits::read(&part(json!({"usedPercent": 7}))).unwrap();
    assert!(nameless.update(&part(json!({"windowDurationMins": 300}))));
    assert_eq!(shares(&nameless), [(FiveHour, 7, FIVE_HOURS)]);
}

#[test]
fn a_full_window_is_a_reached_limit_until_it_is_not_full() {
    let mut limits = read("noWindow");
    assert!(limits.update(&told("updated", "reached")));
    assert_eq!(
        shares(&limits),
        [(FiveHour, 100, FIVE_HOURS), (Weekly, 41, WEEK)]
    );
    assert!(is_reached(&limits));
    assert!(limits.update(&told("updated", "later")));
    assert_eq!(
        shares(&limits),
        [(FiveHour, 64, FIVE_HOURS), (Weekly, 41, WEEK)]
    );
    assert!(!is_reached(&limits));
}

#[test]
fn a_limit_codex_says_is_reached_stays_so_until_a_whole_answer() {
    let mut limits = read("reached");
    let full = [(FiveHour, 100, FIVE_HOURS), (Weekly, 60, WEEK)];
    assert_eq!(shares(&limits), full, "97 % as told");
    assert!(is_reached(&limits));
    let afresh = json!({"usedPercent": 3, "windowDurationMins": 300, "resetsAt": 1_798_100_000});
    assert!(limits.update(&saying(json!({ "primary": afresh }))));
    assert_eq!(shares(&limits), full);
    assert!(is_reached(&limits));

    let mut limits = read("twoWindows");
    let word = json!({"rateLimitReachedType": "rate_limit_reached"});
    assert!(limits.update(&saying(word)));
    assert_eq!(
        shares(&limits),
        [(FiveHour, 100, FIVE_HOURS), (Weekly, 5, WEEK)]
    );
    assert!(is_reached(&limits));
    assert!(!is_reached(&read("twoWindows")));
}

/// Its own end passed, and Codex told of the next one: what a turn says is enough then.
#[test]
fn a_limit_codex_said_is_reached_is_over_once_its_window_started_afresh() {
    let after = second(1_798_048_500);
    let mut limits = read("reached");
    assert!(limits.quota(after).is_reached, "nobody said anything since");
    let afresh = json!({"usedPercent": 3, "windowDurationMins": 300, "resetsAt": 1_798_100_000});
    assert!(limits.update(&saying(json!({ "primary": afresh }))));
    let quota = limits.quota(after);
    assert!(!quota.is_reached);
    let shares: Vec<u8> = quota.windows.iter().map(|window| window.percent).collect();
    assert_eq!(shares, [3, 60]);

    // Another one that is full is a limit of its own.
    let full = json!({"usedPercent": 100, "windowDurationMins": 10_080});
    assert!(limits.update(&saying(json!({ "secondary": full }))));
    assert!(limits.quota(after).is_reached);
}

#[test]
fn credits_carry_the_account_past_its_windows() {
    let mut limits = read("reachedWithCredits");
    let as_told = [(FiveHour, 100, FIVE_HOURS), (Weekly, 60, WEEK)];
    assert_eq!(shares(&limits), as_told);
    assert!(!is_reached(&limits));
    assert!(!limits.update(&saying(json!({"credits": null}))));
    let spent = json!({"credits": {"hasCredits": false, "unlimited": false, "balance": "0"}});
    assert!(limits.update(&saying(spent)));
    assert!(is_reached(&limits));
}

#[test]
fn what_the_workspace_allows_ends_credits_or_not() {
    let limits = read("memberCapReached");
    assert!(is_reached(&limits));
    // It is none of the windows that ran out.
    let as_told = [(FiveHour, 20, FIVE_HOURS), (Weekly, 30, WEEK)];
    assert_eq!(shares(&limits), as_told);

    let mut limits = read("reachedWithCredits");
    let word = json!({"rateLimitReachedType": "workspace_member_usage_limit_reached"});
    assert!(limits.update(&saying(word)));
    assert!(is_reached(&limits));
}

#[test]
fn what_the_workspace_allows_is_told_from_the_plans_own_windows() {
    let is_workspaces = |limits: &Limits| limits.quota(before()).is_workspace_limit;
    assert!(is_workspaces(&read("memberCapReached")));
    for own in ["twoWindows", "reached", "reachedWithCredits", "noWindow"] {
        assert!(!is_workspaces(&read(own)), "{own}");
    }
    let mut limits = read("reached");
    let word = json!({"rateLimitReachedType": "workspace_owner_credits_depleted"});
    assert!(limits.update(&saying(word)));
    assert!(is_workspaces(&limits));
}

#[test]
fn a_change_of_plan_leaves_no_window_from_before() {
    let two = json!({
        "primary": {"usedPercent": 1, "windowDurationMins": 300},
        "secondary": {"usedPercent": 2, "windowDurationMins": 10_080},
    });
    let mut limits = read("monthAlone");
    assert!(limits.update(&saying(two)));
    assert_eq!(
        shares(&limits),
        [(FiveHour, 1, FIVE_HOURS), (Weekly, 2, WEEK)]
    );
    let month = json!({"primary": {"usedPercent": 3, "windowDurationMins": 43_200}});
    assert!(limits.update(&saying(month)));
    assert_eq!(shares(&limits), [(Weekly, 2, WEEK), (Other, 3, MONTH)]);
}

#[test]
fn a_reset_that_was_over_by_then_is_not_told() {
    let limits = read("twoWindows");
    let windows = limits.quota(second(1_798_048_447)).windows;
    assert_eq!(windows[0].resets_at, None);
    assert_eq!(windows[1].resets_at, Some(second(1_798_566_847)));
}

#[test]
fn what_cannot_be_read_takes_nothing_else_with_it() {
    let answer = told("read", "twoWindows");
    let own = "/rateLimitsByLimitId/codex";
    for (at, answer) in changes(&answer) {
        // An empty bucket is one without windows.
        if at == own {
            continue;
        }
        let read = Limits::read(&answer).unwrap_or_else(|| panic!("{at}: nothing of {answer}"));
        let shown = shares(&read);
        if !at.starts_with(&format!("{own}/primary")) {
            assert!(shown.iter().any(|window| window.2 == FIVE_HOURS), "{at}");
        }
        if !at.starts_with(&format!("{own}/secondary")) {
            assert!(shown.iter().any(|window| window.2 == WEEK), "{at}");
        }
    }
    for (at, params) in changes(&told("updated", "reached")) {
        let mut limits = read("twoWindows");
        limits.update(&params);
        assert_eq!(limits.windows.len(), 2, "{at}: {limits:?}");
    }
}

#[test]
fn what_says_nothing_of_the_limits_is_no_reading() {
    for answer in [
        json!(null),
        json!({}),
        json!({"rateLimits": null}),
        json!({"rateLimits": [], "rateLimitsByLimitId": 3}),
        json!({"error": {"code": -32600, "message": "authentication required"}}),
    ] {
        assert_eq!(Limits::read(&answer), None, "{answer}");
        assert!(!read("twoWindows").update(&answer), "{answer}");
    }
}
