//! `fixtures/codex-quota-cases.json` is Agent Speed's `spec/fixtures/quota-cases.json` key
//! `codex`, the reference outcome of its Python reader (`spec/tools/quota_reference.py`).

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, ToSpan};
use serde::Deserialize;
use serde_json::{Value, json};
use tempfile::TempDir;

use super::lines::{self, Origin};
use super::*;

#[derive(Deserialize)]
struct Cases {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    lines: Vec<CaseLine>,
    expected: Option<Expected>,
}

#[derive(Deserialize)]
struct CaseLine {
    line: Value,
    #[serde(default)]
    copied: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Expected {
    observed_ms: i64,
    windows: Vec<ExpectedWindow>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExpectedWindow {
    kind: String,
    minutes: u32,
    used_percent: f64,
    resets_at_ms: Option<i64>,
}

fn cases() -> Vec<Case> {
    let cases: Cases =
        serde_json::from_str(include_str!("fixtures/codex-quota-cases.json")).unwrap();
    assert_eq!(cases.cases.len(), 9);
    cases.cases
}

fn assert_matches(name: &str, snapshot: Option<&Snapshot>, expected: Option<&Expected>) {
    let (Some(snapshot), Some(expected)) = (snapshot, expected) else {
        assert_eq!(snapshot.is_some(), expected.is_some(), "{name}");
        return;
    };
    assert_eq!(snapshot.source, TeamQuotaSource::CodexRecords, "{name}");
    assert_eq!(
        snapshot.observed_at.as_millisecond(),
        expected.observed_ms,
        "{name}"
    );
    assert_eq!(snapshot.windows.len(), expected.windows.len(), "{name}");
    for (window, expected) in snapshot.windows.iter().zip(&expected.windows) {
        match expected.kind.as_str() {
            "fiveHour" => assert_eq!(window.kind(), "five_hour", "{name}"),
            "sevenDay" => assert_eq!(window.kind(), "seven_day", "{name}"),
            _ => assert_eq!(window.minutes, Some(expected.minutes), "{name}"),
        }
        assert_eq!(window.name, None, "{name}");
        assert!(
            (window.used_percent - expected.used_percent).abs() < 1e-9,
            "{name}"
        );
        let resets_at = window.resets_at.map(Timestamp::as_millisecond);
        assert_eq!(resets_at, expected.resets_at_ms, "{name}");
    }
}

#[test]
fn every_reference_case_reads_as_agent_speed_reads_it() {
    for case in cases() {
        let mut newest = None;
        for line in &case.lines {
            // Copied history, told apart by a rollout that started an hour after the line.
            let mut origin = if line.copied {
                let at: Timestamp = line.line["timestamp"].as_str().unwrap().parse().unwrap();
                let created = at.checked_add(SignedDuration::from_hours(1)).unwrap();
                Origin::of_first_line(meta(&created.to_string(), None).as_bytes())
            } else {
                Origin::default()
            };
            take(
                line.line.to_string().as_bytes(),
                &mut origin,
                &mut newest,
                Timestamp::now(),
            );
        }
        assert_matches(&case.name, newest.as_ref(), case.expected.as_ref());
    }
}

#[test]
fn every_reference_case_reads_the_same_from_a_rollout() {
    for case in cases() {
        let home = Home::new();
        // A paginated sub-agent whose own lines start at ordinal 2: copied lines sit below.
        let mut text = meta("2025-01-01T00:00:00Z", Some(2));
        for (index, line) in case.lines.iter().enumerate() {
            let mut line = line_with(&line.line, if line.copied { 1 } else { index + 2 });
            line.push('\n');
            text.push_str(&line);
        }
        home.write(&home.day(0), "rollout-case.jsonl", &text);
        let mut records = CodexRecords::default();
        let snapshot = records.read(&home.codex, home.now);
        assert_matches(&case.name, snapshot.as_ref(), case.expected.as_ref());
    }
}

#[test]
fn appended_lines_are_read_without_reading_old_bytes_again() {
    let home = Home::new();
    let path = home.write(
        &home.day(0),
        "rollout-a.jsonl",
        &(meta(&home.ago(3600), None) + &count(&home.ago(600), 10.0)),
    );
    let mut records = CodexRecords::default();
    assert_eq!(records.poll(&home.codex, home.now), size(&path));
    assert_eq!(used(&records), Some(10.0));
    let more = count(&home.ago(300), 20.0);
    append(&path, &more);
    assert_eq!(records.poll(&home.codex, home.later(60)), more.len() as u64);
    assert_eq!(used(&records), Some(20.0));
    assert_eq!(records.files[&path].offset, size(&path));
    assert_eq!(records.poll(&home.codex, home.later(120)), 0, "nothing new");
}

#[test]
fn a_record_dated_far_ahead_is_skipped_and_one_just_ahead_reads_as_now() {
    let home = Home::new();
    let path = home.write(
        &home.day(0),
        "rollout-a.jsonl",
        &(meta(&home.ago(3600), None) + &count(&home.ago(600), 10.0)),
    );
    let mut records = CodexRecords::default();
    records.poll(&home.codex, home.now);
    append(&path, &count(&home.later(3600).to_string(), 90.0));
    records.poll(&home.codex, home.later(60));
    assert_eq!(used(&records), Some(10.0), "an hour ahead is not believed");
    append(&path, &count(&home.later(180).to_string(), 30.0));
    let snapshot = records.read(&home.codex, home.later(120)).unwrap();
    assert_eq!(snapshot.windows[0].used_percent, 30.0);
    assert_eq!(
        snapshot.observed_at,
        home.later(120),
        "a minute ahead reads as now, never later"
    );
}

#[test]
fn a_huge_rollout_is_read_only_at_its_end_with_its_first_line() {
    let home = Home::new();
    let mut text = meta(&home.ago(3600), None);
    text.push_str(&count(&home.ago(3000), 5.0));
    let filler = format!(
        "{}\n",
        json!({"timestamp": home.ago(3000), "type": "response_item",
               "payload": {"type": "message", "role": "assistant", "content": "x".repeat(1000)}})
    );
    text.push_str(&filler.repeat(5000));
    // Older than its rollout: copied from the parent thread.
    text.push_str(&count(&home.ago(7200), 99.0));
    let path = home.write(&home.day(0), "rollout-huge.jsonl", &text);
    let mut records = CodexRecords::default();
    let read = records.poll(&home.codex, home.now);
    assert!(
        read <= TAIL + 1 + CHUNK as u64,
        "{read} bytes of {}",
        size(&path)
    );
    assert_eq!(
        used(&records),
        None,
        "the early line is not read, the copied one is skipped"
    );
    append(&path, &count(&home.ago(60), 42.0));
    records.poll(&home.codex, home.later(60));
    assert_eq!(used(&records), Some(42.0));
}

#[test]
fn an_unfinished_last_line_is_read_once_it_ends() {
    let home = Home::new();
    let line = count(&home.ago(60), 33.0);
    let (start, end) = line.split_at(line.len() / 2);
    let path = home.write(
        &home.day(0),
        "rollout-a.jsonl",
        &(meta(&home.ago(3600), None) + start),
    );
    let mut records = CodexRecords::default();
    records.poll(&home.codex, home.now);
    assert_eq!(used(&records), None);
    append(&path, end);
    assert_eq!(records.poll(&home.codex, home.later(60)), end.len() as u64);
    assert_eq!(used(&records), Some(33.0));
}

#[test]
fn day_folders_older_than_a_week_are_never_listed() {
    let home = Home::new();
    home.write(
        &home.day(9),
        "rollout-old.jsonl",
        &count(&home.ago(10), 77.0),
    );
    home.write(
        &home.day(6),
        "rollout-week.jsonl",
        &count(&home.ago(120), 66.0),
    );
    let mut records = CodexRecords::default();
    records.poll(&home.codex, home.now);
    assert_eq!(used(&records), Some(66.0));
    assert_eq!(records.files.len(), 1);
}

#[test]
fn archived_rollouts_written_this_week_are_read() {
    let home = Home::new();
    let archive = home.codex.join("archived_sessions");
    fs::create_dir_all(&archive).unwrap();
    home.write(&archive, "rollout-a.jsonl", &count(&home.ago(60), 55.0));
    let old = home.write(&archive, "rollout-b.jsonl", &count(&home.ago(10), 99.0));
    set_modified(&old, &home.ago(10 * 86_400));
    let mut records = CodexRecords::default();
    records.poll(&home.codex, home.now);
    assert_eq!(used(&records), Some(55.0));
}

#[test]
fn rollouts_older_than_the_newest_reading_wait_for_new_lines() {
    let home = Home::new();
    let newer = home.write(&home.day(0), "rollout-b.jsonl", &count(&home.ago(60), 50.0));
    let older = home.write(&home.day(1), "rollout-a.jsonl", &count(&home.ago(30), 60.0));
    set_modified(&older, &home.ago(7200));
    let mut records = CodexRecords::default();
    assert_eq!(records.poll(&home.codex, home.now), size(&newer));
    assert_eq!(used(&records), Some(50.0), "the older rollout was not read");
    let more = count(&home.ago(5), 70.0);
    append(&older, &more);
    let read = records.poll(&home.codex, home.later(60));
    assert_eq!(
        read,
        more.len() as u64 + 1 + size(&older),
        "its new lines, the byte before them, and its first line, all of this small file"
    );
    assert_eq!(used(&records), Some(70.0));
}

#[test]
fn a_rewritten_rollout_is_read_again_from_its_start() {
    let home = Home::new();
    let path = home.write(
        &home.day(0),
        "rollout-a.jsonl",
        &(meta(&home.ago(3600), None) + &count(&home.ago(120), 10.0)),
    );
    let mut records = CodexRecords::default();
    records.poll(&home.codex, home.now);
    fs::write(&path, count(&home.ago(30), 20.0)).unwrap();
    assert_eq!(records.poll(&home.codex, home.later(60)), size(&path));
    assert_eq!(used(&records), Some(20.0));
}

#[test]
fn over_long_lines_are_skipped() {
    let home = Home::new();
    let mut long = count(&home.ago(10), 99.0);
    long.insert_str(1, &format!("\"padding\":\"{}\",", "y".repeat(MAX_LINE)));
    let text = meta(&home.ago(3600), None) + &long + &count(&home.ago(60), 12.0);
    home.write(&home.day(0), "rollout-a.jsonl", &text);
    let mut records = CodexRecords::default();
    records.poll(&home.codex, home.now);
    assert_eq!(used(&records), Some(12.0));
}

#[test]
fn a_new_rollout_is_found_once_its_folder_changes() {
    let home = Home::new();
    let today = home.day(0);
    home.write(&today, "rollout-a.jsonl", &count(&home.ago(600), 10.0));
    let mut records = CodexRecords::default();
    records.poll(&home.codex, home.now);
    // Some systems keep a folder's time only to a few milliseconds.
    std::thread::sleep(Duration::from_millis(20));
    home.write(&today, "rollout-b.jsonl", &count(&home.ago(60), 30.0));
    records.poll(&home.codex, home.later(60));
    assert_eq!(used(&records), Some(30.0));
}

#[test]
fn links_and_other_files_are_never_read() {
    let home = Home::new();
    let today = home.day(0);
    home.write(&today, "notes.jsonl", &count(&home.ago(60), 88.0));
    let outside = home.write(
        home.dir.path(),
        "rollout-outside.jsonl",
        &count(&home.ago(60), 99.0),
    );
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, today.join("rollout-link.jsonl")).unwrap();
    let _ = outside;
    let mut records = CodexRecords::default();
    records.poll(&home.codex, home.now);
    assert_eq!(used(&records), None);
    assert!(records.files.is_empty());
}

#[test]
fn a_reached_limit_marks_the_fullest_window() {
    let at = Timestamp::from_second(1_794_337_200).unwrap();
    let limits = |five: f64, week: f64| {
        json!({"limit_id": "codex", "rate_limit_reached_type": "rate_limit_reached",
               "primary": {"used_percent": five, "window_minutes": 300, "resets_at": 1_794_354_000},
               "secondary": {"used_percent": week, "window_minutes": 10080, "resets_at": 1_794_897_479}})
    };
    let windows = lines::windows(limits(80.0, 60.0).as_object().unwrap(), at);
    let limited: Vec<bool> = windows.iter().map(|window| window.is_limited).collect();
    assert_eq!(limited, [true, false]);
    let windows = lines::windows(limits(80.0, 100.0).as_object().unwrap(), at);
    let limited: Vec<bool> = windows.iter().map(|window| window.is_limited).collect();
    assert_eq!(limited, [false, true], "the full one already says so");
    let mut on_credits = limits(100.0, 100.0);
    on_credits["credits"] = json!({"has_credits": true, "unlimited": false, "balance": "5"});
    let windows = lines::windows(on_credits.as_object().unwrap(), at);
    assert!(
        windows.iter().all(|window| !window.is_limited),
        "credits left carry it past them"
    );
}

#[test]
fn the_codex_home_follows_the_agent_environment() {
    let home = Path::new("/Users/someone");
    let env = |value: &str| vec![("CODEX_HOME".to_owned(), value.to_owned())];
    assert_eq!(codex_home(home, &[]), home.join(".codex"));
    let elsewhere = if cfg!(windows) {
        r"D:\Work\codex"
    } else {
        "/Volumes/Work/codex"
    };
    assert_eq!(codex_home(home, &env(elsewhere)), Path::new(elsewhere));
    assert_eq!(
        codex_home(home, &env("relative/codex")),
        home.join(".codex")
    );
    assert_eq!(codex_home(home, &env("")), home.join(".codex"));
}

struct Home {
    dir: TempDir,
    codex: PathBuf,
    now: Timestamp,
}

impl Home {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let codex = dir.path().join(".codex");
        Self {
            dir,
            codex,
            now: Timestamp::now(),
        }
    }

    fn day(&self, days_ago: i64) -> PathBuf {
        let day = self
            .now
            .to_zoned(TimeZone::system())
            .date()
            .checked_sub(days_ago.days())
            .unwrap();
        let folder = self
            .codex
            .join("sessions")
            .join(format!("{:04}", day.year()))
            .join(format!("{:02}", day.month()))
            .join(format!("{:02}", day.day()));
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn ago(&self, seconds: i64) -> String {
        self.now
            .checked_sub(SignedDuration::from_secs(seconds))
            .unwrap()
            .to_string()
    }

    fn later(&self, seconds: i64) -> Timestamp {
        self.now
            .checked_add(SignedDuration::from_secs(seconds))
            .unwrap()
    }

    fn write(&self, folder: &Path, name: &str, text: &str) -> PathBuf {
        let path = folder.join(name);
        fs::write(&path, text).unwrap();
        path
    }
}

fn meta(at: &str, first_ordinal: Option<u64>) -> String {
    let mut payload = json!({"id": "thread", "timestamp": at, "cwd": "/work"});
    if let Some(first) = first_ordinal {
        payload["subagent_history_start_ordinal"] = json!(first);
        payload["history_mode"] = json!("paginated");
    }
    format!(
        "{}\n",
        json!({"timestamp": at, "ordinal": 0, "type": "session_meta", "payload": payload})
    )
}

fn count(at: &str, used: f64) -> String {
    format!(
        "{}\n",
        json!({"timestamp": at, "type": "event_msg", "payload": {"type": "token_count",
               "info": {}, "rate_limits": {"limit_id": "codex", "secondary": null,
               "primary": {"used_percent": used, "window_minutes": 10080, "resets_at": 1_894_897_479}}}})
    )
}

fn line_with(line: &Value, ordinal: usize) -> String {
    let mut line = line.clone();
    line["ordinal"] = json!(ordinal);
    line.to_string()
}

fn used(records: &CodexRecords) -> Option<f64> {
    Some(records.newest.as_ref()?.windows.first()?.used_percent)
}

fn size(path: &Path) -> u64 {
    fs::metadata(path).unwrap().len()
}

fn append(path: &Path, text: &str) {
    let mut file = OpenOptions::new().append(true).open(path).unwrap();
    file.write_all(text.as_bytes()).unwrap();
}

fn set_modified(path: &Path, at: &str) {
    let at: Timestamp = at.parse().unwrap();
    let file = OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(SystemTime::from(at)).unwrap();
}
