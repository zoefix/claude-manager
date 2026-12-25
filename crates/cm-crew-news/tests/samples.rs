//! Each kind of news as the daemon says it, from `newsLines.json` beside this crate, read as the
//! desktop reads it (`newsLines.test.ts`): a kind the daemon adds there fails here until it is
//! read here too.

mod desktop;

use std::collections::BTreeSet;

use cm_crew_news::{Entry, Label, Part, Said, read, read_post};
use desktop::{parts_json, pass_up, reason, said_json, standing, window_name};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const LINES: &str = include_str!("../newsLines.json");

/// Every kind the desktop knows, as `newsLines.ts` names them.
const KINDS: [&str; 59] = [
    "question",
    "approval",
    "approvalSame",
    "done",
    "stopped",
    "stoppedByPlugin",
    "stuckGone",
    "stuckDiscarded",
    "resting",
    "restingUnknown",
    "unavailable",
    "memberBack",
    "lineupApplied",
    "lineupDismissed",
    "paused",
    "resumed",
    "pausedByPlugin",
    "resumedByPlugin",
    "movedIn",
    "jobExited",
    "jobStopped",
    "jobUnknown",
    "watchMet",
    "watchCancelled",
    "watchCancelledByPlugin",
    "watchMissed",
    "watchAgain",
    "watchEnded",
    "handInMerged",
    "handInRejected",
    "handInReturned",
    "handInKept",
    "handInWithdrawn",
    "handInWaits",
    "review",
    "silent",
    "quota",
    "quotaRunsOut",
    "variantsMerged",
    "variantsSettled",
    "outsideScope",
    "chatsBusy",
    "userAnswered",
    "userDismissed",
    "disksLow",
    "boardQuestion",
    "boardPost",
    "boardSettled",
    "boardBraked",
    "boardLine",
    "boardAnswered",
    "boardMerged",
    "boardLanded",
    "boardOverlap",
    "verify",
    "noProgress",
    "merges",
    "ruleDecided",
    "nextAccount",
];

/// Every kind of Claude Manager's own board posts the desktop knows (`postLines`).
const POST_KINDS: [&str; 10] = [
    "postMerged",
    "postGoalMerged",
    "postLanded",
    "postOverlap",
    "postHandoff",
    "reviewVerdict",
    "reviewSentBack",
    "reviewNote",
    "reviewFixed",
    "reviewRoundsOver",
];

fn lines() -> Value {
    serde_json::from_str(LINES).expect("newsLines.json is JSON")
}

fn listed(lines: &Value) -> &Vec<Value> {
    lines["entries"].as_array().expect("entries")
}

fn sample(lines: &Value, name: &str) -> String {
    listed(lines)
        .iter()
        .find(|entry| entry["name"] == name)
        .and_then(|entry| entry["text"].as_str())
        .unwrap_or_else(|| panic!("no sample {name}"))
        .to_owned()
}

fn told(lines: &Value, entries: &[&str]) -> String {
    let head = lines["head"].as_str().expect("head");
    format!("{head}\n{}\n", entries.join("\n\n"))
}

fn only(text: &str) -> Entry {
    let news = read(text).expect("news");
    assert_eq!(news.entries.len(), 1, "{text}");
    news.entries.into_iter().next().expect("one entry")
}

fn plain(text: &str) -> Part {
    Part {
        label: None,
        text: text.into(),
    }
}

#[test]
fn reads_each_kind_as_the_daemon_says_it() {
    let lines = lines();
    assert_eq!(lines["boundary"], "0123456789ab");
    assert!(listed(&lines).len() >= KINDS.len());
    for case in listed(&lines) {
        let name = case["name"].as_str().expect("name");
        let text = case["text"].as_str().expect("text");
        let news = read(&told(&lines, &[text])).expect(name);
        assert_eq!(news.more, 0, "{name}");
        assert_eq!(news.entries.len(), 1, "{name}");
        let entry = &news.entries[0];
        let said = entry.said.as_ref().unwrap_or_else(|| panic!("{name}"));
        assert_eq!(said_json(said), case["said"], "{name}");
        assert_eq!(parts_json(&entry.parts), case["parts"], "{name}");
        assert!(!entry.original.contains("Next: "), "{name}");
        assert!(!entry.original.contains(" (t0000"), "{name}");
    }
}

#[test]
fn knows_every_kind_and_every_way_the_desktop_knows() {
    let lines = lines();
    let read_all: Vec<Said> = listed(&lines)
        .iter()
        .filter_map(|entry| only(&told(&lines, &[entry["text"].as_str()?])).said)
        .collect();
    let kinds: BTreeSet<String> = read_all
        .iter()
        .map(|said| said_json(said)["kind"].as_str().unwrap_or("").to_owned())
        .collect();
    let known: BTreeSet<String> = KINDS.iter().map(|kind| (*kind).to_owned()).collect();
    assert_eq!(kinds, known);
    let listed_kinds: BTreeSet<String> = listed(&lines)
        .iter()
        .filter_map(|entry| Some(entry["said"]["kind"].as_str()?.to_owned()))
        .collect();
    assert_eq!(listed_kinds, known);
    let ways = |way: fn(&Said) -> Option<&'static str>| -> BTreeSet<&'static str> {
        read_all.iter().filter_map(way).collect()
    };
    let hows = ways(|said| match said {
        Said::Done { how, .. } => Some(standing(*how)),
        _ => None,
    });
    let reasons = ways(|said| match said {
        Said::Stopped { reason: why, .. } => Some(reason(*why)),
        _ => None,
    });
    let windows = ways(|said| match said {
        Said::Quota { window, .. } | Said::QuotaRunsOut { window, .. } => {
            Some(window_name(*window))
        }
        _ => None,
    });
    let whys = ways(|said| match said {
        Said::BoardQuestion { why, .. } => Some(pass_up(*why)),
        _ => None,
    });
    assert_eq!(hows.len(), 5);
    assert_eq!(reasons.len(), 8);
    assert_eq!(windows.len(), 2);
    assert_eq!(whys.len(), 7);
}

#[test]
fn comes_apart_where_a_blank_line_stands_outside_members_words() {
    let lines = lines();
    let [question, done, stopped] =
        ["question", "done", "stopped"].map(|name| sample(&lines, name));
    let more = lines["more"]
        .as_str()
        .expect("more")
        .replace("{count}", "3");
    let text = format!("{}\n{more}\n", told(&lines, &[&question, &done, &stopped]));
    let news = read(&text).expect("news");
    let kinds: Vec<Value> = news
        .entries
        .iter()
        .map(|entry| said_json(entry.said.as_ref().expect("known"))["kind"].clone())
        .collect();
    assert_eq!(
        kinds,
        vec![json!("question"), json!("done"), json!("stopped")]
    );
    assert_eq!(news.more, 3);

    let blank = "<data 0123456789ab>\nOne.\n\nTwo.\n</data 0123456789ab>";
    let start = stopped.find("<data").expect("data");
    let end = stopped.find("</data 0123456789ab>").expect("end") + "</data 0123456789ab>".len();
    let spaced = format!("{}{blank}{}", &stopped[..start], &stopped[end..]);
    assert_eq!(
        only(&told(&lines, &[&spaced])).parts,
        vec![Part {
            label: Some(Label::Detail),
            text: "One.\n\nTwo.".into()
        }]
    );
    let windows = told(&lines, &[&question]).replace('\n', "\r\n");
    assert_eq!(only(&windows).said, only(&told(&lines, &[&question])).said);
}

#[test]
fn keeps_what_it_does_not_know_as_it_came_without_what_is_for_claude() {
    let lines = lines();
    let entry = only(&told(
        &lines,
        &["Something new happened to “登入頁” (t00001).\nNext: read it."],
    ));
    assert_eq!(
        entry,
        Entry {
            said: None,
            parts: Vec::new(),
            original: "Something new happened to “登入頁”.".into(),
        }
    );
    let odd = "The person paused all work: nothing starts, merges or lands until it is resumed.";
    let entry = only(&told(
        &lines,
        &[&format!("{odd}\nA line of a newer daemon.")],
    ));
    assert_eq!(entry.parts, vec![plain("A line of a newer daemon.")]);
}

#[test]
fn keeps_a_kind_whose_words_changed_as_it_came_with_its_new_lines() {
    let lines = lines();
    let approval = sample(&lines, "approval_summary")
        .replace("Its summary, as the person reads it first:", "Its gist:");
    let parts = only(&told(&lines, &[&approval])).parts;
    assert_eq!(parts[parts.len() - 2], plain("Its gist:"));

    let room = sample(&lines, "quota_runs_out").replace("Cards with room", "Seats free");
    let entry = only(&told(&lines, &[&room]));
    assert!(matches!(
        entry.said,
        Some(Said::QuotaRunsOut { room: None, .. })
    ));
    assert_eq!(entry.parts, vec![plain("Seats free now: 審查, 後端.")]);

    let window = sample(&lines, "quota_runs_out").replace("its weekly usage", "its monthly usage");
    assert_eq!(only(&told(&lines, &[&window])).said, None);
}

#[test]
fn reads_only_what_the_daemon_typed_in() {
    assert_eq!(
        read("[Collaboration update]\n\nTask t7k2a \"x\" — Demo1 finished."),
        None
    );
    assert_eq!(read("please read the [Crew update]\n"), None);
    assert_eq!(read("[Crew update] News of this goal's tasks.\n"), None);
    assert_eq!(read(""), None);
    let news = read("\n \t[Crew update]\n").expect("news");
    assert_eq!((news.entries.len(), news.more), (0, 0));
}

#[test]
fn reads_moved_tasks_by_either_name_of_the_pilot() {
    let lines = lines();
    let moved = sample(&lines, "moved_in");
    let said = only(&told(&lines, &[&moved])).said;
    assert!(matches!(said, Some(Said::MovedIn { count: 2, .. })));
    for name in ["The lead of goal", "The pilot of goal"] {
        let named = moved
            .replace("The lead of goal", name)
            .replace("The pilot of goal", name);
        assert!(named.starts_with(name));
        assert_eq!(only(&told(&lines, &[&named])).said, said, "{name}");
    }
    let other = moved.replace("lead of goal", "leader of goal");
    let other = other.replace("pilot of goal", "leader of goal");
    assert_eq!(only(&told(&lines, &[&other])).said, None);
}

#[test]
fn does_not_take_numbers_it_cannot_hold_or_digits_javascript_does_not() {
    let lines = lines();
    let silent = sample(&lines, "silent");
    for minutes in ["99999999999", "２０"] {
        let changed = silent.replace("for 20 minutes", &format!("for {minutes} minutes"));
        let entry = only(&told(&lines, &[&changed]));
        assert_eq!(entry.said, None, "{minutes}");
        assert!(entry.original.contains(minutes));
    }
    let job = sample(&lines, "job_exited").replace("exit code 1", "exit code -2147483649");
    assert_eq!(only(&told(&lines, &[&job])).said, None);
    let chats = sample(&lines, "chats_busy").replace("t00003", "t00003 and 4294967295 more");
    assert_eq!(only(&told(&lines, &[&chats])).said, None);
    let more = format!("{}\n99999999999 more come after this.\n", told(&lines, &[]));
    assert_eq!(read(&more).expect("news").more, u32::MAX);
}

#[test]
fn reads_a_title_as_javascript_does() {
    let lines = lines();
    let question = sample(&lines, "question");
    let quoted = question.replace("“登入頁”", "“改“登入” (t00009) 頁”");
    assert!(matches!(
        only(&told(&lines, &[&quoted])).said,
        Some(Said::Question { title, .. }) if title == "改“登入” (t00009) 頁"
    ));
    let broken = question.replace("登入頁", "登入\u{2028}頁");
    assert_eq!(only(&told(&lines, &[&broken])).said, None);
    let review = only(&told(&lines, &["Review of “登入頁” (t00001): "]));
    assert_eq!(
        review.said,
        Some(Said::Review {
            title: "登入頁".into()
        })
    );
    assert!(review.parts.is_empty());
}

#[test]
fn reads_each_post_of_claude_manager_as_it_writes_it() {
    let lines = lines();
    let posts = lines["posts"].as_array().expect("posts");
    let mut kinds = BTreeSet::new();
    for case in posts {
        let name = case["name"].as_str().expect("name");
        let entry = read_post(case["text"].as_str().expect("text"));
        let said = entry.said.as_ref().unwrap_or_else(|| panic!("{name}"));
        assert_eq!(said_json(said), case["said"], "{name}");
        assert_eq!(parts_json(&entry.parts), case["parts"], "{name}");
        assert!(!entry.original.contains(" (t0000"), "{name}");
        kinds.insert(said_json(said)["kind"].as_str().unwrap_or("").to_owned());
    }
    let known: BTreeSet<String> = POST_KINDS.iter().map(|kind| (*kind).to_owned()).collect();
    assert_eq!(kinds, known);
    let other = read_post("Something new on the board.");
    assert_eq!(other.said, None);
    assert_eq!(other.original, "Something new on the board.");
}
