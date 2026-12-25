use pretty_assertions::assert_eq;
use serde_json::json;

use super::*;
use crate::codex::rows::row_id;

const TURN: &str = "turn-of-the-conversation";
const ITS: &str = "turn-of-the-subagent";
const BEGAN: i64 = 1_798_021_716_060;

fn at(after: i64) -> Timestamp {
    Timestamp::from_millisecond(BEGAN + after).unwrap()
}

const OF_THE_MAIN: Of<'static> = Of {
    agent: None,
    turn: TURN,
};

fn starts(id: &str, thread: &str) -> Value {
    json!({
        "type": "subAgentActivity",
        "id": id,
        "kind": "started",
        "agentThreadId": thread,
        "agentPath": "/root/counter",
        "model": "gpt-6.2-sol",
        "startedAtMs": BEGAN,
        "completedAtMs": BEGAN,
    })
}

fn command(id: &str) -> Value {
    json!({
        "type": "commandExecution",
        "id": id,
        "command": "/bin/bash -lc ls",
        "status": "completed",
        "startedAtMs": BEGAN + 1,
        "completedAtMs": BEGAN + 2,
    })
}

fn only(subagents: &Subagents) -> &Task {
    assert_eq!(subagents.tasks().len(), 1, "{:?}", subagents.tasks());
    &subagents.tasks()[0]
}

/// The history that says who started it may be read long after it was found to run.
#[test]
fn one_heard_to_run_first_is_joined_to_the_item_that_started_it() {
    for is_live in [true, false] {
        let mut subagents = Subagents::default();
        subagents.runs("a", "Curie", at(5));
        assert!(subagents.does("a", (ITS, false), &command("c1"), at(6)));
        assert_eq!(only(&subagents).title, "Curie");
        let starts = starts("s1", "a");
        let is_news = if is_live {
            subagents.starts(OF_THE_MAIN, &starts)
        } else {
            subagents.started_before(OF_THE_MAIN, &starts)
        };
        assert!(is_news);
        let task = only(&subagents);
        let known = (task.id.clone(), task.title.as_str(), task.steps.len());
        assert_eq!(known, (row_id("s1", TURN), "counter", 1));
        assert_eq!(
            (task.state, task.started_at),
            (TaskState::Running, Some(at(0)))
        );
        assert_eq!(task.model.as_deref(), Some("gpt-6.2-sol"));
        assert!(!subagents.starts(OF_THE_MAIN, &starts), "told twice");
        assert!(!subagents.started_before(OF_THE_MAIN, &starts));
        assert_eq!(subagents.running(&row_id("s1", TURN)), Some("a"));
    }
}

#[test]
fn one_read_from_the_history_is_a_task_once_it_runs() {
    let mut subagents = Subagents::default();
    assert!(!subagents.started_before(OF_THE_MAIN, &starts("s1", "a")));
    assert!(subagents.tasks().is_empty());
    assert!(!subagents.does("a", (ITS, false), &command("c1"), at(6)));
    subagents.runs("a", "", at(5));
    assert_eq!(only(&subagents).id, row_id("s1", TURN));
}

#[test]
fn only_an_item_that_starts_one_is_of_any() {
    let mut waits = starts("s1", "a");
    waits["kind"] = json!("interacted");
    let mut sends = json!({
        "type": "collabAgentToolCall",
        "id": "s2",
        "tool": "sendInput",
        "status": "completed",
        "receiverThreadIds": ["a"],
    });
    for item in [&waits, &sends] {
        let mut subagents = Subagents::default();
        assert!(!subagents.starts(OF_THE_MAIN, item));
        assert!(!subagents.started_before(OF_THE_MAIN, item));
        subagents.runs("a", "Curie", at(5));
        assert_eq!(only(&subagents).title, "Curie", "{item}");
        assert_eq!(read(OF_THE_MAIN, item, &[]), None);
        assert_eq!(thread_in(item), None);
    }
    sends["tool"] = json!("spawnAgent");
    assert_eq!(thread_in(&sends), Some("a"));
}

#[test]
fn what_is_kept_of_them_has_a_bound() {
    let mut subagents = Subagents::default();
    for number in 0..KEPT_BEGUN + 50 {
        let starts = starts("s1", &format!("thread-{number:04}"));
        subagents.started_before(OF_THE_MAIN, &starts);
    }
    assert_eq!(subagents.begun.len(), KEPT_BEGUN);
    assert!(!subagents.begun.contains_key("thread-0049"), "the oldest");
    assert!(subagents.begun.contains_key("thread-0050"));

    subagents.runs("a", "Curie", at(0));
    let before = subagents.bytes();
    let piece = "é".repeat(MAX_SAID_BYTES / 4);
    for _ in 0..10 {
        subagents.says("a", "m1", &piece);
    }
    let said = subagents.bytes() - before;
    assert!(said <= MAX_SAID_BYTES + 2, "{said}");
    subagents.says("a", "m2", "Three");
    subagents.ends("a", &json!({ "status": "interrupted" }), at(9));
    let task = subagents.tasks().last().expect("its task");
    assert_eq!(
        (task.state, task.result.as_str()),
        (TaskState::Stopped, "Three")
    );
    assert_eq!(task.ended_at, Some(at(9)));
}
