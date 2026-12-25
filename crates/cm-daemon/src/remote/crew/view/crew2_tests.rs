//! What the second phone version reads of 協作: nothing names a place of this computer, an
//! address or a token, a command shows only where the person decides on it or reads a setting,
//! and a phone without `crew2` reads every byte as before.

use std::path::PathBuf;
use std::sync::Arc;

use cm_remote::api as phone;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::*;
use crate::crew::tests::{Fixture, fixture};
use crate::remote::testing::crew as sample;
use crate::remote::testing::leaky::leaks;

const AT: &str = sample::AT;
/// A command as a member asks to run it, with a character a reader would not see.
const COMMAND: &str = "rm\u{200b} -rf build && make";

async fn viewing(crew2: bool) -> (Fixture, View) {
    let fixture = fixture().await;
    let view = View {
        crew: Arc::clone(&fixture.crew),
        home: PathBuf::from(sample::HOME),
        claude: AccountModels::default(),
        crew2,
        crew3: false,
        crew4: false,
        codex: false,
    };
    (fixture, view)
}

fn read<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("as the crew has it")
}

fn home(rest: &str) -> String {
    format!("{}/{rest}", sample::HOME)
}

fn said() -> String {
    format!(
        "{} failed: zoe-MAIL-SECRET@example.com, see https://x.example/?code=LINK-SECRET",
        home("bin/tool")
    )
}

/// What a phone reads of `shown`, which must hold nothing it may not.
#[track_caller]
fn is_kept<T: Serialize>(shown: &T) -> Value {
    let text = serde_json::to_string(shown).expect("JSON");
    assert_eq!(leaks(&text), Vec::<String>::new(), "{text}");
    assert!(!text.contains("/Users/"), "{text}");
    serde_json::from_str(&text).expect("JSON")
}

/// Where in `value` a string holds `needle`, as JSON pointers.
fn places_of(value: &Value, needle: &str, at: &str, found: &mut Vec<String>) {
    match value {
        Value::String(text) if text.contains(needle) => found.push(at.to_owned()),
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                places_of(item, needle, &format!("{at}/{index}"), found);
            }
        }
        Value::Object(fields) => {
            for (name, item) in fields {
                places_of(item, needle, &format!("{at}/{name}"), found);
            }
        }
        _ => {}
    }
}

#[track_caller]
fn only_at(value: &Value, needle: &str, allowed: &[&str]) {
    let mut found = Vec::new();
    places_of(value, needle, "", &mut found);
    assert!(!found.is_empty(), "{needle} is shown: {value}");
    assert!(
        found.iter().all(|at| allowed.contains(&at.as_str())),
        "{needle} at {found:?}"
    );
}

fn task2_json() -> Value {
    let mut task = sample::task_json("t1a2b3", "asking", "you");
    let tree = task["worktree"].as_str().expect("a worktree").to_owned();
    let more = json!({
        "scope": [format!("{tree}/src/"), "docs/"],
        "overlaps": ["t2b3c4"],
        "outsideScope": [home("elsewhere-PATH-SECRET/x.rs")],
        "variant": {"group": "v1a2b3", "index": 1, "of": 2},
        "forkedFrom": "t0a1b2",
        "review": {"of": "t9a8b7", "round": 2, "verdict": "fix_then_merge", "isSentBack": true},
        "standing": "unverified",
        "handIn": {
            "state": "rejected", "id": "mq-1", "reason": said(), "commit": "abcdef1",
            "byHand": true, "at": AT,
        },
        "lastTool": {"text": format!("cat {tree}/TOOL-SECRET"), "at": AT},
        "lastOutputAt": AT, "buildQueue": 2, "isRestricted": true,
        "wait": {
            "reason": "condition", "until": AT, "position": 2, "queue": 5,
            "holders": ["t7a7a7"], "eta": AT, "order": 3, "watch": "w1a2b3",
            "condition": {"kind": "log", "path": format!("{tree}/build.log"), "contains": "done"},
        },
        "stop": {"reason": "error", "detail": said(), "cause": "context_full"},
        "closed": {"how": "kept", "by": "user", "at": AT, "keepsWorktree": true},
    });
    for (name, value) in more.as_object().expect("fields") {
        task[name] = value.clone();
    }
    task["question"]["kind"] = json!("command");
    task["question"]["command"] = json!(COMMAND);
    task["question"]["options"] = json!(["yes", "no"]);
    task
}

#[tokio::test]
async fn a_task_says_what_its_row_marks_and_no_place_of_this_computer() {
    let (_fixture, view) = viewing(true).await;
    let shown = view.task(&read(task2_json()));
    let written = is_kept(&shown);
    let notes = &shown.notes;
    assert_eq!(notes.scope, ["src/", "docs/"]);
    assert_eq!(notes.outside_scope[0], "…/x.rs");
    assert_eq!(notes.build_queue, Some(2));
    assert!(notes.is_restricted && notes.last_tool_at.is_some());
    let hand_in = notes.hand_in.as_ref().expect("a hand-in");
    assert_eq!(hand_in.state, phone::CrewHandInState::Rejected);
    assert!(
        hand_in
            .reason
            .as_deref()
            .is_some_and(|reason| reason.contains("z•••@"))
    );
    let wait = shown.wait.as_ref().expect("a wait");
    assert_eq!(wait.reason, phone::CrewWaitReason::Unknown);
    assert_eq!(wait.actual_reason, Some(phone::CrewWaitReason::Condition));
    assert_eq!(
        wait.condition,
        Some(phone::CrewCondition::Log {
            path: "build.log".into(),
            contains: "done".into()
        })
    );
    let question = shown.question.as_ref().expect("a question");
    assert_eq!(question.kind, Some(phone::CrewQuestionKind::Command));
    assert!(question.options.is_empty(), "decided with crew.approve");
    let command = question.command.as_ref().expect("the command");
    assert_eq!(command.text, "rm⟨U+200B⟩ -rf build && make");
    assert!(command.has_hidden && command.is_whole());
    assert_eq!(
        shown.stop.as_ref().and_then(|stop| stop.cause),
        Some(phone::CrewStopCause::ContextFull)
    );
    assert!(
        shown
            .closed
            .as_ref()
            .is_some_and(|closed| closed.keeps_worktree)
    );
    only_at(&written, "-rf build", &["/question/command/text"]);
}

#[tokio::test]
async fn a_phone_without_crew2_reads_a_task_as_before_byte_for_byte() {
    let (_fixture, older) = viewing(false).await;
    let mut before = task2_json();
    let fields = before.as_object_mut().expect("fields");
    for name in [
        "scope",
        "overlaps",
        "outsideScope",
        "variant",
        "forkedFrom",
        "review",
        "standing",
        "handIn",
        "lastTool",
        "lastOutputAt",
        "buildQueue",
        "isRestricted",
    ] {
        fields.remove(name);
    }
    for (object, names) in [
        (
            "wait",
            &[
                "position",
                "queue",
                "holders",
                "eta",
                "order",
                "watch",
                "condition",
            ][..],
        ),
        ("question", &["kind", "command"][..]),
        ("stop", &["cause"][..]),
        ("closed", &["keepsWorktree"][..]),
    ] {
        let object = fields[object].as_object_mut().expect("an object");
        for name in names {
            object.remove(*name);
        }
    }
    // The first version shows a command's question with no options.
    fields["question"]["kind"] = json!("command");
    let now = serde_json::to_string(&older.task(&read(task2_json()))).expect("JSON");
    let then = serde_json::to_string(&older.task(&read(before))).expect("JSON");
    assert_eq!(now, then);
    assert!(!now.contains("-rf build"), "{now}");
}

#[tokio::test]
async fn a_detail_a_goal_and_a_project_say_what_crew2_added() {
    let (fixture, view) = viewing(true).await;
    let ready = fixture.root.join("repo/out/ready");
    let tree = task2_json()["worktree"]
        .as_str()
        .expect("a tree")
        .to_owned();
    let mut detail = serde_json::to_value(sample::detail()).expect("JSON");
    detail["task"] = task2_json();
    detail["reportCard"] = json!({
        "standing": "done", "conclusion": format!("Fixed {tree}/a.rs"),
        "evidence": ["https://ci.example/run/1?token=LINK-SECRET", format!("{tree}/out.txt")],
        "forBoss": "Merge it?", "verdict": "ready",
        "comments": [{"file": format!("{tree}/a.rs"), "line": 3, "text": "Off by one"}],
        "files": [format!("{tree}/docs/a.md")], "at": AT,
    });
    detail["watches"] = json!([{
        "id": "w1a2b3", "project": fixture.project, "goal": "o1a2b3", "task": "t1a2b3",
        "condition": {"kind": "file", "path": ready}, "note": "ready",
        "deadline": AT, "state": "met", "detail": said(), "at": AT, "endedAt": AT,
    }]);
    let shown = view.detail(&read(detail));
    is_kept(&shown);
    let card = shown.report_card.as_ref().expect("a card");
    assert_eq!(card.files, ["docs/a.md"]);
    assert_eq!(card.evidence[1], "out.txt");
    assert_eq!(card.comments, 1);
    assert_eq!(
        shown.watches[0].condition,
        phone::CrewCondition::File {
            path: "out/ready".into()
        }
    );

    let mut goal = sample::goal_json("o1a2b3");
    goal["asks"] = json!([{
        "id": "k1a2b3", "goal": "o1a2b3", "kind": "question",
        "text": format!("Use {}?", home("app/db")), "options": ["SQLite", "Postgres"],
        "recommended": "SQLite", "at": AT,
    }]);
    goal["cardSince"] = json!(AT);
    goal["record"] = json!({"bytes": 600_000_000_u64, "limit": 500_000_000_u64});
    goal["delay"] = json!({"reason": "handover", "since": AT, "cause": "record_too_large"});
    let shown = view.goal(&read(goal.clone()));
    is_kept(&shown);
    assert_eq!(shown.asks[0].text.text, "Use app/db?");
    assert_eq!(shown.record.map(|record| record.limit), Some(500_000_000));
    let delay = shown.delay.as_ref().expect("a delay");
    assert_eq!(delay.cause, Some(phone::CrewHandoverCause::Unavailable));
    assert_eq!(
        delay.actual_cause,
        Some(phone::CrewHandoverCause::RecordTooLarge)
    );
    let (_other, older) = viewing(false).await;
    let older = serde_json::to_value(older.goal(&read(goal))).expect("JSON");
    for name in ["asks", "cardSince", "record"] {
        assert!(older.get(name).is_none(), "{older}");
    }

    let mut project = serde_json::to_value(sample::project()).expect("JSON");
    project["handIn"] = json!({"command": "./scripts/hand-in.sh", "status": "./scripts/queue.sh"});
    project["memberCommands"] = json!(["pnpm test"]);
    project["machineCommand"] = json!("./scripts/machines.sh");
    project["spareWorktrees"] = json!(2);
    project["members"][0]["specTemplate"] = json!(["目標", "驗收"]);
    let shown = view.project(&read(project.clone()));
    let written = is_kept(&shown);
    let workflow = shown.workflow.as_ref().expect("a workflow");
    assert!(workflow.has_hand_in());
    assert_eq!(workflow.spare_worktrees, 2);
    assert_eq!(shown.members[0].spec_template, ["目標", "驗收"]);
    only_at(&written, "hand-in.sh", &["/workflow/handIn/text"]);
    only_at(&written, "pnpm test", &["/workflow/memberCommands/0/text"]);
    let (_other, older) = viewing(false).await;
    let older = serde_json::to_value(older.project(&read(project))).expect("JSON");
    assert!(older.get("workflow").is_none(), "{older}");
    assert!(older["members"][0].get("specTemplate").is_none(), "{older}");
}

#[tokio::test]
async fn a_job_that_was_stopped_is_no_failed_one_on_a_phone() {
    let (_fixture, view) = viewing(true).await;
    let shown = |more: Value| {
        let mut job = json!({"id": "c1.j1", "project": "g1a2b3", "command": "make",
            "state": "exited", "exitCode": 143, "startedAt": AT});
        job.as_object_mut()
            .expect("an object")
            .extend(more.as_object().expect("an object").clone());
        view.job(&read(job)).exit_code
    };
    assert_eq!(shown(json!({"isStopped": true})), None);
    assert_eq!(shown(json!({})), Some(143), "something else ended it");
}

#[tokio::test]
async fn what_runs_on_this_computer_reads_as_a_tools_output_and_by_id() {
    let (_fixture, view) = viewing(true).await;
    let job: cm_proto::CrewJob = read(json!({
        "id": "0b5e8f0e-3a3c-4e57-9d55-4b1f6c0c7e21.j12", "project": "g1a2b3",
        "command": format!("export API_KEY=abc123KEY-SECRET\ncd {} && make", home("app")),
        "state": "exited", "exitCode": 0, "startedAt": AT,
        "tail": format!("built {}\npassword: hunter2-SECRET\n", home("app/out")),
    }));
    let shown = view.job(&job);
    is_kept(&shown);
    assert!(
        cm_chat_proto::limits::is_valid_key(&shown.id),
        "{}",
        shown.id
    );
    assert_eq!(shown.command.text, "…\ncd ~/app && make");
    let tail = shown.tail.as_ref().expect("a tail");
    assert_eq!(tail.text, "built ~/app/out\n…\n");

    let machines: cm_proto::CrewMachines = read(json!({
        "project": "g1a2b3",
        "buildSlots": {"slots": 2, "running": [{"name": "Work", "label": said(), "since": AT}],
            "queued": []},
        "machines": [{"name": said(), "running": [{"label": said()}], "queued": []}],
        "problem": said(), "hasCommand": true,
    }));
    is_kept(&view.machines(&machines));

    let tree = home("app/.claude/worktrees/t1a2b3");
    let entry: cm_proto::CrewWorktreeEntry = read(json!({
        "path": tree, "branch": "cm/x-t1a2b3", "task": "t1a2b3", "state": "merged",
        "isMerged": true, "title": format!("Edit {}", home("app/a.rs")),
    }));
    let shown = view.worktree(&entry);
    is_kept(&shown);
    assert_eq!(shown.name, "t1a2b3");
    assert!(cm_chat_proto::limits::is_valid_key(&shown.id));

    let agent: cm_proto::HostAgent = read(json!({
        "id": "a7k2", "name": "Codex", "kind": "custom",
        "program": home("bin/agent"), "args": ["--dir", home("work")],
        "codexHome": home(".codex-work"), "concurrency": 2, "problem": said(),
    }));
    let shown = view.agent(&agent);
    is_kept(&shown);
    assert_eq!(shown.program.text, "~/bin/agent");
    assert_eq!(shown.args[1].text, "~/work");
    assert_eq!(shown.codex_home.as_deref(), Some("~/.codex-work"));
}

#[tokio::test]
async fn an_inbox_shows_a_command_only_on_the_cards_that_decide_on_it() {
    let (_fixture, view) = viewing(true).await;
    let items: Vec<cm_proto::CrewInboxItem> = read(json!([
        {"key": "approval:t1a2b3:q1", "kind": "approval", "task": "t1a2b3",
            "text": format!("Clean {}", home("app/build")), "detail": COMMAND, "id": "q1",
            "worker": {"worker": {"account": sample::ACCOUNT}, "name": "Work"}, "at": AT},
        {"key": "ask:k1", "kind": "ask", "goal": "o1a2b3", "text": "Which?",
            "options": ["A", "B"], "recommended": "A", "id": "k1", "detail": COMMAND, "at": AT},
        {"key": "signin", "kind": "sign_in",
            "worker": {"worker": {"account": sample::ACCOUNT}, "name": "Work"}, "at": AT},
    ]));
    let shown: Vec<_> = items
        .iter()
        .map(|item| view.inbox_item("g1a2b3", item))
        .collect();
    let written = is_kept(&shown);
    only_at(&written, "-rf build", &["/0/command/text"]);
    assert_eq!(
        shown[0].text.as_ref().map(|text| text.text.as_str()),
        Some("Clean ~/app/build")
    );
    assert_eq!(shown[1].kind, phone::CrewInboxKind::Ask);
    assert_eq!(shown[2].kind, phone::CrewInboxKind::SignIn);
}
