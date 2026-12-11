use pretty_assertions::assert_eq;

use super::*;
use crate::crew_ops::CrewPathKind;
use crate::crew_tasks::tests::{at, task, with_goal};

fn thread(id: &str, state: &str, seconds: i64) -> CrewThreadRecord {
    CrewThreadRecord {
        id: id.into(),
        goal: "oaaaaa".into(),
        kind: "question".into(),
        state: state.into(),
        passed_up: None,
        is_for_you: false,
        can_wake: None,
        member_posts: 0,
        created_at: at(seconds),
        updated_at: at(seconds),
    }
}

fn post(id: &str, thread: &str, kind: &str, text: &str, seconds: i64) -> CrewPostRecord {
    CrewPostRecord {
        seq: 0,
        id: id.into(),
        thread: thread.into(),
        goal: "oaaaaa".into(),
        kind: kind.into(),
        author: "task".into(),
        author_task: Some("taaaaa".into()),
        author_member: Some("maaaab".into()),
        author_name: Some("Front".into()),
        is_to_all: false,
        paths: r#"["src/api/user.rs"]"#.into(),
        text: text.into(),
        fact: None,
        due_at: None,
        due_left: None,
        created_at: at(seconds),
    }
}

fn delivery(post: &str, recipient: &str, stage: &str) -> CrewDeliveryRecord {
    CrewDeliveryRecord {
        post: post.into(),
        recipient: recipient.into(),
        name: Some("Back".into()),
        stage: stage.into(),
        changed_at: at(5),
    }
}

fn with_tasks() -> (tempfile::TempDir, Store) {
    let (dir, mut store, _) = with_goal();
    store
        .add_crew_tasks(&[
            (task("taaaaa", "oaaaaa", "working"), "Front.".into()),
            (task("tbbbbb", "oaaaaa", "working"), "Back.".into()),
        ])
        .unwrap();
    (dir, store)
}

#[test]
fn a_post_is_kept_with_its_thread_and_recipients() {
    let (_dir, mut store) = with_tasks();
    let question = post("pp01", "hh01", "question", "Which field?", 2);
    store
        .add_crew_post(
            &thread("hh01", "open", 2),
            &question,
            &[delivery("pp01", "tbbbbb", "pending")],
        )
        .unwrap();
    let mut answered = thread("hh01", "answered", 3);
    answered.member_posts = 2;
    let mut answer = post("pp02", "hh01", "answer", "Use email.", 3);
    answer.author_task = Some("tbbbbb".into());
    store
        .add_crew_post(&answered, &answer, &[delivery("pp02", "taaaaa", "pending")])
        .unwrap();

    let kept = store.crew_thread("hh01").unwrap().unwrap();
    assert_eq!(kept.state, "answered");
    assert_eq!(kept.member_posts, 2);
    assert_eq!(kept.created_at, at(2), "made once");
    let posts = store.crew_thread_posts("hh01").unwrap();
    assert_eq!(
        posts
            .iter()
            .map(|post| post.id.as_str())
            .collect::<Vec<_>>(),
        ["pp01", "pp02"]
    );
    assert!(posts[0].seq < posts[1].seq);
    assert_eq!(store.crew_post("pp02").unwrap().unwrap().text, "Use email.");

    let waiting = store.crew_waiting_deliveries("tbbbbb").unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].1.id, "pp01");
    let moved = store
        .move_crew_deliveries("tbbbbb", &["pp01".into()], &["pending"], "read", at(9))
        .unwrap();
    assert_eq!(moved, 1);
    assert!(store.crew_waiting_deliveries("tbbbbb").unwrap().is_empty());
    let stages: Vec<(String, String)> = store
        .crew_thread_deliveries("hh01")
        .unwrap()
        .into_iter()
        .map(|delivery| (delivery.recipient, delivery.stage))
        .collect();
    assert_eq!(
        stages,
        [
            ("tbbbbb".to_owned(), "read".to_owned()),
            ("taaaaa".to_owned(), "pending".to_owned())
        ]
    );
    assert_eq!(store.crew_all_waiting_deliveries().unwrap().len(), 1);
}

#[test]
fn a_goal_keeps_its_newest_posts_and_lets_go_of_empty_threads() {
    let (_dir, mut store) = with_tasks();
    store
        .add_crew_post(
            &thread("hold", "open", 1),
            &post("pold", "hold", "warning", "old", 1),
            &[delivery("pold", "tbbbbb", "pending")],
        )
        .unwrap();
    for number in 0..KEPT_CREW_POSTS {
        let id = format!("p{number:05}");
        store
            .add_crew_post(
                &thread("hnew", "open", 2),
                &post(&id, "hnew", "warning", "new", 2),
                &[],
            )
            .unwrap();
    }
    assert!(store.crew_post("pold").unwrap().is_none());
    assert!(
        store.crew_thread("hold").unwrap().is_none(),
        "nothing left in it"
    );
    assert!(store.crew_waiting_deliveries("tbbbbb").unwrap().is_empty());
    assert_eq!(
        store.crew_thread_posts("hnew").unwrap().len(),
        KEPT_CREW_POSTS
    );
}

#[test]
fn threads_page_by_their_latest_change_and_archiving_closes_the_open_ones() {
    let (_dir, mut store) = with_tasks();
    for (id, state, seconds) in [
        ("hh01", "open", 1),
        ("hh02", "decided", 2),
        ("hh03", "with_lead", 3),
    ] {
        let mut kept = post(&format!("p{id}"), id, "question", "?", seconds);
        if state == "decided" {
            kept.kind = "decision".into();
        }
        store
            .add_crew_post(&thread(id, state, seconds), &kept, &[])
            .unwrap();
    }
    let ids = |threads: Vec<CrewThreadRecord>| -> Vec<String> {
        threads.into_iter().map(|thread| thread.id).collect()
    };
    assert_eq!(
        ids(store.crew_goal_threads("oaaaaa", None, 2).unwrap()),
        ["hh03", "hh02"]
    );
    assert_eq!(
        ids(store
            .crew_goal_threads("oaaaaa", Some((at(2), "hh02")), 2)
            .unwrap()),
        ["hh01"]
    );
    assert_eq!(ids(store.crew_threads_waiting().unwrap()), ["hh03"]);
    assert_eq!(
        store
            .crew_goal_decisions("oaaaaa")
            .unwrap()
            .into_iter()
            .map(|post| post.id)
            .collect::<Vec<_>>(),
        ["phh02"]
    );

    assert_eq!(store.close_crew_threads("oaaaaa", at(9)).unwrap(), 2);
    let states: Vec<String> = store
        .crew_goal_threads("oaaaaa", None, 10)
        .unwrap()
        .into_iter()
        .map(|thread| format!("{}:{}", thread.id, thread.state))
        .collect();
    assert_eq!(states, ["hh03:closed", "hh01:closed", "hh02:decided"]);
}

#[test]
fn posts_are_found_by_words_paths_author_and_time() {
    let (_dir, mut store) = with_tasks();
    store
        .add_crew_post(
            &thread("hh01", "open", 1),
            &post("pp01", "hh01", "warning", "The API CHANGED", 10),
            &[],
        )
        .unwrap();
    let mut claim = post("pp02", "hh02", "claim", "", 20);
    claim.paths = r#"["docs/api.md"]"#.into();
    store
        .add_crew_post(&thread("hh02", "open", 20), &claim, &[])
        .unwrap();
    let found = store.search_crew_posts("oaaaaa", "api", 10).unwrap();
    assert_eq!(found.len(), 1, "claims are not searched");
    assert_eq!(found[0].id, "pp01");
    assert_eq!(
        store.search_crew_posts("oaaaaa", "user.rs", 10).unwrap()[0].id,
        "pp01"
    );
    assert_eq!(
        store.crew_task_posts_since("taaaaa", at(15)).unwrap().len(),
        1
    );
    assert_eq!(
        store.crew_goal_posts_since("oaaaaa", at(0)).unwrap().len(),
        2
    );
    assert_eq!(store.crew_goal_claims("oaaaaa").unwrap()[0].id, "pp02");
    let to = store
        .crew_deliveries_to("tbbbbb", "oaaaaa", &["warning", "system"])
        .unwrap();
    assert!(to.is_empty());
}

#[test]
fn a_question_keeps_its_time_and_said_once_is_once() {
    let (_dir, mut store) = with_tasks();
    store
        .add_crew_post(
            &thread("hh01", "open", 1),
            &post("pp01", "hh01", "question", "?", 1),
            &[],
        )
        .unwrap();
    store
        .set_crew_post_due("pp01", Some(at(1801)), None)
        .unwrap();
    assert_eq!(
        store.crew_timed_questions().unwrap()[0].due_at,
        Some(at(1801))
    );
    store.set_crew_post_due("pp01", None, Some(1000)).unwrap();
    assert_eq!(
        store.crew_timed_questions().unwrap()[0].due_left,
        Some(1000)
    );
    store.end_crew_thread_dues("hh01").unwrap();
    assert!(store.crew_timed_questions().unwrap().is_empty());

    assert!(
        store
            .mark_crew_board_once("oaaaaa", "overlap:a:b", at(1))
            .unwrap()
    );
    assert!(
        !store
            .mark_crew_board_once("oaaaaa", "overlap:a:b", at(2))
            .unwrap()
    );

    assert_eq!(store.crew_board_hour("oaaaaa").unwrap(), None);
    let hour = CrewBoardHour {
        hour: at(3600),
        turns: 20,
        is_told: true,
    };
    store.set_crew_board_hour("oaaaaa", &hour).unwrap();
    assert_eq!(store.crew_board_hour("oaaaaa").unwrap(), Some(hour));
}

#[test]
fn a_tasks_paths_are_written_by_kind() {
    let (_dir, mut store) = with_tasks();
    store
        .set_crew_task_paths("taaaaa", &["b.rs".into(), "a.rs".into()])
        .unwrap();
    let added = store
        .add_crew_task_paths(
            "taaaaa",
            CrewPathKind::Claimed,
            &["src/api".into(), "src/api".into(), "src/db".into()],
        )
        .unwrap();
    assert_eq!(added, ["src/api", "src/db"]);
    let again = store
        .add_crew_task_paths("taaaaa", CrewPathKind::Claimed, &["src/api".into()])
        .unwrap();
    assert!(again.is_empty());
    store
        .set_crew_task_paths_of("taaaaa", CrewPathKind::Declared, &["src".into()])
        .unwrap();
    store
        .set_crew_task_paths("taaaaa", &["c.rs".into()])
        .unwrap();
    assert_eq!(store.crew_task_paths("taaaaa").unwrap(), ["c.rs"]);
    assert_eq!(
        store
            .crew_task_paths_of("taaaaa", CrewPathKind::Claimed)
            .unwrap(),
        ["src/api", "src/db"],
        "changing one kind leaves the others"
    );
    assert_eq!(
        store
            .crew_task_paths_of("taaaaa", CrewPathKind::Declared)
            .unwrap(),
        ["src"]
    );
}

#[test]
fn the_board_goes_with_its_project_and_a_reset() {
    let (_dir, mut store) = with_tasks();
    store
        .add_crew_post(
            &thread("hh01", "open", 1),
            &post("pp01", "hh01", "question", "?", 1),
            &[delivery("pp01", "tbbbbb", "pending")],
        )
        .unwrap();
    store.mark_crew_board_once("oaaaaa", "k", at(1)).unwrap();
    assert!(store.delete_crew_project("gaaaaa").unwrap());
    assert!(store.crew_thread("hh01").unwrap().is_none());
    assert!(store.crew_post("pp01").unwrap().is_none());
    assert!(store.crew_all_waiting_deliveries().unwrap().is_empty());

    let (_dir, mut store) = with_tasks();
    store
        .add_crew_post(
            &thread("hh02", "open", 1),
            &post("pp02", "hh02", "warning", "!", 1),
            &[],
        )
        .unwrap();
    store.erase(&[], &[]).unwrap();
    assert!(store.crew_thread("hh02").unwrap().is_none());
}

#[test]
fn what_a_task_owes_asked_and_has_not_read_is_counted() {
    let (_dir, mut store) = with_tasks();
    store
        .add_crew_post(
            &thread("hh01", "open", 1),
            &post("pp01", "hh01", "question", "Which field?", 1),
            &[delivery("pp01", "tbbbbb", "pending")],
        )
        .unwrap();
    let mut warning = post("pp02", "hh02", "warning", "API changed", 2);
    warning.kind = "warning".into();
    store
        .add_crew_post(
            &thread("hh02", "open", 2),
            &warning,
            &[delivery("pp02", "tbbbbb", "later")],
        )
        .unwrap();
    let ids = |posts: Vec<CrewPostRecord>| -> Vec<String> {
        posts.into_iter().map(|post| post.id).collect()
    };
    assert_eq!(ids(store.crew_owed_questions("tbbbbb").unwrap()), ["pp01"]);
    assert_eq!(ids(store.crew_asked_questions("taaaaa").unwrap()), ["pp01"]);
    assert_eq!(ids(store.crew_unread_warnings("tbbbbb").unwrap()), ["pp02"]);

    let mut answer = post("pp03", "hh01", "answer", "email", 3);
    answer.author_task = Some("tbbbbb".into());
    store
        .add_crew_post(
            &thread("hh01", "answered", 3),
            &answer,
            &[delivery("pp03", "taaaaa", "pending")],
        )
        .unwrap();
    assert!(store.crew_owed_questions("tbbbbb").unwrap().is_empty());
    assert!(store.crew_asked_questions("taaaaa").unwrap().is_empty());
    store
        .move_crew_deliveries("tbbbbb", &["pp02".into()], &["later"], "read", at(4))
        .unwrap();
    assert!(store.crew_unread_warnings("tbbbbb").unwrap().is_empty());
}
