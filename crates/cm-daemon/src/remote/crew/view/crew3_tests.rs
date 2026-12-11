//! What a phone given `crew3` reads of 協作: what PR #8 and #9 added, with no place of this
//! computer, address or token in it, a model's words without the lines that look like secrets,
//! and a command only where the person decides on it or reads a setting.

use std::path::PathBuf;
use std::sync::Arc;

use cm_remote::api as phone;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::crew3_inputs::{self as input, AT};
use super::*;
use crate::crew::tests::{Fixture, fixture};
use crate::remote::testing::crew as sample;
use crate::remote::testing::leaky::leaks;

async fn viewing() -> (Fixture, View) {
    let fixture = fixture().await;
    let view = View {
        crew: Arc::clone(&fixture.crew),
        home: PathBuf::from(sample::HOME),
        crew2: true,
        crew3: true,
        crew4: false,
    };
    (fixture, view)
}

fn local<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("as the crew has it")
}

/// What a phone reads of `shown`, which must hold nothing it may not.
#[track_caller]
fn is_kept<T: Serialize>(shown: &T) -> String {
    let text = serde_json::to_string(shown).expect("JSON");
    assert_eq!(leaks(&text), Vec::<String>::new(), "{text}");
    assert!(
        !text.contains("/Users/") && !text.contains("/Volumes/"),
        "{text}"
    );
    text
}

/// A model's words: the place reads as a phone reads it, the secret's line is gone.
#[track_caller]
fn is_masked(said: &str, what: &str) {
    assert_eq!(said, format!("{what} in ~/app/src\n…\nthen done"));
}

#[tokio::test]
async fn a_command_says_what_its_member_and_the_pilot_said_of_it() {
    let (_fixture, view) = viewing().await;
    let shown = view.task(&local(input::task()));
    let text = is_kept(&shown);
    let question = shown.question.as_ref().expect("a question");
    is_masked(
        question.summary.as_deref().expect("a summary"),
        "Deletes the build",
    );
    let advice = question
        .passed_on
        .as_ref()
        .and_then(|passed| passed.advice.as_ref())
        .expect("advice");
    assert!(advice.approve);
    is_masked(advice.note.as_deref().expect("a note"), "Safe");
    assert_eq!(shown.result, Some(phone::CrewTaskResult::Landed));
    assert!(
        shown
            .closed
            .as_ref()
            .and_then(|closed| closed.landed_at)
            .is_some()
    );
    assert_eq!(text.matches(input::COMMAND).count(), 1, "{text}");

    let items: Vec<cm_proto::CrewInboxItem> = local(input::inbox());
    let shown: Vec<_> = items
        .iter()
        .map(|item| view.inbox_item("g1a2b3", item))
        .collect();
    is_kept(&shown);
    is_masked(
        shown[0].summary.as_deref().expect("a summary"),
        "Deletes the build",
    );
    let advice = shown[0]
        .passed_on
        .as_ref()
        .and_then(|passed| passed.advice.as_ref());
    assert!(advice.is_some_and(|advice| !advice.approve));
    assert!(
        shown[1]
            .passed_on
            .as_ref()
            .is_some_and(|passed| passed.advice.is_none()),
        "nobody decided it in time"
    );
    assert_eq!(shown[2].urgency, Some(phone::CrewUrgency::High));
    assert!(shown[2].due.is_some() && shown[2].summary.is_none());
    assert_eq!(shown[3].kind, phone::CrewInboxKind::NewGoal);
    assert_eq!(shown[3].title.as_deref(), Some("Billing"));
}

#[tokio::test]
async fn a_goal_a_project_and_a_worker_say_what_pr9_added() {
    let (_fixture, view) = viewing().await;
    let shown = view.goal(&local(input::goal()));
    is_kept(&shown);
    assert_eq!(shown.asks[0].kind, phone::CrewAskKind::NewGoal);
    let ask = &shown.asks[1];
    assert_eq!(ask.urgency, Some(phone::CrewUrgency::High));
    assert_eq!(
        ask.reminded.map(|reminded| reminded.stage),
        Some(phone::CrewDueStage::Soon)
    );
    let counts = shown.counts;
    assert_eq!(
        (counts.landed, counts.unlanded, counts.unmerged),
        (Some(2), Some(1), Some(1))
    );
    let delay = shown.delay.as_ref().expect("a delay");
    assert_eq!(delay.cause, Some(phone::CrewHandoverCause::Unknown));
    assert_eq!(
        delay.actual_cause,
        Some(phone::CrewHandoverCause::NearlyFull)
    );

    let shown = view.project(&local(input::project()));
    let text = is_kept(&shown);
    assert_eq!(shown.leads_open_goals, Some(false));
    assert_eq!(shown.max_open_goals, Some(5));
    let names: Vec<_> = shown
        .read_folders
        .iter()
        .map(|folder| folder.name.as_str())
        .collect();
    assert_eq!(names, ["docs", "specs"]);
    assert!(
        shown
            .read_folders
            .iter()
            .all(|folder| folder.location.starts_with('~'))
    );
    let workflow = shown.workflow.as_ref().expect("a workflow");
    assert_eq!(
        workflow
            .dashboard
            .as_ref()
            .map(|command| command.text.as_str()),
        Some("./scripts/dash.sh")
    );
    assert_eq!(text.matches("dash.sh").count(), 1, "{text}");

    let shown = view.worker(&local(input::worker()));
    is_kept(&shown);
    assert_eq!(shown.family_rests.len(), 1);
    assert_eq!(shown.family_rests[0].family, "Claude/GPT");
    assert!(shown.standing.windows[0].runs_out_at.is_some());
}

#[tokio::test]
async fn what_runs_says_its_pid_and_disks_their_names_alone() {
    let (_fixture, view) = viewing().await;
    let jobs: Vec<cm_proto::CrewJob> = local(input::jobs());
    let shown: Vec<_> = jobs.iter().map(|job| view.job(job)).collect();
    let text = is_kept(&shown);
    assert_eq!(shown[0].pid, Some(4242));
    assert_eq!(shown[1].pid, None, "only while it runs");
    assert!(!text.contains("LOG") && !text.contains(".log"), "{text}");

    let shown = view.machines(&local(input::machines()));
    is_kept(&shown);
    assert_eq!(
        shown.chats,
        Some(phone::CrewChatSeats {
            in_use: 18,
            limit: 64,
            waiting: 2
        })
    );
    let names: Vec<_> = shown.disks.iter().map(|disk| disk.name.as_str()).collect();
    assert_eq!(names, ["Macintosh HD", "NAS"]);
    assert!(
        shown
            .disks
            .iter()
            .all(|disk| disk.is_low && disk.has_project)
    );
    assert_eq!(shown.machines[0].disks[0].name, "data");

    let shown = view.watch(&local(input::watch()));
    is_kept(&shown);
    assert_eq!(
        shown.condition,
        phone::CrewCondition::Files {
            paths: vec!["…/a.rs".into(), "…/b.md".into()]
        }
    );
}

/// The same as a phone with `crew2` alone reads it: what `crew3` added goes.
#[tokio::test]
async fn a_phone_with_crew2_alone_reads_none_of_it() {
    let (_fixture, mut view) = viewing().await;
    view.see(Sight {
        crew2: true,
        crew3: false,
        crew4: false,
    });
    let task = serde_json::to_value(view.task(&local(input::task()))).expect("JSON");
    for at in [
        "/question/summary",
        "/question/passedOn",
        "/result",
        "/closed/landedAt",
    ] {
        assert!(task.pointer(at).is_none(), "{at}: {task}");
    }
    let goal = serde_json::to_value(view.goal(&local(input::goal()))).expect("JSON");
    assert_eq!(goal["asks"][0]["kind"], "unknown");
    assert!(goal["asks"][1].get("urgency").is_none(), "{goal}");
    assert!(goal["counts"].get("landed").is_none(), "{goal}");
    let watch = serde_json::to_value(view.watch(&local(input::watch()))).expect("JSON");
    assert_eq!(
        watch["condition"],
        json!({"kind": "file", "path": "…/a.rs, …/b.md"})
    );
}

#[tokio::test]
async fn a_handover_page_holds_a_pilots_notes_without_secrets() {
    let (_fixture, view) = viewing().await;
    let jobs = input::jobs();
    let page: cm_proto::CrewHandover = local(json!({
        "goal": "o1a2b3", "at": AT, "tasks": [input::task()], "watches": [input::watch()],
        "jobs": [jobs[0]], "asks": input::goal()["asks"],
        "answered": [{"id": "k0", "kind": "question", "text": input::home("app/x"),
            "answer": "A", "at": AT}],
        "merged": [{"task": "t1a2b3", "title": input::home("app/y"), "memberName": "前端",
            "at": AT}],
        "notes": [{"text": input::model_said("Left off"), "by": "Lead", "at": AT,
            "cause": "nearly_full"}],
        "planned": {"cause": "nearly_full", "since": AT, "isAsked": true, "until": AT},
    }));
    let shown = view.handover(&page);
    is_kept(&shown);
    assert_eq!(shown.tasks.len(), 1);
    assert_eq!(shown.tasks[0].notes, phone::CrewTaskNotes::default());
    assert_eq!(shown.jobs[0].pid, None, "a handover page names no process");
    is_masked(&shown.notes[0].text, "Left off");
    assert_eq!(shown.notes[0].cause, phone::CrewHandoverCause::NearlyFull);
    assert_eq!(shown.answered[0].text, "~/app/x");
    assert!(shown.planned.as_ref().is_some_and(|plan| plan.is_asked));
}

#[tokio::test]
async fn a_dashboard_reads_the_commands_words_as_untrusted() {
    let (_fixture, view) = viewing().await;
    let dashboard: cm_proto::CrewDashboard = local(json!({
        "project": "g1a2b3", "hasCommand": true, "status": "red", "readAt": AT,
        "checkedAt": AT, "isChecking": true,
        "metrics": [{"key": "tests", "label": "Tests\nPATH-SECRET", "value": 1.5,
            "unit": "%", "better": "up", "days": [{"day": "2026-11-20", "value": 1.0}]}],
        "problems": [{"kind": "exited", "code": 2,
            "detail": format!("{} failed: token=abc123KEY-SECRET", input::home("bin/x"))}],
    }));
    let shown = view.dashboard(&dashboard);
    let text = is_kept(&shown);
    assert_eq!(shown.metrics[0].label, "Tests");
    assert_eq!(shown.metrics[0].days[0].day, "2026-11-20");
    assert_eq!(shown.status, Some(phone::CrewDashboardStatus::Red));
    assert_eq!(
        shown.problems[0].kind,
        phone::CrewDashboardProblemKind::Exited
    );
    assert!(text.contains("\"value\":1.5"), "{text}");

    let decision: cm_proto::CrewDecision = local(json!({
        "id": "k1", "goal": "o1a2b3", "title": "Fix", "kind": "question",
        "text": format!("Use {}?", input::home("app/db")), "options": ["A", "B"],
        "urgency": "low", "answer": "A", "by": "you", "askedAt": AT, "at": AT,
    }));
    let shown = view.decision(&decision);
    is_kept(&shown);
    assert_eq!(shown.text, "Use ~/app/db?");
    assert_eq!(shown.urgency, Some(phone::CrewUrgency::Low));
    assert_eq!(shown.by, phone::CrewSpeaker::You);
}

/// A board thread for the person and a wait for an answer (`docs/crew-board.md`): a phone given
/// `crew4` reads them as they are, a phone with `crew3` alone as kinds it does not know.
#[tokio::test]
async fn only_a_phone_given_crew4_reads_the_board() {
    let (_fixture, view) = viewing().await;
    let item: cm_proto::CrewInboxItem = local(json!({
        "key": "thread:h00001", "kind": "thread", "goal": "o00001", "id": "h00001",
        "text": "權杖過期時回 401 還是 403？", "at": AT,
    }));
    let condition = cm_proto::CrewCondition::Answer {
        thread: "h00001".into(),
        from: Some("t00002".into()),
    };
    let older = view.inbox_item("g1a2b3", &item);
    assert_eq!(older.kind, phone::CrewInboxKind::Unknown);
    assert_eq!(
        view.condition("g1a2b3", None, &condition),
        phone::CrewCondition::Unknown
    );
    let view = View {
        crew4: true,
        ..view
    };
    let newer = view.inbox_item("g1a2b3", &item);
    assert_eq!(newer.kind, phone::CrewInboxKind::Thread);
    assert_eq!(newer.id.as_deref(), Some("h00001"));
    assert_eq!(
        view.condition("g1a2b3", None, &condition),
        phone::CrewCondition::Answer {
            thread: "h00001".into(),
            from: Some("t00002".into()),
        }
    );
}
