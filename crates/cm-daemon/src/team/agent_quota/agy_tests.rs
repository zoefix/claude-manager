use serde_json::json;

use super::*;

/// QUOTAS 9.4's example report.
fn example() -> serde_json::Value {
    json!({"status": "SUCCESS", "response": "…", "num_turns": 0, "usage": {},
      "command": {"name": "usage", "data": {"groups": [
        {"name": "Gemini Models", "buckets": [{"id": "gemini-weekly",
          "name": "Weekly Limit Remaining", "window": "weekly", "remaining_fraction": 0.9548,
          "reset_time": "2026-11-21T02:28:26Z"}]},
        {"name": "Claude and GPT models", "buckets": [{"id": "3p-weekly", "window": "weekly",
          "remaining_fraction": 1, "reset_time": "2026-11-21T08:37:43Z"}]}]}}})
}

fn windows_of(report: &serde_json::Value) -> Option<Vec<super::super::window::Window>> {
    parse_report(report.to_string().as_bytes())
}

fn usage(groups: serde_json::Value) -> serde_json::Value {
    json!({"status": "SUCCESS", "command": {"name": "usage", "data": {"groups": groups}}})
}

#[test]
fn the_spec_example_gives_gemini_and_claude_gpt_weeks() {
    let windows = windows_of(&example()).unwrap();
    let shown: Vec<_> = windows
        .iter()
        .map(|window| (window.kind(), window.name.clone(), window.percent()))
        .collect();
    assert_eq!(
        shown,
        [
            ("seven_day_gemini".to_owned(), Some("Gemini".to_owned()), 5),
            (
                "seven_day_claude_gpt".to_owned(),
                Some("Claude/GPT".to_owned()),
                0
            ),
        ]
    );
    assert_eq!(windows[0].minutes, Some(10_080));
    assert!((windows[0].used_percent - 4.52).abs() < 1e-9);
    assert_eq!(
        windows[0].resets_at,
        "2026-11-21T02:28:26Z".parse::<Timestamp>().ok()
    );
}

/// SKW10WSD: agy 1.5.29 on Windows reports a five-hour and a weekly window per group.
#[test]
fn five_hour_and_weekly_windows_both_read() {
    let report = usage(json!([
        {"name": "Gemini Models", "buckets": [
            {"id": "gemini-5h", "window": "5h", "remaining_fraction": 0.75,
             "reset_time": "2026-12-11T15:00:00Z"},
            {"id": "gemini-weekly", "window": "weekly", "remaining_fraction": 0.5,
             "reset_time": "2026-12-15T00:00:00Z"},
        ]},
    ]));
    let windows = windows_of(&report).unwrap();
    let shown: Vec<_> = windows
        .iter()
        .map(|window| (window.kind(), window.minutes, window.percent()))
        .collect();
    assert_eq!(
        shown,
        [
            ("five_hour_gemini".to_owned(), Some(300), 25),
            ("seven_day_gemini".to_owned(), Some(10_080), 50),
        ]
    );
    assert_eq!(
        windows[0].resets_at,
        "2026-12-11T15:00:00Z".parse::<Timestamp>().ok()
    );
}

#[test]
fn camel_case_wins_over_snake_case_and_every_share_shape_reads() {
    let report = usage(json!([
        {"displayName": "Gemini Argon", "name": "Claude", "buckets": [
            {"bucketId": "session", "id": "weekly", "remainingFraction": 0.75,
             "remaining_fraction": 0.1},
            {"window": "7d", "remainingFraction": {"case": "remainingFraction", "value": 0.4}},
        ]},
        {"name": "Experimental", "buckets": [
            {"window": "five_hour", "remaining": {"remainingFraction": 0.9},
             "resetTime": 1_794_897_479},
        ]},
    ]));
    let windows = windows_of(&report).unwrap();
    let shown: Vec<_> = windows
        .iter()
        .map(|window| (window.kind(), window.percent()))
        .collect();
    assert_eq!(
        shown,
        [
            ("five_hour_gemini_argon".to_owned(), 25),
            ("seven_day_gemini_argon".to_owned(), 60),
            ("five_hour_experimental".to_owned(), 10),
        ]
    );
    assert_eq!(
        windows[2].resets_at,
        Timestamp::from_second(1_794_897_479).ok()
    );
}

#[test]
fn disabled_and_unknown_buckets_are_skipped() {
    let report = usage(json!([{"name": "Gemini", "buckets": [
        {"window": "weekly", "disabled": true, "remaining_fraction": 0.2},
        {"window": "monthly", "remaining_fraction": 0.2},
        {"window": "weekly", "remaining_fraction": "0.2"},
        {"window": "weekly", "remaining_fraction": 0.5},
    ]}]));
    let windows = windows_of(&report).unwrap();
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].percent(), 50);
}

#[test]
fn anything_but_a_successful_usage_report_with_windows_is_none() {
    let mut failed = example();
    failed["status"] = json!("FAILED");
    assert_eq!(windows_of(&failed), None);
    let mut other = example();
    other["command"]["name"] = json!("status");
    assert_eq!(windows_of(&other), None);
    assert_eq!(windows_of(&usage(json!([]))), None, "no window");
    assert_eq!(
        windows_of(&usage(
            json!([{"name": "Gemini", "buckets": [{"window": "monthly"}]}])
        )),
        None
    );
    assert_eq!(parse_report(b"Signed out. Run agy to sign in."), None);
    assert_eq!(parse_report(b""), None);
}

#[test]
fn only_plain_versions_from_1_1_11_on_are_accepted() {
    let accepted = |text: &str| parse_version(text.as_bytes()).is_some_and(|v| v >= MINIMUM);
    assert!(!accepted("1.1.10"));
    assert!(accepted("1.1.11"));
    assert!(accepted("1.5.20\n"));
    assert!(accepted(" 2.0.0 "));
    for garbage in [
        "",
        "1.2",
        "1.2.3.4",
        "v1.2.3",
        "1.2.x",
        "1..3",
        "agy 1.5.9",
        "１.2.3",
    ] {
        assert_eq!(parse_version(garbage.as_bytes()), None, "{garbage}");
    }
}

#[test]
fn the_report_folder_puts_failing_openers_first() {
    let folder = private_folder().unwrap();
    let env = environment(
        vec![
            ("PATH".to_owned(), "/opt/bin:/usr/bin".to_owned()),
            ("BROWSER".to_owned(), "firefox".to_owned()),
            ("HOME".to_owned(), "/Users/me".to_owned()),
        ],
        folder.path(),
    )
    .unwrap();
    let get = |name: &str| {
        env.iter()
            .filter(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
            .collect::<Vec<_>>()
    };
    let folder_text = folder.path().to_str().unwrap();
    let separator = if cfg!(windows) { ';' } else { ':' };
    assert_eq!(
        get("PATH"),
        [format!("{folder_text}{separator}/opt/bin:/usr/bin")]
    );
    assert_eq!(
        get("BROWSER"),
        [folder.path().join(STUBS[0]).to_str().unwrap()]
    );
    assert_eq!(get("AGY_CLI_DISABLE_AUTO_UPDATE"), ["true"]);
    assert_eq!(get("HOME"), ["/Users/me"]);
    for name in STUBS {
        let text = fs::read_to_string(folder.path().join(name)).unwrap();
        assert_eq!(text, STUB_TEXT);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(folder.path()), 0o700);
        assert_eq!(mode(&folder.path().join("open")), 0o700);
    }
}

#[cfg(unix)]
#[path = "agy_run_tests.rs"]
mod run;
