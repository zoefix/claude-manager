//! Each kind of news as the app reads it back (`newsLines.json`): what it knows there reads in the
//! person's language, the rest as it came, so a change of words here is one there too.

use cm_proto::CrewScriptChange;
use jiff::Timestamp;
use pretty_assertions::assert_eq;
use serde_json::Value;

use super::*;
use crate::crew::allow::ToldScript;
use crate::crew::news::Sent;

const LINES: &str = include_str!("../../../../../cm-crew-news/newsLines.json");
const BOUNDARY: &str = "0123456789ab";

fn texts(texts: &[&str]) -> Vec<String> {
    texts.iter().map(|text| (*text).to_owned()).collect()
}

fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

fn asked(command: Option<&str>, summary: Option<&str>) -> News {
    News::Question {
        task: "t00001".into(),
        title: "登入頁".into(),
        member: "前端".into(),
        question: if command.is_some() {
            "To publish the build.".into()
        } else {
            "Which font?".into()
        },
        options: if command.is_some() {
            Vec::new()
        } else {
            texts(&["Inter", "System"])
        },
        command: command.map(str::to_owned),
        asked: Some("q2".into()),
        summary: summary.map(str::to_owned),
        held: None,
        script: None,
    }
}

/// X8DD9AT2: a terminal that held the task's conversation for long.
fn held(held: Held) -> News {
    let (question, options) = match held {
        Held::Menu => (
            "Claude Code shows a menu of its own in its terminal and takes no message until it closes.\nMenu: Select model\n1. Default (recommended) (selected)\n2. Haiku 5.5",
            texts(&["close the menu"]),
        ),
        Held::Person => (
            "Claude Code waits in its terminal for a permission, which only the person can give there.",
            Vec::new(),
        ),
    };
    News::Question {
        task: "t00001".into(),
        title: "登入頁".into(),
        member: "前端".into(),
        question: question.into(),
        options,
        command: None,
        asked: None,
        summary: None,
        held: Some(held),
        script: None,
    }
}

/// A command that runs a script of the project, as it stands against the one approved last.
fn scripted(command: &str, path: &str, change: CrewScriptChange, lines: Option<&str>) -> News {
    let mut news = asked(Some(command), None);
    if let News::Question {
        question, script, ..
    } = &mut news
    {
        *question = "To run the checks.".into();
        *script = Some(ToldScript {
            path: path.into(),
            change,
            lines: lines.map(str::to_owned),
        });
    }
    news
}

fn rule_decided(written: &str, state: CrewRuleState) -> News {
    News::RuleDecided {
        rule: "r0a1b2c3d4e5f".into(),
        written: written.into(),
        state,
    }
}

/// 後端 asks to run the command 前端 asked to run just above it ([`again`]).
fn asked_again(summary: Option<&str>) -> News {
    News::Question {
        task: "t00002".into(),
        title: "註冊頁".into(),
        member: "後端".into(),
        question: "To ship the sign-up page.".into(),
        options: Vec::new(),
        command: Some("git push origin main".into()),
        asked: Some("q3".into()),
        summary: summary.map(str::to_owned),
        held: None,
        script: None,
    }
}

fn kept(why: KeptWhy) -> News {
    News::HandInKept {
        task: "t00001".into(),
        title: "登入頁".into(),
        member: "前端".into(),
        reason: "CI failed.".into(),
        why,
    }
}

fn done(standing: Option<&str>, failed: bool) -> News {
    reported(standing, failed, |_| {})
}

/// A done task of `部署`, with what `fill` gives its report.
fn reported(standing: Option<&str>, failed: bool, fill: impl FnOnce(&mut Report)) -> News {
    let mut report = Report::default();
    fill(&mut report);
    News::Done {
        task: "t00005".into(),
        title: "部署".into(),
        member: "前端".into(),
        failed,
        report: report.whole,
        standing: standing.map(str::to_owned),
        conclusion: report.conclusion,
        for_lead: None,
        for_boss: None,
        variant: None,
        next: report.next,
        verdict: report.verdict,
        comments: report.comments,
    }
}

#[derive(Default)]
struct Report {
    whole: String,
    conclusion: Option<String>,
    next: Option<String>,
    verdict: Option<String>,
    comments: usize,
}

fn stopped(reason: &str, detail: Option<&str>) -> News {
    News::Stopped {
        task: "t00006".into(),
        title: "API 限流".into(),
        member: "後端".into(),
        reason: reason.into(),
        detail: detail.map(str::to_owned),
    }
}

fn unavailable(resting: bool, until: Option<Timestamp>, why: &str) -> News {
    News::MemberUnavailable {
        worker: "Work".into(),
        members: texts(&["前端", "後端"]),
        tasks: texts(&["t00001", "t00002"]),
        resting,
        until,
        why: why.into(),
        family: None,
        others: Vec::new(),
    }
}

/// Work's Claude/GPT models at their limit, and its cards on other models that go on.
fn family_rest(going: &[&str]) -> News {
    let mut news = unavailable(
        true,
        Some(at("2026-12-06T13:26:00Z")),
        "Third-party quota reached.",
    );
    if let News::MemberUnavailable { family, others, .. } = &mut news {
        *family = Some("Claude/GPT".into());
        *others = texts(going);
    }
    news
}

fn job(task: Option<&str>, exit_code: Option<i32>, is_stopped: bool) -> News {
    News::JobEnded {
        job: "j1".into(),
        command: "cargo test".into(),
        task: task.map(str::to_owned),
        exit_code,
        is_stopped,
        tail: "test result: FAILED".into(),
    }
}

fn watch(met: bool, is_cancelled: bool, note: Option<&str>) -> News {
    News::Watch {
        watch: "w1".into(),
        what: "file build/done".into(),
        met,
        is_cancelled,
        detail: Some("build/done appeared".into()),
        note: note.map(str::to_owned),
        times: None,
        sent: None,
    }
}

/// One that goes on (`times`), and what it sent.
fn watch_on(met: bool, times: Option<u32>, sent: Option<Sent>) -> News {
    let mut news = watch(met, false, None);
    if let News::Watch {
        times: held,
        sent: said,
        ..
    } = &mut news
    {
        (*held, *said) = (times, sent);
    }
    news
}

fn quota(window: &str, percent: u32, resets_at: Option<Timestamp>, is_held: bool) -> News {
    News::Quota {
        worker: "Work".into(),
        window: window.into(),
        percent,
        resets_at,
        members: texts(&["前端"]),
        is_held,
    }
}

fn runs_out(worker: &str, window: &str, resets_at: Option<Timestamp>, room: &[&str]) -> News {
    News::QuotaRunsOut {
        worker: worker.into(),
        window: window.into(),
        runs_out_at: at("2026-12-06T16:00:00Z"),
        resets_at,
        members: texts(&["前端"]),
        room: texts(room),
    }
}

/// A task of a merge, as `fill` says it went besides.
fn merged(
    task: &str,
    title: Option<&str>,
    result: CrewMergeResult,
    fill: impl FnOnce(&mut MergedTask),
) -> MergedTask {
    let mut merged = MergedTask {
        task: task.into(),
        title: title.map(str::to_owned),
        result,
        files: Vec::new(),
        reason: None,
        commit: None,
    };
    fill(&mut merged);
    merged
}

/// One of each kind and of each way it is said, in the order of `newsLines.json`.
fn samples() -> Vec<(&'static str, News)> {
    vec![
        ("question", asked(None, None)),
        ("approval", asked(Some("git push origin main"), None)),
        (
            "approval_summary",
            asked(
                Some("git push origin main"),
                Some("Pushes the release build to main."),
            ),
        ),
        ("question_menu", held(Held::Menu)),
        ("question_in_terminal", held(Held::Person)),
        ("approval_same", asked_again(None)),
        (
            "approval_same_summary",
            asked_again(Some("Pushes the release build to main.")),
        ),
        (
            "done",
            News::Done {
                task: "t00002".into(),
                title: "註冊頁".into(),
                member: "後端".into(),
                failed: false,
                report: String::new(),
                standing: Some("done".into()),
                conclusion: Some("All tests pass.".into()),
                for_lead: Some("Check the migration.".into()),
                for_boss: Some("Pick a color.".into()),
                variant: Some("1 of 2".into()),
                next: Some("Next: merge it, send it more, or close it.".into()),
                verdict: None,
                comments: 0,
            },
        ),
        (
            "done_failed",
            reported(None, true, |report| {
                report.whole = "Could not reach the API.".into();
            }),
        ),
        (
            "done_review",
            reported(Some("unverified"), false, |report| {
                report.conclusion = Some("Two issues.".into());
                report.next = Some("Next: read it.".into());
                report.verdict = Some("fix_then_merge".into());
                report.comments = 2;
            }),
        ),
        ("done_waiting", done(Some("waiting_external"), false)),
        ("done_decision", done(Some("needs_decision"), false)),
        ("done_cannot", done(Some("failed"), false)),
        ("done_plain", done(None, false)),
        ("stopped", stopped("error", Some("429 Too Many Requests"))),
        ("stopped_quiet", stopped("quiet", None)),
        ("stopped_exited", stopped("exited", None)),
        ("stopped_refused", stopped("refused", None)),
        ("stopped_cannot_start", stopped("cannot_start", None)),
        ("stopped_by_you", stopped("by_you", None)),
        ("stopped_update", stopped("update", None)),
        ("stopped_other", stopped("by_lead", None)),
        (
            "stuck_gone",
            News::Stuck {
                task: "t00007".into(),
                title: "文件".into(),
                member: "文件組".into(),
                discarded: Vec::new(),
            },
        ),
        (
            "stuck_discarded",
            News::Stuck {
                task: "t00008".into(),
                title: "發版".into(),
                member: "前端".into(),
                discarded: texts(&["t00009", "t0000a"]),
            },
        ),
        (
            "resting",
            unavailable(
                true,
                Some(at("2026-12-06T13:26:00Z")),
                "Usage limit reached.",
            ),
        ),
        ("resting_unknown", unavailable(true, None, "")),
        ("unavailable", unavailable(false, None, "Signed out.")),
        ("resting_family", family_rest(&[])),
        ("resting_family_others", family_rest(&["審查"])),
        (
            "member_back",
            News::MemberBack {
                worker: "Work".into(),
                members: texts(&["前端", "後端"]),
                tasks: texts(&["t00001", "t00002"]),
                family: None,
            },
        ),
        (
            "member_back_family",
            News::MemberBack {
                worker: "Work".into(),
                members: texts(&["前端"]),
                tasks: Vec::new(),
                family: Some("Claude/GPT".into()),
            },
        ),
        (
            "lineup_applied",
            News::Lineup {
                applied: true,
                cards: texts(&["前端", "後端"]),
            },
        ),
        (
            "lineup_dismissed",
            News::Lineup {
                applied: false,
                cards: Vec::new(),
            },
        ),
        ("paused", News::Paused { paused: true }),
        ("resumed", News::Paused { paused: false }),
        (
            "moved_in",
            News::MovedIn {
                from: "o00002".into(),
                title: "舊目標".into(),
                tasks: texts(&["t00001", "t00002"]),
            },
        ),
        ("job_exited", job(Some("t00001"), Some(1), false)),
        ("job_stopped", job(None, None, true)),
        ("job_unknown", job(None, None, false)),
        ("watch_met", watch(true, false, Some("then merge"))),
        ("watch_cancelled", watch(false, true, None)),
        ("watch_missed", watch(false, false, None)),
        (
            "watch_met_sent",
            watch_on(
                true,
                None,
                Some(Sent::To {
                    task: "t00001".into(),
                    title: "登入頁".into(),
                }),
            ),
        ),
        (
            "watch_again",
            watch_on(
                true,
                Some(3),
                Some(Sent::Not {
                    task: "t00001".into(),
                    why: "the task was handed in.".into(),
                }),
            ),
        ),
        ("watch_ended", watch_on(false, Some(1), None)),
        (
            "hand_in_merged",
            News::HandIn {
                task: "t00001".into(),
                title: "登入頁".into(),
                merged: true,
                reason: None,
                commit: Some("abc1234".into()),
            },
        ),
        (
            "hand_in_rejected",
            News::HandIn {
                task: "t00001".into(),
                title: "登入頁".into(),
                merged: false,
                reason: Some("CI failed.".into()),
                commit: None,
            },
        ),
        (
            "hand_in_withdrawn",
            News::HandInNote {
                task: "t00001".into(),
                title: "登入頁".into(),
                waits: None,
            },
        ),
        (
            "hand_in_waits",
            News::HandInNote {
                task: "t00001".into(),
                title: "登入頁".into(),
                waits: Some("Pull the work branch first.".into()),
            },
        ),
        (
            "hand_in_returned",
            News::HandInReturned {
                task: "t00001".into(),
                title: "登入頁".into(),
                member: "前端".into(),
                round: 1,
                reason: "CI failed.".into(),
            },
        ),
        ("hand_in_kept_rounds", kept(KeptWhy::Rounds)),
        ("hand_in_kept_gone", kept(KeptWhy::Gone)),
        ("hand_in_kept_unavailable", kept(KeptWhy::Unavailable)),
        ("hand_in_kept_failed", kept(KeptWhy::Failed)),
        (
            "silent",
            News::Silent {
                task: "t00001".into(),
                title: "登入頁".into(),
                member: "前端".into(),
                minutes: 20,
                last_tool: Some("Bash: cargo build".into()),
            },
        ),
        (
            "quota_held",
            quota("five_hour", 95, Some(at("2026-12-06T18:43:00Z")), true),
        ),
        ("quota_weekly", quota("weekly", 80, None, false)),
        (
            "quota_runs_out",
            runs_out(
                "Work",
                "weekly",
                Some(at("2026-12-07T08:43:00Z")),
                &["審查", "後端"],
            ),
        ),
        (
            "quota_runs_out_named",
            runs_out("Antigravity (Claude/GPT)", "Claude/GPT 5-hour", None, &[]),
        ),
        (
            "review",
            News::Review {
                task: "t00001".into(),
                title: "登入頁".into(),
                text: "It reported its fix, but review t0000b has had its 3 rounds.".into(),
            },
        ),
        (
            "variants_merged",
            News::Variants {
                title: "登入頁".into(),
                tasks: texts(&["t00002"]),
                is_merged: true,
            },
        ),
        (
            "variants_settled",
            News::Variants {
                title: "登入頁".into(),
                tasks: texts(&["t00001", "t00002"]),
                is_merged: false,
            },
        ),
        (
            "outside_scope",
            News::OutsideScope {
                task: "t00001".into(),
                title: "登入頁".into(),
                member: "前端".into(),
                files: texts(&["docs/a.md", "src/b.rs"]),
            },
        ),
        (
            "chats_busy",
            News::ChatsBusy {
                tasks: texts(&["t00001", "t00002", "t00003"]),
            },
        ),
        (
            "user_answered",
            News::UserAnswered {
                question: "Ship today?".into(),
                answer: Some("Yes.\nAfter lunch.".into()),
            },
        ),
        (
            "user_dismissed",
            News::UserAnswered {
                question: "Ship today?".into(),
                answer: None,
            },
        ),
        (
            "disks_low",
            News::DisksLow {
                disks: texts(&[
                    "On this computer, T7: 12.4 GB free of 1.0 TB",
                    "On build-mac, Macintosh HD: 9.5 GB free of 494 GB",
                ]),
            },
        ),
        (
            "merges_rest",
            News::Merges {
                tasks: vec![
                    merged("t00003", Some("登入頁"), CrewMergeResult::Merged, |task| {
                        task.commit = Some("abc1234".into());
                    }),
                    merged("t00004", Some("註冊頁"), CrewMergeResult::Conflict, |task| {
                        task.files = texts(&["src/a.rs", "src/b.rs"]);
                    }),
                ],
                is_rest: true,
                next: "Send the task in conflict a message: merge the goal's branch into its own, resolve the files named, report again. Nothing was changed by the attempt.".into(),
            },
        ),
        (
            "merges_lost",
            News::Merges {
                tasks: vec![
                    merged("t00005", Some("部署"), CrewMergeResult::Nothing, |_| {}),
                    merged("t00006", None, CrewMergeResult::Refused, |task| {
                        task.reason =
                            Some("all work is paused; nothing merges until it is resumed".into());
                    }),
                ],
                is_rest: false,
                next: "See the reason of what was refused; the others are merged.".into(),
            },
        ),
        (
            "approval_script_new",
            scripted(
                "bash scripts/check.sh",
                "scripts/check.sh",
                CrewScriptChange::New,
                Some("#!/bin/sh\ncargo test --quiet\n"),
            ),
        ),
        (
            "approval_script_changed",
            scripted(
                "./scripts/check.sh",
                "scripts/check.sh",
                CrewScriptChange::Changed,
                Some("@@ -1,2 +1,2 @@\n #!/bin/sh\n-cargo test --quiet\n+cargo test --quiet --all"),
            ),
        ),
        (
            "approval_script_same",
            scripted(
                "python3 scripts/check.py --fast",
                "scripts/check.py",
                CrewScriptChange::Same,
                None,
            ),
        ),
        (
            "rule_confirmed",
            rule_decided("prefix:cargo test", CrewRuleState::Active),
        ),
        (
            "rule_declined",
            rule_decided("read:/Users/me/data", CrewRuleState::Declined),
        ),
        (
            "rule_revoked",
            rule_decided("tool:/opt/tools/lint", CrewRuleState::Revoked),
        ),
    ]
}

fn lines() -> Value {
    serde_json::from_str(LINES).expect("JSON")
}

#[test]
fn the_app_reads_each_kind_as_it_is_said() {
    let lines = lines();
    assert_eq!(lines["boundary"], BOUNDARY);
    let listed = lines["entries"].as_array().unwrap();
    let samples = samples();
    let names: Vec<&str> = listed
        .iter()
        .map(|entry| entry["name"].as_str().unwrap())
        .collect();
    let made: Vec<&str> = samples.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, made);
    for ((name, news), listed) in samples.iter().zip(listed) {
        let said = if name.starts_with("approval_same") {
            again::entry(news, BOUNDARY)
        } else {
            entry(news, BOUNDARY)
        };
        assert_eq!(said, listed["text"].as_str().unwrap(), "{name}");
    }
}

#[test]
fn the_app_reads_where_a_telling_starts_and_what_comes_after_it() {
    let lines = lines();
    let news = News::Paused { paused: true };
    let (text, told) = worded([&news, &news].into_iter(), 1, 4);
    assert_eq!(told, 1);
    assert!(text.starts_with(lines["head"].as_str().unwrap()), "{text}");
    let more = lines["more"].as_str().unwrap().replace("{count}", "3");
    assert!(text.ends_with(&format!("\n{more}\n")), "{text}");
}
