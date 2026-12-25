use pretty_assertions::assert_eq;

use super::*;

fn at(minutes: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + minutes * 60).unwrap()
}

fn limited(kind: &str, observed: i64, until: i64) -> UsageWindow {
    UsageWindow {
        kind: kind.to_owned(),
        used_percent: Some(100),
        resets_at: Some(at(until)),
        is_limited: true,
        observed_at: at(observed),
        limited_until: at(until),
    }
}

fn room(kind: &str, observed: i64) -> UsageWindow {
    UsageWindow {
        is_limited: false,
        used_percent: Some(3),
        ..limited(kind, observed, 300)
    }
}

fn events(outcome: &Outcome) -> Vec<(&str, AlertEvent)> {
    outcome
        .alerts
        .iter()
        .map(|alert| (alert.kind.as_str(), alert.event))
        .collect()
}

#[test]
fn a_reached_limit_is_told_once_and_its_end_once() {
    let account = InstanceId::generate();
    let mut alerts = Alerts::default();
    let reached = alerts.observe(account, "Work", &[limited("five_hour", 0, 120)], at(1));
    assert_eq!(
        events(&reached),
        [("five_hour", AlertEvent::Reached { until: at(120) })]
    );
    assert_eq!(reached.alerts[0].name, "Work");
    assert_eq!(reached.records.len(), 1);
    let again = alerts.observe(account, "Work", &[limited("five_hour", 5, 120)], at(6));
    assert_eq!(
        again,
        Outcome::default(),
        "the same limit is not told twice"
    );
    // The window reset: its reading no longer counts.
    let back = alerts.observe(account, "Work", &[], at(121));
    assert_eq!(events(&back), [("five_hour", AlertEvent::Restored)]);
    assert_eq!(back.records[0].restored_at, Some(at(121)));
    assert_eq!(
        alerts.observe(account, "Work", &[], at(130)),
        Outcome::default()
    );
    // A later limit of the same window is news again.
    let next = alerts.observe(account, "Work", &[limited("five_hour", 300, 420)], at(300));
    assert_eq!(
        events(&next),
        [("five_hour", AlertEvent::Reached { until: at(420) })]
    );
}

#[test]
fn a_later_reading_with_room_ends_it_and_a_moved_reset_is_kept_quietly() {
    let account = InstanceId::generate();
    let mut alerts = Alerts::default();
    alerts.observe(account, "Work", &[limited("seven_day", 0, 5000)], at(0));
    let moved = alerts.observe(account, "Work", &[limited("seven_day", 10, 5100)], at(10));
    assert!(moved.alerts.is_empty());
    assert_eq!(moved.records[0].until, Some(at(5100)));
    let back = alerts.observe(account, "Work", &[room("seven_day", 20)], at(20));
    assert_eq!(events(&back), [("seven_day", AlertEvent::Restored)]);
}

#[test]
fn a_restart_repeats_nothing() {
    let account = InstanceId::generate();
    let mut before = Alerts::default();
    let reached = before.observe(account, "Work", &[limited("five_hour", 0, 120)], at(1));
    let mut after = Alerts::load(reached.records);
    assert_eq!(after.open(), [account]);
    assert_eq!(
        after.observe(account, "Work", &[limited("five_hour", 0, 120)], at(2)),
        Outcome::default()
    );
    let back = after.observe(account, "Work", &[], at(200));
    let mut once_more = Alerts::load(back.records);
    assert!(once_more.open().is_empty());
    assert_eq!(
        once_more.observe(account, "Work", &[], at(201)),
        Outcome::default()
    );
}

#[test]
fn an_old_limit_is_kept_without_news_and_its_end_is_still_told() {
    let account = InstanceId::generate();
    let mut alerts = Alerts::default();
    let stale = alerts.observe(account, "Work", &[limited("seven_day", 0, 9000)], at(120));
    assert!(stale.alerts.is_empty());
    assert_eq!(stale.records.len(), 1);
    let back = alerts.observe(account, "Work", &[], at(9001));
    assert_eq!(events(&back), [("seven_day", AlertEvent::Restored)]);
}

#[test]
fn each_window_and_each_account_stand_apart_and_odd_windows_say_nothing() {
    let (work, demo) = (InstanceId::generate(), InstanceId::generate());
    let mut alerts = Alerts::default();
    let both = alerts.observe(
        work,
        "Work",
        &[
            limited("five_hour", 0, 120),
            limited("seven_day_opus", 0, 5000),
            limited("spend_limit", 0, 5000),
        ],
        at(1),
    );
    assert_eq!(both.alerts.len(), 2);
    alerts.observe(demo, "Demo", &[limited("five_hour", 0, 60)], at(1));
    let one_back = alerts.observe(work, "Work", &[limited("seven_day_opus", 0, 5000)], at(2));
    assert_eq!(events(&one_back), [("five_hour", AlertEvent::Restored)]);
    assert_eq!(alerts.open(), {
        let mut open = vec![work, demo];
        open.sort();
        open
    });
    alerts.forget(demo);
    assert_eq!(alerts.open(), [work]);
}

/// A window of Codex's `minutes` long, `percent` used, that starts afresh at `until`.
fn window(minutes: u32, percent: u8, until: i64) -> CodexQuotaWindow {
    CodexQuotaWindow {
        kind: CodexWindowKind::of(Some(minutes)),
        percent,
        resets_at: Some(at(until)),
        minutes: Some(minutes),
    }
}

/// What Codex said at `read`; a full window is a reached limit.
fn codex(read: i64, windows: &[CodexQuotaWindow]) -> CodexQuota {
    CodexQuota {
        windows: windows.to_vec(),
        is_reached: windows.iter().any(|window| window.percent >= 100),
        is_workspace_limit: false,
        plan: None,
        read_at: Some(at(read)),
    }
}

const FIVE_HOURS: u32 = 300;
const WEEK: u32 = 10_080;

#[test]
fn whose_a_window_is_follows_its_name() {
    for (kind, provider, name) in [
        ("five_hour", Provider::Claude, "five_hour"),
        ("seven_day_opus", Provider::Claude, "seven_day_opus"),
        ("codex_five_hour", Provider::Codex, "five_hour"),
        ("codex_weekly", Provider::Codex, "seven_day"),
        ("codex_other", Provider::Codex, "other"),
        ("codex_workspace", Provider::Codex, "workspace"),
    ] {
        assert_eq!(whose(kind), (provider, name), "{kind}");
        assert!(is_quota_kind(kind), "{kind}");
    }
}

#[test]
fn both_providers_reach_their_limits_and_are_back_each_on_its_own() {
    let account = InstanceId::generate();
    let mut alerts = Alerts::default();
    let claude = alerts.observe(account, "Work", &[limited("five_hour", 0, 120)], at(1));
    assert_eq!(
        events(&claude),
        [("five_hour", AlertEvent::Reached { until: at(120) })]
    );
    let used_up = codex(1, &[window(FIVE_HOURS, 100, 90), window(WEEK, 41, 5000)]);
    let own = alerts.observe_codex(account, "Work", Some(&used_up), at(1));
    assert_eq!(
        events(&own),
        [("codex_five_hour", AlertEvent::Reached { until: at(90) })]
    );

    // Only one was read again: the other is as it was.
    let same = &[limited("five_hour", 5, 120)];
    assert_eq!(
        alerts.observe(account, "Work", same, at(6)),
        Outcome::default()
    );
    assert_eq!(
        alerts.observe_codex(account, "Work", Some(&used_up), at(7)),
        Outcome::default()
    );

    let room = codex(80, &[window(FIVE_HOURS, 3, 380), window(WEEK, 42, 5000)]);
    let back = alerts.observe_codex(account, "Work", Some(&room), at(80));
    assert_eq!(events(&back), [("codex_five_hour", AlertEvent::Restored)]);
    assert_eq!(
        alerts.observe(account, "Work", same, at(81)),
        Outcome::default()
    );
    assert_eq!(alerts.open(), [account], "Claude's still stands");
    let back = alerts.observe(account, "Work", &[], at(121));
    assert_eq!(events(&back), [("five_hour", AlertEvent::Restored)]);
    assert!(alerts.open().is_empty());
}

#[test]
fn a_codex_with_a_week_alone_is_told_of_that_alone() {
    let account = InstanceId::generate();
    let mut alerts = Alerts::default();
    let week = codex(0, &[window(WEEK, 100, 5000)]);
    let reached = alerts.observe_codex(account, "Work", Some(&week), at(1));
    assert_eq!(
        events(&reached),
        [("codex_weekly", AlertEvent::Reached { until: at(5000) })]
    );
    let back = alerts.observe_codex(account, "Work", Some(&week), at(5000));
    assert_eq!(events(&back), [("codex_weekly", AlertEvent::Restored)]);
}

/// An API key has none.
#[test]
fn a_codex_without_windows_says_nothing() {
    let account = InstanceId::generate();
    let mut alerts = Alerts::default();
    for quota in [None, Some(&codex(0, &[]))] {
        let outcome = alerts.observe_codex(account, "Work", quota, at(1));
        assert_eq!(outcome, Outcome::default());
    }
    assert_eq!(alerts.next_end(at(1)), None);
}

/// Linux may be off by then: nobody reads it again.
#[test]
fn a_limit_of_codexs_ends_by_the_clock() {
    let account = InstanceId::generate();
    let mut alerts = Alerts::default();
    let both = codex(0, &[window(FIVE_HOURS, 100, 90), window(WEEK, 100, 5000)]);
    alerts.observe(account, "Work", &[limited("five_hour", 0, 60)], at(1));
    alerts.observe_codex(account, "Work", Some(&both), at(1));
    assert_eq!(alerts.next_end(at(1)), Some(at(90)));
    let one = alerts.observe_codex(account, "Work", Some(&both), at(90));
    assert_eq!(events(&one), [("codex_five_hour", AlertEvent::Restored)]);
    assert_eq!(alerts.next_end(at(90)), Some(at(5000)));

    // Read anew after its end, with no word of the next one.
    let mut unsaid = codex(91, &[window(FIVE_HOURS, 100, 90)]);
    unsaid.windows[0].resets_at = None;
    let outcome = alerts.observe_codex(account, "Work", Some(&unsaid), at(91));
    assert_eq!(events(&outcome), [("codex_weekly", AlertEvent::Restored)]);
}

#[test]
fn a_limit_of_codexs_that_no_longer_says_when_it_ends_keeps_the_end_it_had() {
    let account = InstanceId::generate();
    let mut alerts = Alerts::default();
    let mut week = codex(0, &[window(WEEK, 100, 5000)]);
    alerts.observe_codex(account, "Work", Some(&week), at(1));
    week.windows[0].resets_at = None;
    assert_eq!(
        alerts.observe_codex(account, "Work", Some(&week), at(2)),
        Outcome::default()
    );
}

#[test]
fn whoever_signs_out_hears_of_no_limit_that_is_over() {
    let account = InstanceId::generate();
    let mut alerts = Alerts::default();
    let week = codex(0, &[window(WEEK, 100, 5000)]);
    alerts.observe_codex(account, "Work", Some(&week), at(1));
    let gone = alerts.observe_codex(account, "Work", None, at(2));
    assert!(gone.alerts.is_empty());
    assert_eq!(gone.records[0].restored_at, Some(at(2)));
    assert!(alerts.open().is_empty());
}

#[test]
fn what_the_workspace_allows_is_told_without_a_time_and_apart_from_the_windows() {
    let account = InstanceId::generate();
    let mut alerts = Alerts::default();
    let mut capped = codex(0, &[window(FIVE_HOURS, 100, 90), window(WEEK, 30, 5000)]);
    capped.is_workspace_limit = true;
    let reached = alerts.observe_codex(account, "Work", Some(&capped), at(1));
    assert_eq!(
        events(&reached),
        [("codex_workspace", AlertEvent::ReachedUndated)]
    );
    assert_eq!(reached.records[0].until, None);
    assert_eq!(alerts.next_end(at(1)), None);
    assert_eq!(
        alerts.observe_codex(account, "Work", Some(&capped), at(2000)),
        Outcome::default()
    );
    let room = codex(2001, &[window(FIVE_HOURS, 20, 2200)]);
    let back = alerts.observe_codex(account, "Work", Some(&room), at(2001));
    assert_eq!(events(&back), [("codex_workspace", AlertEvent::Restored)]);
}

/// Neither five hours nor a week: they go by one name, until the later of them ends.
#[test]
fn windows_of_any_other_length_are_one_limit() {
    let account = InstanceId::generate();
    let mut alerts = Alerts::default();
    let mut nameless = window(FIVE_HOURS, 100, 700);
    nameless.minutes = None;
    nameless.kind = CodexWindowKind::Other;
    let quota = codex(0, &[window(43_200, 100, 5000), nameless]);
    let reached = alerts.observe_codex(account, "Work", Some(&quota), at(1));
    assert_eq!(
        events(&reached),
        [("codex_other", AlertEvent::Reached { until: at(5000) })]
    );
}
