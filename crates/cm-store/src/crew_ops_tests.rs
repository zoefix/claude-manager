use pretty_assertions::assert_eq;

use super::*;
use crate::crew_asks::{CrewAskRecord, CrewDecisionFilter, KEPT_CREW_ASKS};
use crate::crew_tasks::CrewTaskFilter;
use crate::crew_tasks::tests::{at, goal, task, with_goal};
use crate::crew_watches::CrewWatchRecord;

fn with_task() -> (tempfile::TempDir, Store) {
    let (dir, mut store, _) = with_goal();
    store
        .add_crew_tasks(&[(
            task("taaaaa", "oaaaaa", "working"),
            "Move the button.".into(),
        )])
        .unwrap();
    (dir, store)
}

fn ask(id: &str) -> CrewAskRecord {
    CrewAskRecord {
        id: id.into(),
        goal: "oaaaaa".into(),
        task: None,
        kind: "question".into(),
        body: r#"{"text":"Email or SMS?"}"#.into(),
        state: "open".into(),
        answer: None,
        answered_by: None,
        created_at: at(2),
        answered_at: None,
    }
}

fn watch(id: &str, task: Option<&str>) -> CrewWatchRecord {
    CrewWatchRecord {
        id: id.into(),
        project: "gaaaaa".into(),
        goal: "oaaaaa".into(),
        task: task.map(str::to_owned),
        condition: r#"{"kind":"time"}"#.into(),
        note: None,
        deadline: at(100),
        state: "pending".into(),
        detail: None,
        created_at: at(2),
        ended_at: None,
    }
}

#[test]
fn a_task_keeps_what_goes_on_with_it() {
    let (_dir, mut store) = with_task();
    let mut saved = store.crew_task("taaaaa").unwrap().unwrap();
    saved.scope = r#"["src/auth"]"#.into();
    saved.variant = Some(r#"{"group":"vaaaaa","index":1,"of":2}"#.into());
    saved.forked_from = Some("tbbbbb".into());
    saved.review = Some(r#"{"of":"tcccc","round":1}"#.into());
    saved.standing = Some("unverified".into());
    saved.hand_in = Some(r#"{"state":"queued"}"#.into());
    store.save_crew_task(&saved).unwrap();
    assert_eq!(store.crew_task("taaaaa").unwrap().unwrap(), saved);

    assert_eq!(store.crew_task_card("taaaaa").unwrap(), None);
    store
        .set_crew_task_card("taaaaa", Some(r#"{"conclusion":"Done"}"#))
        .unwrap();
    assert!(store.crew_task_card("taaaaa").unwrap().is_some());

    assert_eq!(store.crew_task_digest("taaaaa").unwrap(), None);
    store.set_crew_task_digest("taaaaa", "{}", at(3)).unwrap();
    store
        .set_crew_task_digest("taaaaa", r#"{"last":"x"}"#, at(4))
        .unwrap();
    assert_eq!(
        store.crew_task_digest("taaaaa").unwrap(),
        Some((r#"{"last":"x"}"#.to_owned(), at(4)))
    );

    store
        .set_crew_task_paths("taaaaa", &["b.rs".into(), "a.rs".into(), "a.rs".into()])
        .unwrap();
    assert_eq!(store.crew_task_paths("taaaaa").unwrap(), ["a.rs", "b.rs"]);
    store
        .set_crew_task_paths("taaaaa", &["c.rs".into()])
        .unwrap();
    assert_eq!(store.crew_task_paths("taaaaa").unwrap(), ["c.rs"]);
}

#[test]
fn search_reaches_the_spec_report_scope_and_changed_files() {
    let (_dir, mut store) = with_task();
    store
        .set_crew_task_report("taaaaa", "Fixed the 100% case.")
        .unwrap();
    store
        .set_crew_task_paths("taaaaa", &["apps/web/login.tsx".into()])
        .unwrap();
    let mut saved = store.crew_task("taaaaa").unwrap().unwrap();
    saved.scope = r#"["server/mail"]"#.into();
    store.save_crew_task(&saved).unwrap();
    let found = |text: &str| {
        let filter = CrewTaskFilter {
            project: Some("gaaaaa".into()),
            text: Some(text.into()),
            limit: 10,
            ..CrewTaskFilter::default()
        };
        store.crew_task_page(&filter).unwrap().1
    };
    for text in [
        "move the button",
        "100%",
        "login.tsx",
        "server/mail",
        "taaaaa",
    ] {
        assert_eq!(found(text), 1, "{text}");
    }
    assert_eq!(found("100_"), 0);
}

#[test]
fn asks_are_answered_once() {
    let (_dir, mut store) = with_task();
    store.add_crew_ask(&ask("qaaaaa")).unwrap();
    assert_eq!(store.open_crew_asks().unwrap(), [ask("qaaaaa")]);
    assert!(
        store
            .settle_crew_ask("qaaaaa", "answered", Some("Email"), Some("user"), at(3))
            .unwrap()
    );
    assert!(
        !store
            .settle_crew_ask("qaaaaa", "dismissed", None, Some("user"), at(4))
            .unwrap()
    );
    let settled = store.crew_ask("qaaaaa").unwrap().unwrap();
    assert_eq!(settled.state, "answered");
    assert_eq!(settled.answer.as_deref(), Some("Email"));
    assert!(store.open_crew_asks().unwrap().is_empty());
    assert_eq!(store.crew_goal_asks("oaaaaa", 10).unwrap(), [settled]);
}

#[test]
fn an_open_asks_body_changes_until_it_is_settled() {
    let (_dir, mut store) = with_task();
    store.add_crew_ask(&ask("qaaaaa")).unwrap();
    let body = r#"{"text":"Email or SMS?","urgency":"high"}"#;
    assert!(store.set_crew_ask_body("qaaaaa", body).unwrap());
    assert_eq!(store.crew_ask("qaaaaa").unwrap().unwrap().body, body);
    store
        .settle_crew_ask("qaaaaa", "dismissed", None, Some("user"), at(3))
        .unwrap();
    assert!(!store.set_crew_ask_body("qaaaaa", "{}").unwrap());
    assert_eq!(store.crew_ask("qaaaaa").unwrap().unwrap().body, body);
}

#[test]
fn decisions_outlast_commands_and_are_found_by_their_words() {
    let (_dir, mut store) = with_task();
    let mut billing = goal("obbbbb");
    billing.title = "Billing".into();
    store.save_crew_goal(&billing).unwrap();
    let decided =
        |id: &str, goal: &str, body: &str, answer: Option<&str>, second: i64| CrewAskRecord {
            id: id.into(),
            goal: goal.into(),
            body: body.into(),
            state: if answer.is_some() {
                "answered"
            } else {
                "dismissed"
            }
            .into(),
            answer: answer.map(str::to_owned),
            answered_by: Some("user".into()),
            created_at: at(second),
            answered_at: Some(at(second + 1)),
            ..ask(id)
        };
    let email = r#"{"text":"Email or SMS?","options":["Email","SMS"]}"#;
    let region = r#"{"text":"Which region?","options":["Tokyo","Oregon"]}"#;
    let line = r#"{"text":"Rotate the key."}"#;
    store
        .add_crew_ask(&decided("qaaaaa", "oaaaaa", email, Some("Email"), 2))
        .unwrap();
    store
        .add_crew_ask(&decided("qbbbbb", "obbbbb", region, Some("Tokyo, 100%"), 4))
        .unwrap();
    let mut read = decided("qccccc", "oaaaaa", line, None, 6);
    read.kind = "report".into();
    store.add_crew_ask(&read).unwrap();
    // A line a later report replaced, and a question still open, are no decisions.
    let mut replaced = decided("qddddd", "oaaaaa", line, None, 7);
    (replaced.kind, replaced.answered_by) = ("report".into(), None);
    store.add_crew_ask(&replaced).unwrap();
    store.add_crew_ask(&ask("qeeeee")).unwrap();
    // Nor is the notice of a goal another lead opened, however it was settled.
    let opener = r#"{"text":"Release"}"#;
    let mut notice = decided("qfffff", "oaaaaa", opener, None, 8);
    notice.kind = "new_goal".into();
    store.add_crew_ask(&notice).unwrap();
    for index in 0..=KEPT_CREW_ASKS {
        let id = format!("c{index:05}");
        let body = r#"{"command":"git push"}"#;
        let mut command = decided(&id, "oaaaaa", body, Some("approved"), 10 + i64::from(index));
        command.kind = "command".into();
        store.add_crew_ask(&command).unwrap();
    }
    assert!(
        store.crew_ask("c00000").unwrap().is_none(),
        "the oldest command went"
    );
    assert!(store.crew_ask("c00001").unwrap().is_some());

    let all = CrewDecisionFilter {
        project: "gaaaaa".into(),
        goal: None,
        text: None,
        before: None,
        limit: 10,
    };
    let ids = |filter: &CrewDecisionFilter| -> Vec<String> {
        let found = store.crew_decisions(filter).unwrap();
        found.into_iter().map(|decision| decision.id).collect()
    };
    assert_eq!(ids(&all), ["qccccc", "qbbbbb", "qaaaaa"]);
    for (text, found) in [
        ("sms", "qaaaaa"),
        ("OREGON", "qbbbbb"),
        ("billing", "qbbbbb"),
        ("100%", "qbbbbb"),
        ("key", "qccccc"),
    ] {
        let filter = CrewDecisionFilter {
            text: Some(text.into()),
            ..all.clone()
        };
        assert_eq!(ids(&filter), [found], "{text}");
    }
    let none = CrewDecisionFilter {
        text: Some("10_%".into()),
        ..all.clone()
    };
    assert!(ids(&none).is_empty());
    let after = CrewDecisionFilter {
        before: Some((at(5), "qbbbbb".into())),
        ..all.clone()
    };
    assert_eq!(ids(&after), ["qaaaaa"]);
    let of_goal = CrewDecisionFilter {
        goal: Some("obbbbb".into()),
        ..all.clone()
    };
    assert_eq!(ids(&of_goal), ["qbbbbb"]);
    let first = CrewDecisionFilter { limit: 1, ..all };
    assert_eq!(ids(&first), ["qccccc"]);
}

#[test]
fn watches_end_once_and_go_with_their_project() {
    let (_dir, mut store) = with_task();
    store.add_crew_watch(&watch("waaaaa", None)).unwrap();
    store
        .add_crew_watch(&watch("wbbbbb", Some("taaaaa")))
        .unwrap();
    assert_eq!(store.pending_crew_watches().unwrap().len(), 2);
    // SRPTGR5E: one that goes on keeps what it saw, and stays pending.
    let again = r#"{"kind":"time","repeat":{"everyMinutes":5,"times":1}}"#;
    assert!(
        store
            .keep_crew_watch("waaaaa", again, Some("It changed."))
            .unwrap()
    );
    let kept = store.crew_watch("waaaaa").unwrap().unwrap();
    assert_eq!(
        (kept.condition.as_str(), kept.detail.as_deref()),
        (again, Some("It changed."))
    );
    assert_eq!(kept.state, "pending");
    assert!(
        store
            .end_crew_watch("waaaaa", "met", Some("It is there."), at(5))
            .unwrap()
    );
    assert!(!store.keep_crew_watch("waaaaa", again, None).unwrap());
    assert!(
        !store
            .end_crew_watch("waaaaa", "cancelled", None, at(6))
            .unwrap()
    );
    assert_eq!(store.pending_crew_watches().unwrap().len(), 1);
    assert_eq!(store.crew_project_watches("gaaaaa", 10).unwrap().len(), 2);
    assert_eq!(store.crew_project_watches("gaaaaa", 0).unwrap().len(), 1);
    assert_eq!(
        store.crew_task_watches("taaaaa", 10).unwrap()[0].id,
        "wbbbbb"
    );
    store.add_crew_ask(&ask("qaaaaa")).unwrap();
    store.set_crew_task_paths("taaaaa", &["a".into()]).unwrap();
    store.set_crew_task_digest("taaaaa", "{}", at(3)).unwrap();
    assert!(store.delete_crew_project("gaaaaa").unwrap());
    assert!(store.crew_watch("wbbbbb").unwrap().is_none());
    assert!(store.crew_ask("qaaaaa").unwrap().is_none());
    assert!(store.crew_task_paths("taaaaa").unwrap().is_empty());
    assert!(store.crew_task_digest("taaaaa").unwrap().is_none());
}

#[test]
fn marks_are_kept_by_key() {
    let (_dir, mut store) = with_task();
    store.set_crew_mark("quota:a:90", "1").unwrap();
    store.set_crew_mark("quota:a:90", "2").unwrap();
    store.set_crew_mark("other", "3").unwrap();
    assert_eq!(store.crew_mark("quota:a:90").unwrap().as_deref(), Some("2"));
    assert_eq!(store.forget_crew_marks("quota:").unwrap(), 1);
    assert_eq!(store.crew_mark("quota:a:90").unwrap(), None);
    assert_eq!(store.crew_mark("other").unwrap().as_deref(), Some("3"));
}

#[test]
fn changes_and_run_times_are_read_back() {
    let (_dir, mut store) = with_task();
    let mut saved = store.crew_task("taaaaa").unwrap().unwrap();
    saved.state = "done".into();
    saved.started_at = Some(at(10));
    saved.settled_at = Some(at(70));
    saved.since = at(70);
    store.save_crew_task(&saved).unwrap();
    assert_eq!(store.crew_member_run_seconds("maaaab", 5).unwrap(), [60]);
    assert_eq!(
        store
            .crew_tasks_changed_since("gaaaaa", at(60), 5)
            .unwrap()
            .len(),
        1
    );
    assert!(
        store
            .crew_tasks_changed_since("gaaaaa", at(80), 5)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn settings_templates_and_codex_homes_are_kept() {
    let (_dir, mut store, _) = with_goal();
    let mut project = store.crew_project("gaaaaa").unwrap().unwrap();
    project.settings = Some(r#"{"spareWorktrees":2}"#.into());
    project.members[1].template = Some(r#"{"specTemplate":["Why"]}"#.into());
    store.save_crew_project(&project).unwrap();
    assert_eq!(store.crew_project("gaaaaa").unwrap().unwrap(), project);
    let mut agent = store.host_agent("a0001").unwrap().unwrap();
    agent.codex_home = Some("/Users/a/.codex-work".into());
    store.update_host_agent(&agent).unwrap();
    assert_eq!(store.host_agent("a0001").unwrap().unwrap(), agent);
}
