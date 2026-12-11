//! What each end of a run means, and what comes between (`docs/crew.md`〈失敗〉).

use std::time::Duration;

use cm_proto::{
    CrewActivityKind, CrewInboxKind, CrewOutcome, CrewProblem, CrewStanding, CrewStopReason,
    CrewTaskState, CrewWaitReason, CrewWorkerState, EndTeamRest, TeamMemberRef,
};
use jiff::{SignedDuration, Timestamp};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::fixture;
use crate::crew::engine::{End, Input, NOT_READY_DETAIL, Output, Start};

fn later(minutes: i64) -> Timestamp {
    Timestamp::now() + SignedDuration::from_mins(minutes)
}

#[tokio::test(start_paused = true)]
async fn a_task_starts_in_its_place_works_and_reports() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Front").await;
    assert!(matches!(&run.spec.start, Start::Fresh { prompt } if prompt.contains("All of it.")));
    assert_eq!(run.spec.worktree, fixture.root.join(&task));
    assert!(run.spec.instructions.contains("Front"));
    assert!(run.spec.tools.token.starts_with('k'));
    run.say(Output::Activity {
        kind: CrewActivityKind::Command,
        text: Some("cargo test".into()),
    })
    .await;
    let view = fixture
        .until_that(&task, |view| {
            view.activity
                .as_ref()
                .is_some_and(|doing| doing.text.is_some())
        })
        .await;
    assert_eq!(view.state, CrewTaskState::Working);
    assert_eq!(view.branch.as_deref(), Some(format!("cm/{task}").as_str()));
    assert_eq!(view.session.as_deref(), Some("s-1"));

    // A named file has to be one that can still be opened later: the repository's.
    std::fs::write(fixture.repo.join("a.rs"), "").unwrap();
    let answer = fixture
        .member(
            &task,
            "report",
            json!({"outcome": "succeeded", "summary": "Did it.", "report": "# All", "files": ["a.rs"]}),
        )
        .await
        .unwrap();
    assert_eq!(answer["received"], true);
    let view = fixture.view(&task).await;
    assert_eq!(view.state, CrewTaskState::Done);
    assert_eq!(view.outcome, Some(CrewOutcome::Succeeded));
    assert_eq!(view.summary.as_deref(), Some("Did it."));
    let detail = fixture.crew.task_detail(&task).await.unwrap();
    assert_eq!(detail.report.as_deref(), Some("# All\n\nFiles:\n- a.rs"));
    assert_eq!(
        crate::crew::report_for_person(detail.report.unwrap()),
        "# All\n\n- a.rs",
        "the person's has no heading of 駕駛員's"
    );
    let view = fixture
        .until_that(&task, |view| view.changes.is_some())
        .await;
    assert_eq!(
        view.changes.unwrap().files,
        1,
        "what it changed was counted"
    );
    assert!(fixture.news().contains("reports done"));

    // Its program ends in a minute.
    run.turn_ended("bye").await;
    let mut run = run;
    assert!(run.is_quiet());
    tokio::time::sleep(Duration::from_secs(61)).await;
    assert!(matches!(run.heard().await, Input::Stop));
    run.end(End::Stopped);
    fixture.until_that(&task, |view| view.chat.is_none()).await;
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Done);
}

#[tokio::test(start_paused = true)]
async fn a_watched_run_goes_on_until_nobody_looks_at_most_half_an_hour() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    run.say(Output::Watched(true)).await;
    fixture
        .member(
            &task,
            "report",
            json!({"outcome": "succeeded", "summary": "x"}),
        )
        .await
        .unwrap();
    run.turn_ended("bye").await;
    tokio::time::sleep(Duration::from_secs(10 * 60)).await;
    assert!(run.is_quiet(), "someone looks");
    run.say(Output::Watched(false)).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(matches!(run.heard().await, Input::Stop), "they left");
    run.end(End::Stopped);

    let (task, mut run) = fixture.playing("Codex").await;
    run.say(Output::Watched(true)).await;
    fixture
        .member(
            &task,
            "report",
            json!({"outcome": "failed", "summary": "x"}),
        )
        .await
        .unwrap();
    run.turn_ended("bye").await;
    tokio::time::sleep(Duration::from_secs(29 * 60)).await;
    assert!(run.is_quiet());
    tokio::time::sleep(Duration::from_secs(2 * 60)).await;
    assert!(matches!(run.heard().await, Input::Stop));
}

#[tokio::test(start_paused = true)]
async fn a_usage_limit_rests_the_worker_and_the_task_goes_on_once_it_resets() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Front").await;
    let until = later(60);
    run.end(End::Limit {
        until: Some(until),
        detail: "limit reached".into(),
    });
    let view = fixture.until(&task, CrewTaskState::Waiting).await;
    let wait = fixture
        .until_that(&task, |view| view.wait.is_some())
        .await
        .wait
        .unwrap();
    assert_eq!(wait.reason, CrewWaitReason::Resting);
    assert_eq!(wait.until.map(|at| at.as_second()), Some(until.as_second()));
    assert_eq!(view.state, CrewTaskState::Waiting);
    let news = fixture.read_news().await;
    assert!(news.contains("is at its usage limit until"), "{news}");
    let worker = TeamMemberRef::Account(fixture.other);
    let shown = fixture
        .crew
        .workers()
        .await
        .unwrap()
        .into_iter()
        .find(|shown| shown.worker == worker)
        .unwrap();
    assert_eq!(shown.state, CrewWorkerState::Resting);

    // Another task of the worker waits too, and its goal is not told twice.
    let second = fixture.start("Front").await;
    let wait = fixture.view(&second).await.wait.unwrap();
    assert_eq!(wait.reason, CrewWaitReason::Resting);
    assert_eq!(fixture.news(), "");
    assert!(fixture.engines.is_idle().await);

    // The reset: simulated by the rest being over.
    fixture.end_rest_by_time(&worker, true);
    fixture.crew.check_workers_now().await;
    fixture.crew.pass().await;
    let resumed = fixture.engines.next().await;
    assert_eq!(resumed.spec.task, task, "the one that was there first");
    match &resumed.spec.start {
        Start::Resume { session, message } => {
            assert_eq!(session, "s-1");
            assert_eq!(
                message.as_ref().unwrap().text,
                "Continue where you left off."
            );
        }
        other @ Start::Fresh { .. } => panic!("{other:?}"),
    }

    // The same limit with a reset that passed resumes nothing.
    resumed.end(End::Limit {
        until: Some(Timestamp::now() - SignedDuration::from_secs(5)),
        detail: "still".into(),
    });
    let view = fixture
        .until_that(&task, |view| {
            view.wait
                .as_ref()
                .is_some_and(|wait| wait.reason == CrewWaitReason::Resting)
        })
        .await;
    assert_eq!(view.wait.unwrap().until, None, "when it ends is not known");
    fixture.crew.check_workers_now().await;
    fixture.crew.pass().await;
    assert!(fixture.engines.is_idle().await);

    // The person has it tried now.
    fixture
        .crew
        .end_rest(EndTeamRest {
            helper: Some(fixture.other),
            agent: None,
        })
        .await
        .unwrap();
    assert_eq!(fixture.engines.next().await.spec.task, task);
}

#[tokio::test(start_paused = true)]
async fn a_worker_that_cannot_work_is_told_of_once_and_its_tasks_go_on_when_it_can() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Front").await;
    let end = || End::Unavailable {
        problem: CrewProblem::SignedOut,
        detail: "signed out".into(),
    };
    run.end(end());
    fixture.until(&task, CrewTaskState::Waiting).await;
    let news = fixture.read_news().await;
    assert!(news.contains("cannot work now"), "{news}");
    let view = fixture.until_that(&task, |view| view.wait.is_some()).await;
    let wait = view.wait.unwrap();
    assert_eq!((wait.reason, wait.until), (CrewWaitReason::Resting, None));
    assert_eq!(
        fixture.view(&task).await.next,
        cm_proto::CrewNext::You,
        "the person signs it in"
    );
    let counts = || fixture.crew.goal_view(&fixture.goal).unwrap().counts;
    assert_eq!((counts().needs_you, counts().waiting), (1, 0));
    fixture.crew.check_workers_now().await;
    assert!(fixture.engines.is_idle().await, "not checked yet");

    // Its check passes: one try, and the same trouble again is no news.
    tokio::time::sleep(Duration::from_secs(61)).await;
    fixture.crew.check_workers_now().await;
    fixture.crew.pass().await;
    let again = fixture.engines.next().await;
    assert_eq!(again.spec.task, task);
    again.end(end());
    fixture.until(&task, CrewTaskState::Waiting).await;
    assert_eq!(fixture.news(), "");
    tokio::time::sleep(Duration::from_secs(61)).await;
    fixture.crew.check_workers_now().await;
    fixture.crew.pass().await;
    assert!(fixture.engines.is_idle().await, "checked later each time");
    tokio::time::sleep(Duration::from_secs(61)).await;
    fixture.crew.check_workers_now().await;
    fixture.crew.pass().await;
    let back = fixture.engines.next().await;
    back.started("s-1").await;
    back.turn_ended("CM-REPORT: succeeded\nDone.").await;
    fixture.until(&task, CrewTaskState::Done).await;
    let shown = fixture.crew.workers().await.unwrap();
    assert!(
        shown
            .iter()
            .all(|worker| worker.state != CrewWorkerState::Unavailable)
    );
}

#[tokio::test(start_paused = true)]
async fn settings_that_do_not_load_are_told_of_once_and_wait_in_the_tray() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Front").await;
    let end = || End::Unavailable {
        problem: CrewProblem::OrgSettings,
        detail: "managed settings".into(),
    };
    run.end(end());
    fixture.until(&task, CrewTaskState::Waiting).await;
    assert!(fixture.read_news().await.contains("cannot work now"));
    let waits = || async {
        let inbox = fixture.crew.inbox(&fixture.project).await.unwrap();
        let kinds: Vec<_> = inbox.items.iter().map(|item| item.kind).collect();
        kinds
    };
    assert_eq!(waits().await, [CrewInboxKind::OrgSettings]);

    // A try that meets the same again is no news, and the card stays.
    tokio::time::sleep(Duration::from_secs(61)).await;
    fixture.crew.check_workers_now().await;
    fixture.crew.pass().await;
    let again = fixture.engines.next().await;
    assert_eq!(again.spec.task, task);
    again.end(end());
    fixture.until(&task, CrewTaskState::Waiting).await;
    assert_eq!(fixture.news(), "");
    assert_eq!(waits().await, [CrewInboxKind::OrgSettings]);

    // The person has it tried now: 駕駛員's account is passed over no more either.
    fixture
        .crew
        .end_rest(EndTeamRest {
            helper: Some(fixture.other),
            agent: None,
        })
        .await
        .unwrap();
    assert_eq!(fixture.engines.next().await.spec.task, task);
    let asked = format!("try_again {}", fixture.other);
    assert!(fixture.leads.asked.lock().unwrap().contains(&asked));
    assert!(waits().await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_refusal_stops_the_task_and_is_not_tried_again() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Front").await;
    run.end(End::Refused {
        detail: "flagged".into(),
    });
    let view = fixture.until(&task, CrewTaskState::Stopped).await;
    let stop = view.stop.unwrap();
    assert_eq!(stop.reason, CrewStopReason::Refused);
    assert_eq!(stop.detail.as_deref(), Some("flagged"));
    let news = fixture.news();
    assert!(news.contains("would again for this member") && news.contains("flagged"));
    tokio::time::sleep(Duration::from_secs(3600)).await;
    assert!(fixture.engines.is_idle().await);
}

#[tokio::test(start_paused = true)]
async fn a_passing_error_is_tried_again_three_times_in_the_same_conversation() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    for (wait, retried) in [(10, 1), (60, 2), (300, 3)] {
        run.end(End::Transient {
            detail: "overloaded".into(),
        });
        let view = fixture
            .until_that(&task, |view| {
                view.activity
                    .as_ref()
                    .is_some_and(|doing| doing.kind == CrewActivityKind::Retrying)
            })
            .await;
        assert_eq!(view.state, CrewTaskState::Working, "it keeps its seat");
        let before = tokio::time::Instant::now();
        run = fixture.engines.next().await;
        let waited = before.elapsed().as_secs();
        assert!(
            (wait - 1..=wait + 1).contains(&waited),
            "try {retried} after {waited} s"
        );
        assert!(matches!(&run.spec.start, Start::Resume { session, .. } if session == "s-1"));
        run.started("s-1").await;
    }
    run.end(End::Transient {
        detail: "overloaded".into(),
    });
    let view = fixture.until(&task, CrewTaskState::Stopped).await;
    assert_eq!(view.stop.unwrap().reason, CrewStopReason::Error);
}

#[tokio::test(start_paused = true)]
async fn a_turn_that_ended_well_forgets_earlier_errors() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    for _ in 0..5 {
        run.end(End::Transient {
            detail: "overloaded".into(),
        });
        run = fixture.engines.next().await;
        run.started("s-1").await;
        run.turn_ended("CM-ASK: go on?").await;
        fixture.until(&task, CrewTaskState::Asking).await;
        fixture
            .lead("answer", json!({"task": task, "answer": "yes"}))
            .await
            .unwrap();
        fixture.until(&task, CrewTaskState::Working).await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_conversation_too_large_to_resume_is_followed_by_a_new_one_at_once() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Front").await;
    run.end(End::Anew {
        detail: "too large".into(),
    });
    let before = tokio::time::Instant::now();
    let run = fixture.engines.next().await;
    assert!(before.elapsed() < Duration::from_secs(1), "no wait");
    assert!(
        matches!(&run.spec.start, Start::Fresh { prompt } if prompt.contains("worked on before")),
        "{:?}",
        run.spec.start
    );
    assert_eq!(fixture.view(&task).await.session, None);
}

#[tokio::test(start_paused = true)]
async fn a_member_not_ready_again_and_again_gets_a_new_conversation() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    for is_new in [false, true] {
        run.end(End::CannotStart {
            detail: NOT_READY_DETAIL.into(),
        });
        run = fixture.engines.next().await;
        assert_eq!(matches!(run.spec.start, Start::Fresh { .. }), is_new);
    }
    run.end(End::CannotStart {
        detail: NOT_READY_DETAIL.into(),
    });
    let view = fixture.until(&task, CrewTaskState::Stopped).await;
    assert_eq!(view.stop.unwrap().reason, CrewStopReason::CannotStart);
}

#[tokio::test(start_paused = true)]
async fn what_cannot_start_is_tried_three_times() {
    let fixture = fixture().await;
    *fixture.places.fails.lock().unwrap() = Some("no git here".into());
    let task = fixture.start("Front").await;
    tokio::time::sleep(Duration::from_secs(71)).await;
    let view = fixture.until(&task, CrewTaskState::Stopped).await;
    let stop = view.stop.unwrap();
    assert_eq!(stop.reason, CrewStopReason::CannotStart);
    assert_eq!(stop.detail.as_deref(), Some("no git here"));
    let detail = fixture.crew.task_detail(&task).await.unwrap();
    let retried = detail
        .history
        .iter()
        .filter(|event| event.what == cm_proto::CrewEventKind::Retried)
        .count();
    assert_eq!(retried, 2, "three tries in all");
}

/// 2147D2GJ: what the program said does not say what to do.
#[tokio::test(start_paused = true)]
async fn a_task_out_of_open_files_says_what_helps() {
    let fixture = fixture().await;
    let said = "git worktree list failed: fatal: failed to read .git/worktrees/cm-task-t1/commondir: Too many open files";
    *fixture.places.fails.lock().unwrap() = Some(said.into());
    let task = fixture.start("Front").await;
    tokio::time::sleep(Duration::from_secs(71)).await;
    let view = fixture.until(&task, CrewTaskState::Stopped).await;
    let stop = view.stop.unwrap();
    assert_eq!(stop.cause, Some(cm_proto::CrewStopCause::OpenFiles));
    assert_eq!(
        stop.detail,
        Some(format!(
            "{}\n{said}",
            crate::crew::engine::OPEN_FILES_DETAIL
        ))
    );
}

#[tokio::test(start_paused = true)]
async fn a_program_that_ends_by_itself_stops_the_task() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Codex").await;
    run.end(End::Exited {
        detail: "exit 1".into(),
    });
    let view = fixture.until(&task, CrewTaskState::Stopped).await;
    assert_eq!(view.stop.unwrap().reason, CrewStopReason::Exited);
    // Sent a message, it goes on in its conversation.
    let sent = fixture
        .lead("send", json!({"task": task, "text": "try again"}))
        .await
        .unwrap();
    assert_eq!(sent["sent"], "resumes");
    let run = fixture.engines.next().await;
    match &run.spec.start {
        Start::Resume { session, message } => {
            assert_eq!(session, "s-1");
            assert_eq!(message.as_ref().unwrap().text, "try again");
        }
        other @ Start::Fresh { .. } => panic!("{other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn a_quiet_member_is_asked_once_and_then_stopped() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    run.turn_ended("I think I am done").await;
    let (nudge, text, interrupt) = run.message().await;
    assert!(text.contains("without a report") && !interrupt);
    // The engine tells that this was read too.
    run.delivered(&nudge).await;
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Working);
    assert_eq!(fixture.news(), "", "one quiet turn is no news");
    run.turn_ended("as I said").await;
    let view = fixture.until(&task, CrewTaskState::Stopped).await;
    let stop = view.stop.unwrap();
    assert_eq!(stop.reason, CrewStopReason::Quiet);
    assert_eq!(stop.detail.as_deref(), Some("as I said"));
    assert!(matches!(run.heard().await, Input::Stop));
    assert!(fixture.news().contains("without a report or a question"));

    // A turn after a nudge that asks or reports is heard like any other.
    run.end(End::Stopped);
    let (task, mut run) = fixture.playing("Codex").await;
    run.turn_ended("hm").await;
    let (nudge, ..) = run.message().await;
    run.delivered(&nudge).await;
    run.turn_ended("All good.\nCM-REPORT: succeeded\nDone, tests pass.")
        .await;
    let view = fixture.until(&task, CrewTaskState::Done).await;
    assert_eq!(view.summary.as_deref(), Some("Done, tests pass."));
}

#[tokio::test(start_paused = true)]
async fn a_report_written_out_in_words_is_taken_as_one() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Front").await;
    run.turn_ended(
        "All set.\nCM-REPORT status: done conclusion: Fixed the login. evidence: cargo test passes",
    )
    .await;
    let view = fixture.until(&task, CrewTaskState::Done).await;
    assert_eq!(view.summary.as_deref(), Some("Fixed the login."));
    assert_eq!(view.standing, Some(CrewStanding::Done));
    let detail = fixture.crew.task_detail(&task).await.unwrap();
    assert_eq!(detail.report.as_deref(), Some("All set."));
    assert_eq!(detail.report_card.unwrap().evidence, ["cargo test passes"]);

    // A marker whose status does not read is no report, and the nudge says why.
    run.end(End::Stopped);
    let (task, mut run) = fixture.playing("Codex").await;
    run.turn_ended("CM-REPORT\nstatus: almost\nconclusion: Most of it.")
        .await;
    let (_, text, _) = run.message().await;
    assert!(text.contains("no status Claude Manager can read"), "{text}");
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Working);
}

#[tokio::test(start_paused = true)]
async fn what_a_new_conversation_never_took_in_goes_again() {
    let fixture = fixture().await;
    let (first, run) = fixture.playing("Front").await;
    let task = fixture.start("Front").await;
    fixture
        .lead("send", json!({"task": task, "text": "Also the docs."}))
        .await
        .unwrap();
    fixture.lead("stop", json!({"task": first})).await.unwrap();
    run.end(End::Stopped);
    let run = fixture.engines.next().await;
    let began = |run: &super::play::Played| match &run.spec.start {
        Start::Fresh { prompt } => {
            assert!(
                prompt.contains("All of it.") && prompt.contains("Also the docs."),
                "{prompt}"
            );
        }
        resumed @ Start::Resume { .. } => panic!("{resumed:?}"),
    };
    began(&run);
    // Its thread is open, and then it fails before the prompt went in.
    run.say(Output::Started {
        session: Some("s-2".into()),
        chat: None,
        host: None,
        model: None,
    })
    .await;
    fixture
        .until_that(&task, |view| view.state == CrewTaskState::Working)
        .await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let view = fixture.view(&task).await;
    assert_eq!((view.unread, view.session), (1, None));
    run.end(End::Transient {
        detail: "overloaded".into(),
    });
    let run = fixture.engines.next().await;
    began(&run);
    run.started("s-3").await;
    let view = fixture
        .until_that(&task, |view| view.session.is_some())
        .await;
    assert_eq!(view.session.as_deref(), Some("s-3"));
    for id in &run.spec.carried {
        run.delivered(id).await;
    }
    fixture.until_that(&task, |view| view.unread == 0).await;
}

#[tokio::test(start_paused = true)]
async fn a_run_told_to_end_changes_nothing_of_where_its_task_stands() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    fixture
        .lead("move", json!({"task": task, "member": "Codex"}))
        .await
        .unwrap();
    assert!(matches!(run.heard().await, Input::Stop));
    run.say(Output::Session("theirs".into())).await;
    run.say(Output::Asked {
        text: "Really?".into(),
        options: Vec::new(),
        to: cm_proto::CrewQuestionTo::Lead,
        is_open: true,
    })
    .await;
    run.turn_ended("CM-REPORT: succeeded\nAll done.").await;
    run.end(End::Stopped);
    let next = fixture.engines.next().await;
    assert!(matches!(next.spec.start, Start::Fresh { .. }));
    let view = fixture.until(&task, CrewTaskState::Working).await;
    assert_eq!(view.session, None);
    assert_eq!(view.member_name, "Codex");
    assert_eq!(fixture.news(), "");
}

#[tokio::test(start_paused = true)]
async fn a_conversation_that_began_as_it_was_stopped_is_the_tasks() {
    let fixture = fixture().await;
    let (first, run) = fixture.playing("Front").await;
    let task = fixture.start("Front").await;
    fixture
        .lead("send", json!({"task": task, "text": "Also the docs."}))
        .await
        .unwrap();
    fixture.lead("stop", json!({"task": first})).await.unwrap();
    run.end(End::Stopped);
    let mut run = fixture.engines.next().await;
    run.say(Output::Started {
        session: None,
        chat: None,
        host: None,
        model: None,
    })
    .await;
    fixture.lead("stop", json!({"task": task})).await.unwrap();
    assert!(matches!(run.heard().await, Input::Stop));
    // It took in what it begins with just then.
    run.say(Output::Session("s-2".into())).await;
    for id in run.spec.carried.clone() {
        run.delivered(&id).await;
    }
    run.end(End::Stopped);
    let view = fixture
        .until_that(&task, |view| view.session.is_some())
        .await;
    assert_eq!(view.session.as_deref(), Some("s-2"));
    fixture.until_that(&task, |view| view.unread == 0).await;
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Stopped);
    fixture
        .lead("send", json!({"task": task, "text": "Go on."}))
        .await
        .unwrap();
    let run = fixture.engines.next().await;
    assert!(
        matches!(&run.spec.start, Start::Resume { session, .. } if session == "s-2"),
        "{:?}",
        run.spec.start
    );
}

#[tokio::test(start_paused = true)]
async fn what_another_members_conversation_read_is_not_read() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    fixture
        .lead("send", json!({"task": task, "text": "Also the docs."}))
        .await
        .unwrap();
    let (message, ..) = run.message().await;
    fixture
        .lead("move", json!({"task": task, "member": "Codex"}))
        .await
        .unwrap();
    assert!(matches!(run.heard().await, Input::Stop));
    run.delivered(&message).await;
    run.end(End::Stopped);
    let next = fixture.engines.next().await;
    match &next.spec.start {
        Start::Fresh { prompt } => assert!(prompt.contains("Also the docs."), "{prompt}"),
        resumed @ Start::Resume { .. } => panic!("{resumed:?}"),
    }
    assert_eq!(next.spec.carried, [message]);
}

#[tokio::test(start_paused = true)]
async fn an_answer_its_program_did_not_read_says_what_it_answers() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    run.say(Output::Asked {
        text: "Which one?".into(),
        options: Vec::new(),
        to: cm_proto::CrewQuestionTo::Lead,
        is_open: true,
    })
    .await;
    fixture.until(&task, CrewTaskState::Asking).await;
    fixture
        .lead("answer", json!({"task": task, "answer": "B"}))
        .await
        .unwrap();
    assert_eq!(run.message().await.1, "B");
    tokio::time::sleep(Duration::from_secs(5 * 60)).await;
    assert!(
        run.is_quiet(),
        "its question is open until the answer is read"
    );
    run.end(End::Transient {
        detail: "overloaded".into(),
    });
    let run = fixture.engines.next().await;
    match &run.spec.start {
        Start::Resume { message, .. } => {
            let text = &message.as_ref().unwrap().text;
            assert!(text.contains("Which one?") && text.contains('B'), "{text}");
        }
        fresh @ Start::Fresh { .. } => panic!("{fresh:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn the_person_may_type_in_a_settled_conversation() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Front").await;
    fixture
        .member(
            &task,
            "report",
            json!({"outcome": "succeeded", "summary": "x"}),
        )
        .await
        .unwrap();
    run.turn_ended("bye").await;
    fixture.read_news().await;
    run.say(Output::PersonSpoke {
        text: "and the docs?".into(),
    })
    .await;
    fixture.until(&task, CrewTaskState::Working).await;
    run.turn_ended("They are fine.").await;
    let view = fixture.until(&task, CrewTaskState::Done).await;
    assert_eq!(
        view.outcome,
        Some(CrewOutcome::Succeeded),
        "its report stays"
    );
    assert_eq!(fixture.news(), "", "nobody reported anything new");
    // Reported again, it is news.
    run.say(Output::PersonSpoke {
        text: "redo".into(),
    })
    .await;
    fixture.until(&task, CrewTaskState::Working).await;
    fixture
        .member(
            &task,
            "report",
            json!({"outcome": "failed", "summary": "no"}),
        )
        .await
        .unwrap();
    assert!(fixture.news().contains("could not do"));
}

#[tokio::test(start_paused = true)]
async fn an_end_of_a_run_that_is_not_the_tasks_any_more_changes_nothing() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    fixture.lead("stop", json!({"task": task})).await.unwrap();
    assert!(matches!(run.heard().await, Input::Stop));
    run.end(End::Limit {
        until: Some(later(60)),
        detail: "late".into(),
    });
    tokio::time::sleep(Duration::from_secs(1)).await;
    let view = fixture.view(&task).await;
    assert_eq!(view.state, CrewTaskState::Stopped);
    assert_eq!(view.stop.unwrap().reason, CrewStopReason::ByLead);
    let shown = fixture.crew.workers().await.unwrap();
    assert!(
        shown
            .iter()
            .all(|worker| worker.state != CrewWorkerState::Resting),
        "a run told to end says nothing of its worker"
    );
}

#[tokio::test(start_paused = true)]
async fn a_run_that_does_not_end_is_let_go_of() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Front").await;
    fixture.lead("stop", json!({"task": task})).await.unwrap();
    // As long as an account's program and its host may take.
    tokio::time::sleep(Duration::from_secs(40)).await;
    assert!(!run.output.is_closed());
    tokio::time::sleep(Duration::from_secs(10)).await;
    // Its seat and its conversation are free again.
    let sent = fixture
        .lead("send", json!({"task": task, "text": "go on"}))
        .await
        .unwrap();
    assert_eq!(sent["sent"], "resumes", "{sent}");
    drop(run);
}

/// 62E8RQXZ-7d.
#[tokio::test(start_paused = true)]
async fn after_a_limit_nobody_knows_the_end_of_one_task_tries_first() {
    let fixture = fixture().await;
    let worker = TeamMemberRef::Agent("a0001".into());
    let (first, run) = fixture.playing("Codex").await;
    let (second, other) = fixture.playing("Codex").await;
    let limit = || End::Limit {
        until: None,
        detail: "limit reached".into(),
    };
    run.end(limit());
    other.end(limit());
    for task in [&first, &second] {
        fixture.until(task, CrewTaskState::Waiting).await;
    }
    // Its hour passes, and one is let through; the limit is still there.
    fixture.end_rest_by_time(&worker, false);
    fixture.crew.pass().await;
    assert!(
        fixture.engines.is_idle().await,
        "not before it is looked at"
    );
    fixture.crew.check_workers_now().await;
    let run = fixture.engines.next().await;
    run.started("s-1").await;
    tokio::time::sleep(Duration::from_secs(120)).await;
    assert!(fixture.engines.is_idle().await, "one at a time");
    let waits = fixture
        .until_that(&second, |view| view.wait.is_some())
        .await;
    assert_eq!(
        waits.wait.unwrap().reason,
        cm_proto::CrewWaitReason::Resting
    );
    run.end(limit());
    tokio::time::sleep(Duration::from_secs(120)).await;
    assert!(fixture.engines.is_idle().await, "it rests again");

    // The next time its model answers, and the other goes on at once.
    fixture.end_rest_by_time(&worker, false);
    fixture.crew.check_workers_now().await;
    let run = fixture.engines.next().await;
    run.started("s-1").await;
    run.say(crate::crew::engine::Output::Activity {
        kind: CrewActivityKind::Command,
        text: Some("cargo test".into()),
    })
    .await;
    let other = fixture.engines.next().await;
    assert_ne!(run.spec.task, other.spec.task);
}

#[tokio::test(start_paused = true)]
async fn a_row_says_what_its_program_works_with_and_else_what_was_chosen() {
    let fixture = fixture().await;
    let task = fixture
        .start_with("Front", json!({"model": "opus", "effort": "high"}))
        .await;
    let mut run = fixture.engines.next().await;
    assert_eq!(
        (run.spec.model.as_deref(), run.spec.effort.as_deref()),
        (Some("opus"), Some("high"))
    );
    let view = fixture.view(&task).await;
    assert_eq!(
        (view.model.as_deref(), view.effort.as_deref()),
        (Some("opus"), Some("high"))
    );
    run.started("s-1").await;
    run.say(Output::Settings {
        model: Some("claude-opus-5-5".into()),
        effort: None,
    })
    .await;
    let view = fixture
        .until_that(&task, |view| {
            view.model.as_deref() == Some("claude-opus-5-5")
        })
        .await;
    assert_eq!(
        view.effort.as_deref(),
        Some("high"),
        "unsaid stays as chosen"
    );
    run.say(Output::Settings {
        model: Some(" \u{7} ".into()),
        effort: Some("max".into()),
    })
    .await;
    let view = fixture
        .until_that(&task, |view| view.effort.as_deref() == Some("max"))
        .await;
    assert_eq!(view.model.as_deref(), Some("claude-opus-5-5"));

    // Another member goes on with its own card's: nothing of the first one's is shown.
    fixture
        .lead("move", json!({"task": task, "member": "Codex"}))
        .await
        .unwrap();
    let view = fixture.view(&task).await;
    assert_eq!((view.model, view.effort), (None, None));
    assert!(matches!(run.heard().await, Input::Stop));
    run.end(End::Stopped);
    let next = fixture.engines.next().await;
    next.say(Output::Started {
        session: Some("s-2".into()),
        chat: None,
        host: None,
        model: Some("gpt-x".into()),
    })
    .await;
    let view = fixture
        .until_that(&task, |view| view.model.as_deref() == Some("gpt-x"))
        .await;
    assert_eq!(view.effort, None, "its worker's own default");
}
