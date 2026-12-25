//! Each kind of news as the app reads it back (`newsLines.json`): what it knows there reads in the
//! person's language, the rest as it came, so a change of words here is one there too.

use cm_proto::CrewPassUp;
use cm_proto::CrewScriptChange;
use jiff::Timestamp;
use pretty_assertions::assert_eq;
use serde_json::Value;

use super::*;
use crate::crew::allow::ToldScript;
use crate::crew::news::Sent;
use crate::crew::news::UsedUp;
use crate::crew::news::VerifyStep;
use crate::crew::threads::BoardNews;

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

/// A terminal that held the task's conversation for long.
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
        plugin: None,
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
        left_to_user: None,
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
        plugin: None,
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
        left_to_user: None,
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
        left_to_user: None,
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
        unread: Vec::new(),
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
        (
            "stopped_disk_moving",
            stopped("cannot_start", Some(IN_PROGRESS)),
        ),
        ("stopped_by_you", stopped("by_you", None)),
        ("stopped_update", stopped("update", None)),
        ("stopped_other", stopped("by_lead", None)),
        ("stopped_by_plugin", {
            let mut news = stopped("by_plugin", None);
            if let News::Stopped { plugin, .. } = &mut news {
                *plugin = Some("plugin “Tidy”".into());
            }
            news
        }),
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
        (
            "paused",
            News::Paused {
                paused: true,
                plugin: None,
            },
        ),
        (
            "resumed",
            News::Paused {
                paused: false,
                plugin: None,
            },
        ),
        (
            "paused_by_plugin",
            News::Paused {
                paused: true,
                plugin: Some("plugin “Tidy”".into()),
            },
        ),
        (
            "resumed_by_plugin",
            News::Paused {
                paused: false,
                plugin: Some("plugin “Tidy”".into()),
            },
        ),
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
        ("watch_cancelled_by_plugin", {
            let mut news = watch(false, true, None);
            if let News::Watch { plugin, .. } = &mut news {
                *plugin = Some("plugin “Tidy”".into());
            }
            news
        }),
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
        ("board_question", passed_up(CrewPassUp::Named, "t00002", "前端", None, Q1, &["src/auth/refresh.rs"], "h00001")),
        ("board_question_cannot", passed_up(CrewPassUp::CannotAnswer, "t00002", "前端", Some(("t00005", "文件")), Q2, &[], "h00007")),
        ("board_question_owner", passed_up(CrewPassUp::CannotAnswer, "t00002", "前端", None, Q2, &[], "h00007")),
        ("board_question_unanswered", passed_up(CrewPassUp::Unanswered, "t00004", "後端", Some(("t00002", "前端")), Q3, &["apps/desktop/src/features/auth/OAuthCallback.tsx"], "h00003")),
        ("board_question_withdrawn", passed_up(CrewPassUp::Withdrawn, "t00004", "後端", Some(("t00002", "前端")), Q3, &[], "h00003")),
        ("board_question_too_long", passed_up(CrewPassUp::TooLong, "t00003", "後端", None, Q4, &[], "h00012")),
        ("board_question_lead_only", passed_up(CrewPassUp::LeadOnly, "t00003", "後端", None, Q4, &[], "h00012")),
        ("board_question_by_you", passed_up(CrewPassUp::ByYou, "t00003", "後端", None, Q4, &[], "h00012")),
        ("board_post", warned("t00003", "後端", "/auth/refresh 的回傳改成 {token, expiresAt}，舊的 expires_in 拿掉了。", &["src/auth/refresh.rs"], 0)),
        ("board_post_left", warned("t00013", "介面設計", "按鈕的圓角統一改成 8px。", &["apps/desktop/src/ui/"], 3)),
        (
            "board_settled",
            News::Board {
                board: BoardNews::WarnedSettled {
                    thread: "h00002".into(),
                    tasks: texts(&["t00005", "t00006"]),
                    names: texts(&["文件", "後端"]),
                },
            },
        ),
        (
            "board_braked",
            News::Board {
                board: BoardNews::Braked {
                    turns: 20,
                    until: at("2026-12-10T15:00:00Z"),
                },
            },
        ),
        (
            "board_line",
            News::Board {
                board: BoardNews::Line {
                    text: "“登入失敗次數限制” was merged into the goal's branch; 2 tasks that change its files were told.".into(),
                },
            },
        ),
        (
            "board_answered",
            News::Board {
                board: BoardNews::Answered {
                    thread: "h00015".into(),
                    post: "p00031".into(),
                    by: Some("t00003".into()),
                    by_name: "後端".into(),
                    text: "過期回 401 並帶 expired: true；被撤銷才回 403。".into(),
                },
            },
        ),
        ("board_line_merged", line("Merging “登入失敗次數限制” (t00006) changed files that open tasks change too: “登入狀態與權杖更新” (t00003) (`src/auth/limits.rs`); “登入流程測試” (t00007) (`tests/auth/limits.rs`). Each was told to take the goal's branch in.")),
        ("board_line_landed", line("Goal “桌面版捲動卡頓” landed on main with files that tasks of this goal change too: “登入頁表單樣式” (t00002) (`apps/desktop/src/ui/Button.tsx`). Each was told to take main in.")),
        ("board_line_overlap", line("“登入頁表單樣式” (t00002) and “登入狀態與權杖更新” (t00003) both change `apps/desktop/src/features/auth/`, `src/auth/session.ts`: who does what is yours to decide.")),
        (
            "board_question_person",
            News::Board {
                board: BoardNews::PassedUp {
                    thread: "h00016".into(),
                    post: "p00040".into(),
                    why: CrewPassUp::CannotAnswer,
                    from: None,
                    from_name: "the person".into(),
                    meant_for: Some("t00005".into()),
                    meant_for_name: Some("文件".into()),
                    text: Q2.into(),
                    paths: Vec::new(),
                    from_text: false,
                },
            },
        ),
        (
            "board_post_system",
            News::Board {
                board: BoardNews::Warned {
                    thread: "h00012".into(),
                    post: "p00041".into(),
                    from: None,
                    from_name: "Claude Manager".into(),
                    text: "這串討論已經交給駕駛員。".into(),
                    paths: Vec::new(),
                    from_text: false,
                    owners_left: 0,
                },
            },
        ),
        ("verify_started", verify(VerifyStep::Started, 1)),
        ("verify_waiting", verify(VerifyStep::Waiting, 0)),
        ("verify_passed", verify(VerifyStep::Passed, 1)),
        ("verify_sent_back", verify(VerifyStep::SentBack, 2)),
        ("verify_to_lead", verify(VerifyStep::ToLead, 3)),
        ("no_progress", no_progress(3, Some("cargo test -p auth"))),
        ("no_progress_quiet", no_progress(4, None)),
        ("board_question_from_text", from_text(passed_up(CrewPassUp::Named, "t00002", "前端", None, Q1, &[], "h00001"))),
        ("board_post_from_text", from_text(warned("t00003", "後端", "/auth/refresh 的回傳改成 {token, expiresAt}，舊的 expires_in 拿掉了。", &[], 0))),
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
        ("next_account", next_account(UsedUp::AtLimit)),
        ("next_account_nearly", next_account(UsedUp::Nearly)),
    ]
}

fn next_account(why: UsedUp) -> News {
    News::NextAccount {
        task: "t00001".into(),
        title: "登入頁".into(),
        from: "Work · Codex".into(),
        from_member: "前端".into(),
        to: "Lab · Codex".into(),
        to_member: "後端".into(),
        why,
    }
}

/// A line of Claude Manager's board posts for the pilot (`notices/words.rs`).
fn line(text: &str) -> News {
    News::Board {
        board: BoardNews::Line { text: text.into() },
    }
}

fn verify(step: VerifyStep, round: u32) -> News {
    News::Verify {
        task: "t00002".into(),
        title: "登入頁表單樣式".into(),
        member: "前端".into(),
        verifier: "審查".into(),
        step,
        round,
        review: Some("t00014".into()),
    }
}

fn no_progress(turns: u32, last_tool: Option<&str>) -> News {
    News::NoProgress {
        task: "t00004".into(),
        title: "第三方登入".into(),
        member: "後端".into(),
        turns,
        last_tool: last_tool.map(str::to_owned),
    }
}

/// The same news of a post read from a member's last words.
fn from_text(news: News) -> News {
    let News::Board { mut board } = news else {
        return news;
    };
    match &mut board {
        BoardNews::PassedUp { from_text, .. } | BoardNews::Warned { from_text, .. } => {
            *from_text = true;
        }
        _ => {}
    }
    News::Board { board }
}

const Q1: &str = "權杖過期時回 401 還是 403？";
const Q2: &str = "帳號鎖住時的提示文案定了嗎？";
const Q3: &str = "OAuth 回呼頁要放在哪個路由？";
const Q4: &str = "「記住我」要不要先隱藏？";

fn passed_up(
    why: CrewPassUp,
    from: &str,
    from_name: &str,
    meant: Option<(&str, &str)>,
    text: &str,
    paths: &[&str],
    thread: &str,
) -> News {
    News::Board {
        board: BoardNews::PassedUp {
            thread: thread.into(),
            post: "p00001".into(),
            why,
            from: Some(from.into()),
            from_name: from_name.into(),
            meant_for: meant.map(|(task, _)| task.into()),
            meant_for_name: meant.map(|(_, name)| name.into()),
            text: text.into(),
            paths: texts(paths),
            from_text: false,
        },
    }
}

fn warned(from: &str, from_name: &str, text: &str, paths: &[&str], owners_left: usize) -> News {
    News::Board {
        board: BoardNews::Warned {
            thread: "h00002".into(),
            post: "p00002".into(),
            from: Some(from.into()),
            from_name: from_name.into(),
            text: text.into(),
            paths: texts(paths),
            from_text: false,
            owners_left,
        },
    }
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
    let news = News::Paused {
        paused: true,
        plugin: None,
    };
    let (text, told) = worded([&news, &news].into_iter(), 1, 4);
    assert_eq!(told, 1);
    assert!(text.starts_with(lines["head"].as_str().unwrap()), "{text}");
    let more = lines["more"].as_str().unwrap().replace("{count}", "3");
    assert!(text.ends_with(&format!("\n{more}\n")), "{text}");
}
