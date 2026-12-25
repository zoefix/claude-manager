//! What the conversation's subagents do, as the tasks of the desktop's panel: heard as it
//! happens, made up for after a lost connection, and one of them stopped by itself.

mod codex_bed;

use cm_chat::codex::CodexStart;
use cm_chat::conversation::PersonMessages;
use cm_chat_proto::ConversationState;
use cm_chat_proto::desktop::{DesktopOutcomeResult, DesktopTask, DesktopTaskState};
use codex_bed::past::{open, over, turn};
use codex_bed::{
    Bed, MAIN, START_MS, SUB, command, config, names_the_subagent, opened, page, words,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const TURN: &str = "turn-0000000000000001";
const ITS: &str = "turn-of-the-subagent";
const THEN: &str = "turn-of-the-subagent-later";
/// The call that starts it: the id of its row, and of its task.
const STARTED: &str = "call_000000000000sub";

fn tasks(bed: &Bed) -> Vec<DesktopTask> {
    bed.conversation.chat_desktop().tasks
}

/// The subagent's task.
fn agent(bed: &Bed) -> DesktopTask {
    let mut found = tasks(bed).into_iter().filter(|task| task.id == STARTED);
    let task = found.next().expect("its task");
    assert!(found.next().is_none(), "one task for it");
    task
}

/// The calls a task shows, by the tool and how each stands.
fn steps(task: &DesktopTask) -> Vec<String> {
    let step = |tool: &str, state| format!("{tool} {state:?}").to_lowercase();
    let steps = task.steps.iter();
    steps.map(|one| step(&one.tool, one.state)).collect()
}

/// The conversation waits for its subagent, which has begun.
fn at_work() -> Bed {
    let mut bed = Bed::open();
    bed.runs("go", TURN);
    bed.whole(MAIN, TURN, &names_the_subagent());
    bed.turn_started(SUB, ITS);
    bed
}

fn says(bed: &mut Bed, item: &str, piece: &str) {
    bed.note(
        "item/agentMessage/delta",
        json!({ "threadId": SUB, "turnId": ITS, "itemId": item, "delta": piece }),
    );
}

/// The call of an older model that starts one.
fn spawns(status: &str, receivers: Value) -> Value {
    json!({
        "type": "collabAgentToolCall",
        "id": STARTED,
        "tool": "spawnAgent",
        "status": status,
        "senderThreadId": MAIN,
        "receiverThreadIds": receivers,
        "prompt": "Count the files\nin every folder",
        "model": "gpt-5.6-luna",
        "reasoningEffort": "medium",
        "agentsStates": {},
    })
}

#[test]
fn a_subagent_is_a_task_from_its_start_to_its_answer() {
    let mut bed = Bed::open();
    bed.runs("go", TURN);
    let mut starts = names_the_subagent();
    starts["model"] = json!("gpt-6.2-sol");
    starts["reasoningEffort"] = json!("low");
    bed.whole(MAIN, TURN, &starts);
    let task = agent(&bed);
    assert_eq!(
        (task.title.as_str(), task.state),
        ("counter", DesktopTaskState::Running)
    );
    assert_eq!((task.is_background, task.parent), (true, None));
    assert_eq!(task.cli_id.as_deref(), Some(SUB));
    let runs_on = (task.model.as_deref(), task.effort.as_deref());
    assert_eq!(runs_on, (Some("gpt-6.2-sol"), Some("low")));
    assert_eq!(bed.kinds(), ["user go", "agent done"]);
    assert_eq!(bed.items()[1].id, STARTED, "the row opens the task");

    bed.turn_started(SUB, ITS);
    let before = bed.conversation.desktop_revision();
    bed.begins(SUB, ITS, command("c1", "inProgress"));
    assert!(bed.conversation.desktop_revision() > before);
    assert_eq!(steps(&agent(&bed)), ["bash running"]);
    let listed = bed.conversation.running_tasks();
    let step = listed[0].latest_step.as_ref().expect("a step");
    assert_eq!((listed.len(), step.tool.as_str()), (1, "Bash"));

    bed.ends(SUB, ITS, command("c1", "completed"));
    bed.whole(SUB, ITS, &words("msg_0000000000000001", "Let me see."));
    bed.begins(SUB, ITS, words("msg_0000000000000002", ""));
    says(&mut bed, "msg_0000000000000002", "There are ");
    bed.ends(
        SUB,
        ITS,
        words("msg_0000000000000002", "There are three files"),
    );
    assert_eq!(agent(&bed).result, "", "that may not be its last word");
    bed.turn_ended(SUB, ITS, "completed");
    let task = agent(&bed);
    assert_eq!(task.state, DesktopTaskState::Done);
    assert_eq!(task.result, "There are three files");
    assert_eq!(steps(&task), ["bash done"]);
    assert_eq!(task.step_count, 1);
    assert!(task.ended_at > task.started_at);
    assert!(bed.conversation.running_tasks().is_empty());
    assert_eq!(bed.kinds(), ["user go", "agent done"], "it is not drawn");
}

#[test]
fn one_an_older_model_starts_is_named_as_the_call_ends() {
    let mut bed = Bed::open();
    bed.runs("go", TURN);
    bed.begins(MAIN, TURN, spawns("inProgress", json!([])));
    let task = agent(&bed);
    let known = (task.title.as_str(), task.state, task.cli_id.as_deref());
    assert_eq!(known, ("Count the files", DesktopTaskState::Running, None));
    bed.ends(MAIN, TURN, spawns("completed", json!([SUB])));
    let task = agent(&bed);
    assert_eq!(task.cli_id.as_deref(), Some(SUB));
    assert_eq!(task.model.as_deref(), Some("gpt-5.6-luna"));
    bed.turn_started(SUB, ITS);
    bed.whole(SUB, ITS, &command("c1", "completed"));
    bed.whole(SUB, ITS, &words("msg_0000000000000001", "Three"));
    bed.turn_ended(SUB, ITS, "completed");
    let task = agent(&bed);
    assert_eq!(
        (task.state, task.result.as_str()),
        (DesktopTaskState::Done, "Three")
    );
    assert_eq!(steps(&task), ["bash done"]);
}

#[test]
fn one_heard_to_begin_before_it_is_named_loses_nothing() {
    let mut bed = Bed::open();
    bed.runs("go", TURN);
    bed.begins(MAIN, TURN, spawns("inProgress", json!([])));
    bed.turn_started(SUB, ITS);
    bed.ends(MAIN, TURN, spawns("completed", json!([SUB])));
    assert_eq!(agent(&bed).state, DesktopTaskState::Running);
    bed.begins(SUB, ITS, command("c1", "inProgress"));
    assert_eq!(steps(&agent(&bed)), ["bash running"]);
    bed.ends(SUB, ITS, command("c1", "completed"));
    bed.whole(SUB, ITS, &words("msg_0000000000000001", "Three"));
    bed.turn_ended(SUB, ITS, "completed");
    let task = agent(&bed);
    assert_eq!(
        (task.state, task.result.as_str()),
        (DesktopTaskState::Done, "Three")
    );
    assert_eq!(steps(&task), ["bash done"]);
}

#[test]
fn one_that_does_not_start_says_why() {
    let mut bed = Bed::open();
    bed.runs("go", TURN);
    bed.begins(MAIN, TURN, spawns("inProgress", json!([])));
    let mut refused = spawns("failed", json!([]));
    refused["agentsStates"] = json!({ "x": { "status": "errored", "message": "too many" } });
    bed.ends(MAIN, TURN, refused);
    let task = agent(&bed);
    assert_eq!(
        (task.state, task.summary.as_str()),
        (DesktopTaskState::Failed, "too many")
    );
    assert!(bed.conversation.running_tasks().is_empty());
}

#[test]
fn one_that_was_about_to_start_as_the_turn_was_stopped_never_did() {
    let mut bed = Bed::open();
    bed.runs("go", TURN);
    bed.begins(MAIN, TURN, spawns("inProgress", json!([])));
    bed.stop();
    bed.answer("turn/interrupt", json!({}));
    bed.turn_ended(MAIN, TURN, "interrupted");
    assert_eq!(agent(&bed).state, DesktopTaskState::Stopped);
}

/// Of an answer that is cut short the server tells nothing but its pieces.
#[test]
fn one_that_is_interrupted_leaves_what_it_had_said() {
    let mut bed = at_work();
    let search = json!({ "type": "webSearch", "id": "ws_0000000000000001", "query": "" });
    bed.begins(SUB, ITS, search);
    bed.begins(SUB, ITS, words("msg_0000000000000001", ""));
    says(&mut bed, "msg_0000000000000001", "There are ");
    says(&mut bed, "msg_0000000000000001", "thr");
    bed.turn_ended(SUB, ITS, "interrupted");
    let task = agent(&bed);
    assert_eq!(
        (task.state, task.result.as_str()),
        (DesktopTaskState::Stopped, "There are thr")
    );
    assert_eq!(steps(&task), ["websearch stopped"]);
}

#[test]
fn one_that_fails_says_what_went_wrong() {
    let mut bed = at_work();
    let failed = json!({
        "id": ITS,
        "status": "failed",
        "items": [],
        "error": { "message": "The model is overloaded" },
        "completedAt": bed.now / 1000,
    });
    bed.note("turn/completed", json!({ "threadId": SUB, "turn": failed }));
    let task = agent(&bed);
    assert_eq!(
        (task.state, task.summary.as_str()),
        (DesktopTaskState::Failed, "The model is overloaded")
    );
}

#[test]
fn one_that_is_given_more_to_do_goes_on_as_the_same_task() {
    let mut bed = at_work();
    bed.whole(SUB, ITS, &command("c1", "completed"));
    bed.whole(SUB, ITS, &words("msg_0000000000000001", "Three files"));
    bed.turn_ended(SUB, ITS, "completed");
    bed.turn_started(SUB, THEN);
    let task = agent(&bed);
    assert_eq!(
        (task.state, task.ended_at),
        (DesktopTaskState::Running, None)
    );
    // The model counts its calls anew in every turn.
    bed.whole(SUB, THEN, &command("c1", "failed"));
    bed.whole(SUB, THEN, &words("msg_0000000000000002", "One folder"));
    bed.turn_ended(SUB, THEN, "completed");
    let task = agent(&bed);
    assert_eq!(
        (task.state, task.result.as_str()),
        (DesktopTaskState::Done, "One folder")
    );
    assert_eq!(steps(&task), ["bash done", "bash error"]);
}

#[test]
fn a_subagents_own_are_under_it_and_so_are_the_commands_it_leaves() {
    let helper = "01a00000-0000-7000-8000-0000000000cc";
    let mut bed = at_work();
    let mut starts = names_the_subagent();
    starts["id"] = json!("call_000000000000two");
    starts["agentThreadId"] = json!(helper);
    starts["agentPath"] = json!("/root/counter/helper");
    bed.whole(SUB, ITS, &starts);
    bed.turn_started(helper, "turn-of-the-helper");
    bed.whole(helper, "turn-of-the-helper", &command("c1", "completed"));
    bed.begins(SUB, ITS, command("c2", "inProgress"));
    bed.turn_ended(SUB, ITS, "completed");
    let listed = tasks(&bed);
    let of = |task: &DesktopTask| {
        let (title, parent) = (task.title.clone(), task.parent.clone());
        (title, parent, steps(task))
    };
    let under = Some(SUB.to_owned());
    let expected = [
        ("counter", None, vec!["agent done", "bash done"]),
        ("helper", under.clone(), vec!["bash done"]),
        ("run c2", under, vec![]),
    ];
    let expected = expected.map(|(title, parent, steps)| {
        let steps: Vec<String> = steps.into_iter().map(str::to_owned).collect();
        (title.to_owned(), parent, steps)
    });
    assert_eq!(listed.iter().map(of).collect::<Vec<_>>(), expected);
    bed.ends(SUB, ITS, command("c2", "failed"));
    assert_eq!(steps(&agent(&bed)), ["agent done", "bash error"]);
}

/// Over a new connection, where the server lists the subagent as `status` with `turns`.
fn comes_back(bed: &mut Bed, status: &str, turns: Value) {
    bed.connect();
    let starts = json!([over(names_the_subagent())]);
    let running = turn(TURN, "inProgress", None, starts);
    bed.answer(
        "thread/resume",
        opened(MAIN, "active", Some(json!([running]))),
    );
    bed.answer("thread/backgroundTerminals/list", page(json!([])));
    let listed = json!({
        "id": SUB,
        "status": { "type": status },
        "agentNickname": "Curie",
    });
    bed.answer("thread/list", page(json!([listed])));
    let asked = bed.answer("thread/resume", opened(SUB, status, Some(turns)));
    assert_eq!(asked["threadId"], SUB);
}

#[test]
fn what_one_did_while_nobody_listened_is_made_up_for() {
    let mut bed = at_work();
    bed.begins(SUB, ITS, command("c1", "inProgress"));
    let items = json!([
        over(command("c1", "completed")),
        open(command("c2", "inProgress")),
    ]);
    comes_back(
        &mut bed,
        "active",
        json!([turn(ITS, "inProgress", None, items)]),
    );
    let task = agent(&bed);
    assert_eq!(task.state, DesktopTaskState::Running);
    assert_eq!(steps(&task), ["bash done", "bash running"]);
    bed.ends(SUB, ITS, command("c2", "completed"));
    assert_eq!(steps(&agent(&bed)), ["bash done", "bash done"]);
}

#[test]
fn one_that_ended_while_nobody_listened_has_its_answer() {
    let ended = START_MS / 1000 + 5;
    let answered = |id: &str, text: &str| {
        let items = json!([over(command("c1", "completed")), over(words("m1", text))]);
        turn(id, "completed", Some(ended), items)
    };
    for (title, turns) in [
        ("the turn it was in", json!([answered(ITS, "Three")])),
        ("a turn after that", json!([answered(THEN, "Three")])),
    ] {
        let mut bed = at_work();
        bed.now += 60_000;
        comes_back(&mut bed, "idle", turns);
        let task = agent(&bed);
        assert_eq!(
            (task.state, task.result.as_str()),
            (DesktopTaskState::Done, "Three"),
            "{title}"
        );
        let at = task.ended_at.map(|at| at.as_second());
        assert_eq!(at, Some(ended), "{title}: as the server tells it");
        assert_eq!(steps(&task), ["bash done"], "{title}");
        assert!(bed.conversation.running_tasks().is_empty(), "{title}");
    }
}

#[test]
fn one_the_server_no_longer_has_runs_no_more() {
    let mut bed = at_work();
    let starts = json!([over(names_the_subagent())]);
    bed.connect();
    bed.answer(
        "thread/resume",
        opened(
            MAIN,
            "active",
            Some(json!([turn(TURN, "inProgress", None, starts)])),
        ),
    );
    bed.answer("thread/backgroundTerminals/list", page(json!([])));
    bed.answer("thread/list", page(json!([])));
    assert_eq!(agent(&bed).state, DesktopTaskState::Stopped);
}

/// As after the app was started anew.
#[test]
fn one_that_runs_as_the_conversation_is_taken_up_is_the_task_of_its_row() {
    let thread = MAIN.to_owned();
    let start = CodexStart::Resume { thread };
    let mut bed = Bed::with(config(start, PersonMessages::AfterTurn));
    let items = json!([over(command("c1", "completed"))]);
    comes_back(
        &mut bed,
        "active",
        json!([turn(ITS, "inProgress", None, items)]),
    );
    let task = agent(&bed);
    assert_eq!(
        (task.title.as_str(), task.state),
        ("counter", DesktopTaskState::Running)
    );
    assert_eq!(steps(&task), ["bash done"]);
    assert_eq!(tasks(&bed).len(), 1);
    bed.whole(SUB, ITS, &words("msg_0000000000000001", "Three"));
    bed.turn_ended(SUB, ITS, "completed");
    assert_eq!(agent(&bed).result, "Three");
}

/// What it did is on its own, for whoever opens it.
#[test]
fn one_that_was_over_before_is_no_task() {
    let thread = MAIN.to_owned();
    let start = CodexStart::Resume { thread };
    let mut bed = Bed::with(config(start, PersonMessages::AfterTurn));
    let items = json!([over(words("m1", "Three"))]);
    let turns = json!([turn(ITS, "completed", Some(START_MS / 1000 - 30), items)]);
    comes_back(&mut bed, "idle", turns);
    assert!(tasks(&bed).is_empty());
}

#[test]
fn the_end_of_the_conversation_settles_them() {
    let mut bed = at_work();
    bed.fact(cm_chat::codex::CodexFact::RelayExited);
    assert_eq!(agent(&bed).state, DesktopTaskState::Stopped);
}

fn stops(bed: &mut Bed) -> String {
    bed.press(json!({ "kind": "stopTask", "task": STARTED }))
}

fn done() -> Option<(DesktopOutcomeResult, String)> {
    Some((DesktopOutcomeResult::Done, String::new()))
}

fn failed(why: &str) -> Option<(DesktopOutcomeResult, String)> {
    Some((DesktopOutcomeResult::Failed, why.to_owned()))
}

#[test]
fn one_is_stopped_and_everything_else_goes_on() {
    let mut bed = at_work();
    bed.begins(MAIN, TURN, command("a", "inProgress"));
    bed.begins(SUB, ITS, command("c1", "inProgress"));
    let key = stops(&mut bed);
    assert_eq!(bed.outcome(&key), None);
    assert!(agent(&bed).is_stopping);
    let again = stops(&mut bed);
    let asked = bed.answer("turn/interrupt", json!({}));
    assert_eq!(asked, json!({ "threadId": SUB, "turnId": ITS }));
    assert!(!bed.is_asked("turn/interrupt"), "nothing else is stopped");

    bed.turn_ended(SUB, ITS, "interrupted");
    assert_eq!((bed.outcome(&key), bed.outcome(&again)), (done(), done()));
    let task = agent(&bed);
    assert_eq!(
        (task.state, task.is_stopping),
        (DesktopTaskState::Stopped, false)
    );
    assert_eq!(steps(&task), ["bash stopped"]);
    let running = json!([
        { "itemId": "a", "processId": "p-a", "command": "run a" },
        { "itemId": "c1", "processId": "p-c1", "command": "run c1" },
    ]);
    let asked = bed.answer("thread/backgroundTerminals/list", page(running));
    assert_eq!(asked["threadId"], SUB);
    let asked = bed.answer(
        "thread/backgroundTerminals/terminate",
        json!({ "terminated": true }),
    );
    assert_eq!(asked, json!({ "threadId": SUB, "processId": "p-c1" }));
    assert_eq!(bed.other_lines(), [json!({ "type": "tidy" })]);
    assert!(bed.has_nothing_to_send());
    assert_eq!(bed.state(), ConversationState::Replying);
}

#[test]
fn stopping_one_holds_up_nothing_the_person_says() {
    let mut bed = at_work();
    bed.turn_ended(MAIN, TURN, "completed");
    stops(&mut bed);
    assert_eq!(bed.state(), ConversationState::Idle);
    bed.send("something else");
    let (_, asked) = bed.asked("turn/start");
    assert_eq!(asked["input"][0]["text"], "something else");
}

#[test]
fn one_the_server_does_not_stop_goes_on_and_says_why() {
    let mut bed = at_work();
    let key = stops(&mut bed);
    bed.refuse("turn/interrupt", "it is busy");
    assert_eq!(bed.outcome(&key), failed("it is busy"));
    let task = agent(&bed);
    assert_eq!(
        (task.state, task.is_stopping),
        (DesktopTaskState::Running, false)
    );

    let key = stops(&mut bed);
    for _ in 0..2 {
        assert_eq!(bed.answer("turn/interrupt", json!({}))["threadId"], SUB);
        assert_eq!(bed.outcome(&key), None);
        bed.wait(10_000);
    }
    assert_eq!(bed.outcome(&key), failed(""));
    assert!(!agent(&bed).is_stopping);
    assert_eq!(bed.state(), ConversationState::Replying);
}

#[test]
fn one_that_has_yet_to_begin_is_stopped_as_it_does() {
    let mut bed = Bed::open();
    bed.runs("go", TURN);
    bed.whole(MAIN, TURN, &names_the_subagent());
    let key = stops(&mut bed);
    let asked = bed.answer("turn/interrupt", json!({}));
    assert_eq!(asked, json!({ "threadId": SUB, "turnId": "" }));
    bed.turn_started(SUB, ITS);
    assert_eq!(bed.answer("turn/interrupt", json!({}))["turnId"], ITS);
    bed.turn_ended(SUB, ITS, "interrupted");
    assert_eq!(bed.outcome(&key), done());

    let mut bed = Bed::open();
    bed.runs("go", TURN);
    bed.whole(MAIN, TURN, &names_the_subagent());
    let key = stops(&mut bed);
    bed.answer("turn/interrupt", json!({}));
    bed.wait(10_000);
    assert_eq!(bed.outcome(&key), done(), "it never did");
    assert_eq!(agent(&bed).state, DesktopTaskState::Stopped);
}

#[test]
fn the_stop_of_everything_takes_that_of_one_along() {
    let mut bed = at_work();
    let key = stops(&mut bed);
    bed.answer("turn/interrupt", json!({}));
    bed.stop();
    let mut asked = vec![
        bed.answer("turn/interrupt", json!({}))["threadId"].clone(),
        bed.answer("turn/interrupt", json!({}))["threadId"].clone(),
    ];
    asked.sort_by_key(Value::to_string);
    assert_eq!(asked, [MAIN, SUB]);
    bed.send("and then this");
    bed.turn_ended(MAIN, TURN, "interrupted");
    assert!(!bed.is_asked("turn/start"), "it is not all stopped yet");
    bed.turn_ended(SUB, ITS, "interrupted");
    assert_eq!(bed.outcome(&key), done());
    assert_eq!(agent(&bed).state, DesktopTaskState::Stopped);
    assert!(bed.is_asked("turn/start"));
}

#[test]
fn a_lost_connection_leaves_a_stop_of_one_undone() {
    let mut bed = at_work();
    let key = stops(&mut bed);
    bed.connect();
    assert_eq!(bed.outcome(&key), failed(""));
    assert!(!agent(&bed).is_stopping);
}
