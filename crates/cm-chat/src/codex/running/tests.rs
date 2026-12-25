//! Items and lists as the official server was recorded to tell them.

use cm_chat_proto::limits::DESKTOP_TASK_RESULT_BYTES;
use pretty_assertions::assert_eq;
use serde_json::json;

use super::tail::MAX_TAIL_BYTES;
use super::*;
use crate::conversation::tasks::new_task;
use crate::conversation::{TaskKind, TaskState};

const MAIN: &str = "thread-main";
/// An id like those of the real service; the recorded ones are short, and begin anew each turn.
const LONG: &str = "exec-d5a2ed19-6917-4b19-a7e5-89c0547be0fd";
const LINE: &str = "echo ready; sleep 2; echo late; sleep 60";
const BEGAN: i64 = 1_798_021_743_614;
const ENDED: i64 = 1_798_021_750_992;

fn at(ms: i64) -> Timestamp {
    Timestamp::from_millisecond(ms).unwrap()
}

fn now() -> Timestamp {
    at(BEGAN + 60_000)
}

/// `item` with `fields` in place of its own.
fn with(mut item: Value, fields: Value) -> Value {
    let fields = fields.as_object().unwrap().clone();
    item.as_object_mut().unwrap().extend(fields);
    item
}

/// `item/started`.
fn command(id: &str) -> Value {
    json!({
        "type": "commandExecution",
        "id": id,
        "pluginId": null,
        "scriptPath": null,
        "command": format!("/bin/bash -lc '{LINE}'"),
        "cwd": "/home/lab/work",
        "processId": "7106",
        "source": "unifiedExecStartup",
        "status": "inProgress",
        "commandActions": [{ "type": "unknown", "command": LINE }],
        "aggregatedOutput": null,
        "exitCode": null,
        "durationMs": null,
        "startedAtMs": BEGAN,
        "completedAtMs": null,
    })
}

/// `item/completed`, as of a command that came to its end, but for `fields`.
fn completed(id: &str, fields: Value) -> Value {
    let end = json!({
        "status": "completed",
        "aggregatedOutput": "ready\nlate\n",
        "exitCode": 0,
        "durationMs": ENDED - BEGAN,
        "completedAtMs": ENDED,
    });
    with(command(id), with(end, fields))
}

fn killed(id: &str) -> Value {
    completed(id, json!({ "status": "failed", "exitCode": 137 }))
}

/// The end the conversation makes up for a command that is on no list any more.
fn missing(id: &str) -> Value {
    json!({ "type": "commandExecution", "id": id, "status": "failed", "exitCode": -1 })
}

/// One of `thread/backgroundTerminals/list`.
fn listed(item: &str, process: &str) -> Value {
    json!({
        "itemId": item,
        "processId": process,
        "command": LINE,
        "cwd": "/home/lab/work",
        "osPid": null,
        "cpuPercent": null,
        "rssKb": null,
    })
}

/// One command, which goes on without its turn.
fn going_on(item: &str) -> Running {
    let mut running = Running::default();
    running.started(MAIN, "turn-1", &command(item));
    assert_eq!(running.turn_over("turn-1", &[]), 1);
    running
}

fn ids(running: &Running) -> Vec<&str> {
    running.tasks().iter().map(|task| &*task.id).collect()
}

fn states(running: &Running) -> Vec<TaskState> {
    running.tasks().iter().map(|task| task.state).collect()
}

fn task(id: &str, started_at: Timestamp) -> Task {
    Task {
        title: LINE.to_owned(),
        command: LINE.to_owned(),
        cli_id: Some(id.to_owned()),
        parent: Some(MAIN.to_owned()),
        ..new_task(id, TaskKind::Shell, Some(started_at))
    }
}

fn place(turn: &str, item: &str) -> Place {
    Place {
        thread: MAIN.to_owned(),
        turn: turn.to_owned(),
        item: item.to_owned(),
        process: Some("7106".to_owned()),
    }
}

#[test]
fn a_command_that_outlives_its_turn_is_a_task() {
    let id = row_id("c2", "turn-1");
    let mut running = Running::default();
    running.started(MAIN, "turn-1", &command("c2"));
    assert!(running.is_any_running());
    assert!(running.tasks().is_empty());
    assert_eq!(running.place_of(&id), None);
    assert_eq!(running.turn_over("turn-1", &[]), 1);
    assert_eq!(running.tasks(), [task(&id, at(BEGAN))]);
    assert!(running.tasks()[0].is_background);
    assert_eq!(running.place_of(&id), Some(&place("turn-1", "c2")));
}

#[test]
fn a_command_that_ends_in_its_turn_is_none() {
    let mut running = Running::default();
    running.started(MAIN, "turn-1", &command("c1"));
    assert!(!running.wrote("turn-1", "c1", "ready\n"));
    assert!(!running.ended("turn-1", &completed("c1", json!({})), now()));
    assert!(!running.is_any_running());
    assert_eq!(running.turn_over("turn-1", &[]), 0);
    assert!(running.tasks().is_empty());
}

#[test]
fn a_command_a_stop_did_not_end_is_a_task_after_all() {
    let mut running = Running::default();
    running.started(MAIN, "turn-1", &command("c1"));
    running.started(MAIN, "turn-2", &command("c1"));
    assert_eq!(running.turn_over("turn-1", &["c1".to_owned()]), 0);
    assert!(running.tasks().is_empty());
    running.list_all_left();
    assert_eq!(ids(&running), [row_id("c1", "turn-1")]);
    assert!(running.wrote("turn-1", "c1", "more\n"));
}

#[test]
fn a_task_goes_by_the_first_line_of_its_command() {
    let script = "\n  npm run build\nnpm start";
    let words = json!({ "command": format!("/bin/bash -lc '{script}'") });
    let mut running = Running::default();
    running.started(MAIN, "turn-1", &with(command("c2"), words));
    running.turn_over("turn-1", &[]);
    assert_eq!(running.tasks()[0].title, "npm run build");
    assert_eq!(running.tasks()[0].command, script);
}

#[test]
fn a_subagents_command_names_its_thread() {
    let mut running = Running::default();
    running.started("thread-helper", "turn-7", &command(LONG));
    running.turn_over("turn-7", &[]);
    assert_eq!(ids(&running), [LONG]);
    let parent = running.tasks()[0].parent.as_deref();
    assert_eq!(parent, Some("thread-helper"));
    let thread = running.place_of(LONG).map(|place| &*place.thread);
    assert_eq!(thread, Some("thread-helper"));
}

#[test]
fn what_a_stop_ends_is_a_task_only_if_it_goes_on_all_the_same() {
    let mut running = Running::default();
    for item in ["a1", "b1", "b2"] {
        running.started(MAIN, "turn-1", &command(item));
    }
    let ending = ["b1".to_owned(), "b2".to_owned()];
    assert_eq!(running.turn_over("turn-1", &ending), 1);
    assert_eq!(ids(&running), [row_id("a1", "turn-1")]);
    assert!(!running.ended("turn-1", &killed("b1"), now()));
    assert!(running.is_any_running());
    assert_eq!(running.turn_over("turn-1", &[]), 2);
    let left = [row_id("a1", "turn-1"), row_id("b2", "turn-1")];
    assert_eq!(ids(&running), left);
}

#[test]
fn a_command_of_a_turn_that_is_over_is_a_task_at_once() {
    // The history does not tell the process.
    let item = with(command("c2"), json!({ "processId": null }));
    let mut running = Running::default();
    assert_eq!(running.turn_over("turn-1", &[]), 0);
    running.started(MAIN, "turn-1", &item);
    assert_eq!(ids(&running), [row_id("c2", "turn-1")]);
    // It is read again over every new connection.
    running.started(MAIN, "turn-1", &item);
    assert_eq!(running.turn_over("turn-1", &[]), 1);
    assert_eq!(running.tasks().len(), 1);
}

#[test]
fn a_command_told_again_only_learns_its_process() {
    let process = |process: Value| with(command("c2"), json!({ "processId": process }));
    let mut running = Running::default();
    running.started(MAIN, "turn-1", &process(json!(null)));
    running.wrote("turn-1", "c2", "ready\n");
    running.turn_over("turn-1", &[]);
    let id = row_id("c2", "turn-1");
    for (told, known) in [
        (json!(null), None),
        (json!("7106"), Some("7106")),
        (json!("40040"), Some("7106")),
    ] {
        running.started(MAIN, "turn-1", &process(told));
        let place = running.place_of(&id).unwrap();
        assert_eq!(place.process.as_deref(), known);
    }
    assert_eq!(running.tasks().len(), 1);
    assert_eq!(running.tasks()[0].result, "ready\n");
}

#[test]
fn a_command_that_ended_comes_back_only_by_being_begun_again() {
    let mut running = going_on("c2");
    assert!(running.ended("turn-1", &completed("c2", json!({})), now()));
    running.started(MAIN, "turn-1", &command("c2"));
    assert!(!running.is_any_running());
    assert_eq!(states(&running), [TaskState::Done]);
    let again = with(command("c2"), json!({ "startedAtMs": ENDED + 1 }));
    running.started(MAIN, "turn-1", &again);
    assert!(running.is_any_running());
    assert_eq!(states(&running), [TaskState::Running]);
}

#[test]
fn the_same_id_in_another_turn_is_another_command() {
    let other = json!({ "processId": "25234" });
    let mut running = going_on("c1");
    running.started(MAIN, "turn-2", &with(command("c1"), other.clone()));
    running.wrote("turn-2", "c1", "line 1\n");
    running.wrote("turn-1", "c1", "late\n");
    assert_eq!(running.tasks()[0].result, "late\n");
    assert!(!running.ended("turn-2", &completed("c1", other), now()));
    assert_eq!(states(&running), [TaskState::Running]);
    assert!(running.ended("turn-1", &completed("c1", json!({})), now()));
    assert_eq!(states(&running), [TaskState::Done]);
    assert!(!running.is_any_running());
}

#[test]
fn a_task_shows_what_it_wrote_before_and_since() {
    let mut running = Running::default();
    running.started(MAIN, "turn-1", &command("c2"));
    running.wrote("turn-1", "c2", "ready\n");
    running.turn_over("turn-1", &[]);
    assert_eq!(running.tasks()[0].result, "ready\n");
    running.wrote("turn-1", "c2", "late\n");
    running.wrote("turn-1", "c9", "of a command nobody knows\n");
    running.wrote("turn-2", "c2", "of another turn\n");
    assert_eq!(running.tasks()[0].result, "ready\nlate\n");
}

#[test]
fn a_command_that_never_stops_writing_keeps_to_its_room() {
    let piece = "\u{4f60}\u{597d} ".repeat(1000);
    let mut running = Running::default();
    running.started(MAIN, "turn-1", &command("c1"));
    for _ in 0..50 {
        running.wrote("turn-1", "c1", &piece);
    }
    assert!(running.bytes() < MAX_TAIL_BYTES + 1024);
    running.turn_over("turn-1", &[]);
    for _ in 0..50 {
        running.wrote("turn-1", "c1", &piece);
    }
    assert!(running.bytes() < MAX_TAIL_BYTES + 1024);
    let result = running.tasks()[0].result.as_str();
    assert!(result.len() > MAX_TAIL_BYTES - 4 && result.len() <= MAX_TAIL_BYTES);
    assert!(piece.repeat(5).ends_with(result));
}

#[test]
fn tells_how_a_command_ended() {
    for (status, exit, state) in [
        ("completed", json!(0), TaskState::Done),
        ("completed", json!(null), TaskState::Done),
        ("failed", json!(1), TaskState::Failed),
        ("failed", json!(128), TaskState::Failed),
        ("failed", json!(null), TaskState::Failed),
        ("failed", json!(-1), TaskState::Stopped),
        ("failed", json!(137), TaskState::Stopped),
        ("failed", json!(143), TaskState::Stopped),
        ("declined", json!(null), TaskState::Stopped),
    ] {
        let mut running = going_on("c2");
        let end = completed("c2", json!({ "status": status, "exitCode": exit }));
        assert!(running.ended("turn-1", &end, now()));
        assert_eq!(states(&running), [state], "{status} {exit}");
        assert!(!running.is_any_running());
    }
}

#[test]
fn a_task_ended_when_the_server_says_so_and_else_now() {
    for (told, ended_at) in [(json!(ENDED), at(ENDED)), (json!(null), now())] {
        let mut running = going_on("c2");
        let end = completed("c2", json!({ "completedAtMs": told }));
        assert!(running.ended("turn-1", &end, now()));
        assert_eq!(running.tasks()[0].ended_at, Some(ended_at));
    }
}

#[test]
fn the_servers_own_account_of_the_output_counts() {
    // It has none of a command that wrote nothing it kept.
    for (told, result) in [
        (json!("ready\nlate\n"), "ready\nlate\n"),
        (json!(null), "late\n"),
    ] {
        let mut running = going_on("c2");
        running.wrote("turn-1", "c2", "late\n");
        let end = completed("c2", json!({ "aggregatedOutput": told }));
        assert!(running.ended("turn-1", &end, now()));
        assert_eq!(running.tasks()[0].result, result);
    }
}

#[test]
fn a_long_output_is_shown_from_its_end() {
    let output = "x".repeat(DESKTOP_TASK_RESULT_BYTES) + "\u{4f60}\u{597d}\n";
    let mut running = going_on("c2");
    let end = completed("c2", json!({ "aggregatedOutput": output }));
    assert!(running.ended("turn-1", &end, now()));
    let result = running.tasks()[0].result.as_str();
    assert_eq!(result.len(), DESKTOP_TASK_RESULT_BYTES);
    assert!(output.ends_with(result));
}

#[test]
fn the_end_of_a_command_nobody_knows_changes_nothing() {
    let mut running = going_on("c2");
    let before = running.tasks().to_vec();
    assert!(!running.ended("turn-1", &completed("c9", json!({})), now()));
    assert!(!running.ended("turn-2", &completed("c2", json!({})), now()));
    assert!(!running.ended("turn-1", &missing("c9"), now()));
    assert_eq!(running.tasks(), before);
    assert!(running.is_any_running());
}

#[test]
fn keeps_every_task_that_runs_and_the_newest_of_those_that_ended() {
    let mut running = Running::default();
    for index in 0..70 {
        running.started(MAIN, "turn-1", &command(&format!("c{index}")));
    }
    assert_eq!(running.turn_over("turn-1", &[]), 70);
    // The ones begun last end first.
    for index in (10..70).rev() {
        let end = json!({ "completedAtMs": ENDED - index });
        let end = completed(&format!("c{index}"), end);
        assert!(running.ended("turn-1", &end, now()));
    }
    let left: Vec<String> = (0..60)
        .map(|index| row_id(&format!("c{index}"), "turn-1"))
        .collect();
    assert_eq!(ids(&running), left);
    let runs = |task: &&Task| task.state == TaskState::Running;
    assert_eq!(running.tasks().iter().take_while(runs).count(), 10);
    assert_eq!(running.tasks().iter().filter(runs).count(), 10);
}

#[test]
fn a_stop_shows_until_it_comes_to_something() {
    let id = row_id("c2", "turn-1");
    let mut running = going_on("c2");
    running.started(MAIN, "turn-2", &command("c3"));
    running.note_stopping(&id);
    // No task, and nobody at all.
    running.note_stopping(&row_id("c3", "turn-2"));
    running.note_stopping("c9");
    running.keep_running("c9");
    assert_eq!(running.stopping(), [&id]);
    running.keep_running(&id);
    assert!(running.stopping().is_empty());
    assert_eq!(states(&running), [TaskState::Running]);
    running.note_stopping(&id);
    assert!(running.ended("turn-1", &killed("c2"), now()));
    assert!(running.stopping().is_empty());
    assert_eq!(running.place_of(&id), None);
    assert_eq!(states(&running), [TaskState::Stopped]);
}

#[test]
fn nothing_runs_once_the_conversation_cannot_be_followed() {
    let mut running = going_on("c1");
    assert!(running.ended("turn-1", &completed("c1", json!({})), now()));
    running.started(MAIN, "turn-1", &command("c2"));
    running.started(MAIN, "turn-2", &command("c3"));
    assert!(running.found(MAIN, &listed(LONG, "40040"), now()));
    running.note_stopping(LONG);
    let end = at(BEGAN + 90_000);
    running.settle_all(end);
    assert!(!running.is_any_running());
    assert!(running.stopping().is_empty());
    let ends: Vec<_> = running
        .tasks()
        .iter()
        .map(|task| (task.state, task.ended_at))
        .collect();
    let (done, stopped) = (TaskState::Done, TaskState::Stopped);
    assert_eq!(
        ends,
        [
            (done, Some(at(ENDED))),
            (stopped, Some(end)),
            (stopped, Some(end)),
        ]
    );
}

#[test]
fn counts_what_it_holds() {
    let mut running = Running::default();
    assert_eq!(running.bytes(), 0);
    running.started(MAIN, "turn-1", &command("c2"));
    let one = running.bytes();
    assert!(one > LINE.len());
    running.wrote("turn-1", "c2", &"x".repeat(1000));
    assert_eq!(running.bytes(), one + 1000);
    running.turn_over("turn-1", &[]);
    let known = running.bytes();
    assert!(known > one + 1000 + LINE.len());
    assert!(running.found(MAIN, &listed(LONG, "40040"), now()));
    assert!(running.bytes() > known + LINE.len());
}

#[test]
fn a_damaged_message_changes_nothing() {
    let mut running = going_on("c2");
    let before = running.tasks().to_vec();
    for item in [
        json!(null),
        json!(["c2"]),
        json!({}),
        json!({ "id": 2, "itemId": 2, "completedAtMs": ENDED }),
        json!({ "id": "", "itemId": "", "completedAtMs": ENDED }),
    ] {
        running.started(MAIN, "turn-1", &item);
        assert!(!running.ended("turn-1", &item, now()), "{item}");
        assert!(!running.found(MAIN, &item, now()), "{item}");
    }
    // One that is over does not begin.
    running.started(MAIN, "turn-1", &completed("c3", json!({})));
    running.wrote("", "", "late\n");
    assert_eq!(running.turn_over("", &[]), 0);
    assert_eq!(running.turn_over("turn-1", &[]), 1);
    assert_eq!(running.tasks(), before);
    let odd = json!({ "command": 5, "processId": 5, "startedAtMs": i64::MAX });
    running.started(MAIN, "turn-1", &with(command("c4"), odd));
    let last = running.tasks().last().unwrap();
    assert_eq!((last.title.as_str(), last.started_at), ("", None));
}

#[test]
fn a_command_nobody_heard_of_is_a_task_once_it_is_found() {
    let mut running = Running::default();
    assert!(running.found(MAIN, &listed(LONG, "7106"), now()));
    assert!(running.is_any_running());
    assert_eq!(running.tasks(), [task(LONG, now())]);
    assert_eq!(running.place_of(LONG), Some(&place("", LONG)));
}

#[test]
fn a_known_command_that_is_found_only_learns_its_process() {
    for is_over in [false, true] {
        let mut running = Running::default();
        let item = with(command("c2"), json!({ "processId": null }));
        running.started(MAIN, "turn-1", &item);
        if is_over {
            running.turn_over("turn-1", &[]);
        }
        let before = running.tasks().to_vec();
        assert!(!running.found(MAIN, &listed("c2", "7106"), now()));
        assert_eq!(running.tasks(), before);
        assert_eq!(running.turn_over("turn-1", &[]), 1);
        let place = running.place_of(&row_id("c2", "turn-1"));
        assert_eq!(place, Some(&self::place("turn-1", "c2")));
    }
}

#[test]
fn a_found_command_ends_by_the_turn_it_came_from() {
    for item in ["c2", LONG] {
        let mut running = Running::default();
        assert!(running.found(MAIN, &listed(item, "7106"), now()));
        running.wrote("turn-1", item, "late\n");
        assert_eq!(running.tasks()[0].result, "late\n");
        // That turn is over long since.
        assert_eq!(running.turn_over("turn-1", &[]), 0);
        assert_eq!(states(&running), [TaskState::Running]);
        assert!(running.ended("turn-1", &killed(item), now()));
        assert_eq!(states(&running), [TaskState::Stopped]);
        assert_eq!(running.tasks()[0].result, "ready\nlate\n");
        assert!(!running.is_any_running());
        assert!(!running.ended("turn-1", &killed(item), now()), "told twice");
    }
}

#[test]
fn a_command_listed_twice_is_one() {
    let mut running = Running::default();
    assert!(running.found(MAIN, &listed("c2", "7106"), now()));
    assert!(!running.found(MAIN, &listed("c2", "7106"), at(BEGAN + 90_000)));
    assert_eq!(running.tasks(), [task(&row_id("c2", ""), now())]);
    // Nor does the history make another of it.
    let item = with(command("c2"), json!({ "processId": null }));
    running.started(MAIN, "turn-1", &item);
    assert_eq!(running.turn_over("turn-1", &[]), 0);
    assert_eq!(running.tasks().len(), 1);
}

#[test]
fn found_commands_of_the_same_id_are_told_apart_by_their_processes() {
    let of = |process: &str| completed("c1", json!({ "processId": process }));
    let mut running = Running::default();
    assert!(running.found(MAIN, &listed("c1", "71577"), now()));
    assert!(running.found(MAIN, &listed("c1", "99434"), now()));
    let [one, other] = running.tasks() else {
        panic!("two tasks: {:?}", running.tasks());
    };
    assert!(one.id != other.id);
    assert!(!running.ended("turn-3", &of("13077"), now()));
    assert!(running.ended("turn-2", &of("99434"), now()));
    assert_eq!(states(&running), [TaskState::Running, TaskState::Done]);
    // One of the same id that begins is a third.
    let begun = json!({ "processId": null, "startedAtMs": BEGAN + 60_001 });
    running.started(MAIN, "turn-4", &with(command("c1"), begun));
    assert_eq!(running.turn_over("turn-4", &[]), 1);
    assert_eq!(running.tasks().len(), 3);
}

#[test]
fn a_list_from_before_a_commands_end_does_not_bring_it_back() {
    let end = completed(LONG, json!({}));
    let mut running = going_on(LONG);
    assert!(running.ended("turn-1", &end, now()));
    assert!(!running.found(MAIN, &listed(LONG, "7106"), now()));
    assert_eq!(states(&running), [TaskState::Done]);
    // Nor one of which only the end was heard.
    let mut running = Running::default();
    assert!(!running.ended("turn-1", &end, now()));
    assert!(!running.found(MAIN, &listed(LONG, "7106"), now()));
    assert!(running.tasks().is_empty() && !running.is_any_running());
}

#[test]
fn a_command_that_was_only_missed_takes_the_end_told_later() {
    let mut found = Running::default();
    assert!(found.found(MAIN, &listed("c2", "7106"), now()));
    for (mut running, turn) in [(going_on("c2"), "turn-1"), (found, "")] {
        assert!(running.ended(turn, &missing("c2"), now()));
        assert!(!running.ended(turn, &missing("c2"), now()));
        assert_eq!(states(&running), [TaskState::Stopped]);
        assert_eq!(running.tasks()[0].ended_at, Some(now()));
        let end = completed("c2", json!({}));
        assert!(running.ended("turn-1", &end, now()));
        assert_eq!(states(&running), [TaskState::Done]);
        assert_eq!(running.tasks()[0].ended_at, Some(at(ENDED)));
        assert!(!running.ended("turn-1", &end, now()), "told twice");
    }
}

#[test]
fn a_command_that_was_only_missed_goes_on_once_it_is_found() {
    let mut running = going_on(LONG);
    assert!(running.ended("turn-1", &missing(LONG), now()));
    // The history may have it as running for good.
    running.started(MAIN, "turn-1", &command(LONG));
    assert!(!running.is_any_running());
    assert!(running.found(MAIN, &listed(LONG, "7106"), now()));
    assert_eq!(states(&running), [TaskState::Running]);
    assert!(running.ended("turn-1", &killed(LONG), now()));
    assert_eq!(states(&running), [TaskState::Stopped]);
}
