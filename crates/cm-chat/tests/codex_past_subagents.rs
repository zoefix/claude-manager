//! What a subagent did, read back from its own conversation by whoever opens it on an old page.

mod codex_official;

use cm_chat::codex::past::Past;
use cm_chat_proto::desktop::{DesktopTask, DesktopTaskState};
use codex_official::reading::page;
use codex_official::turns::{answered, open, ran, said, turn, worked};
use codex_official::{Server, THREAD};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const SUB: &str = "01a00000-0000-7000-8000-00000000000b";

/// The conversation and its subagent, each with a history of its own.
struct Servers {
    main: Server,
    sub: Server,
}

impl Servers {
    /// `starts` is the item of the conversation's first turn that starts the subagent.
    fn new(starts: &Value, turns: Vec<Value>) -> Self {
        let began = turn(0, &[said(0, 0, "go"), starts.clone(), answered(0, 2, "ok")]);
        let later = (1..40).map(|number| worked(number, 1));
        Self {
            main: Server::new([began].into_iter().chain(later).collect()),
            sub: Server::new(turns),
        }
    }

    fn answer(&mut self, method: &str, mut params: Value) -> Result<Value, String> {
        if params["threadId"] == SUB {
            params["threadId"] = json!(THREAD);
            return self.sub.answer(method, params);
        }
        self.main.answer(method, params)
    }

    fn read(&mut self, past: &mut Past, item: &str) -> Option<DesktopTask> {
        let read = past.subagent(item, &mut |method, params| self.answer(method, params));
        read.expect("an answer")
    }
}

/// A newer model's: it names the subagent's conversation, and has nothing of what it was told.
fn starts() -> Value {
    json!({
        "type": "subAgentActivity",
        "id": "call_s1",
        "kind": "started",
        "agentThreadId": SUB,
        "agentPath": "/root/counter",
        "model": "gpt-6.2-sol",
        "reasoningEffort": "low",
        "startedAtMs": 1_798_021_710_100_i64,
        "completedAtMs": 1_798_021_710_100_i64,
    })
}

/// Its row's id, as [`starts`] has it in the first turn.
fn row() -> String {
    format!("call_s1@{}", codex_official::turns::id(0))
}

fn steps(task: &DesktopTask) -> Vec<String> {
    let steps = task.steps.iter();
    steps
        .map(|step| format!("{} {:?}", step.tool, step.state).to_lowercase())
        .collect()
}

#[test]
fn it_reads_as_the_panel_showed_it() {
    let first = turn(1, &[ran(1, 0, "3\n"), answered(1, 1, "Three files")]);
    let second = turn(2, &[ran(2, 0, "1\n"), answered(2, 1, "One folder")]);
    let mut servers = Servers::new(&starts(), vec![first, second]);
    let task = servers.read(&mut Past::new(THREAD), &row());
    let task = task.expect("a subagent");
    assert_eq!((task.id, task.title), (row(), "counter".to_owned()));
    assert_eq!(task.cli_id.as_deref(), Some(SUB));
    assert_eq!(
        (task.state, task.result.as_str()),
        (DesktopTaskState::Done, "One folder")
    );
    let runs_on = (task.model.as_deref(), task.effort.as_deref());
    assert_eq!(runs_on, (Some("gpt-6.2-sol"), Some("low")));
    let steps: Vec<&str> = task.steps.iter().map(|step| step.output.as_str()).collect();
    assert_eq!(steps, ["3\n", "1\n"], "the oldest first");
    assert!(task.ended_at > task.started_at);
    assert_eq!(servers.sub.count("thread/resume"), 0, "nobody opens it");
}

#[test]
fn an_older_models_is_told_apart_by_the_call_that_started_it() {
    let spawns = json!({
        "type": "collabAgentToolCall",
        "id": "call_s1",
        "tool": "spawnAgent",
        "status": "completed",
        "receiverThreadIds": [SUB],
        "prompt": "Count the files",
        "model": "gpt-5.6-luna",
        "reasoningEffort": "medium",
        "agentsStates": { SUB: { "status": "pendingInit", "message": null } },
        "startedAtMs": 1_798_021_710_100_i64,
        "completedAtMs": 1_798_021_710_112_i64,
    });
    let turns = vec![turn(
        1,
        &[said(1, 0, "Count the files"), answered(1, 1, "Three")],
    )];
    let mut servers = Servers::new(&spawns, turns);
    let task = servers.read(&mut Past::new(THREAD), &row());
    let task = task.expect("a subagent");
    assert_eq!(task.title, "Count the files");
    assert_eq!((steps(&task), task.result.as_str()), (vec![], "Three"));
}

#[test]
fn one_that_was_cut_short_ran_no_longer_than_that() {
    let cut_short = {
        let mut turn = turn(1, &[]);
        turn["status"] = json!("interrupted");
        turn
    };
    for (turns, state) in [
        (vec![cut_short], DesktopTaskState::Stopped),
        // The server has nothing of it any more.
        (vec![], DesktopTaskState::Done),
        (vec![open(1, &[ran(1, 0, "")])], DesktopTaskState::Running),
    ] {
        let title = format!("{state:?}");
        let mut servers = Servers::new(&starts(), turns);
        let task = servers.read(&mut Past::new(THREAD), &row());
        let task = task.expect("a subagent");
        assert_eq!((task.state, task.result.as_str()), (state, ""), "{title}");
    }
}

/// As one whose files were brought from another computer.
#[test]
fn one_the_server_has_no_index_of_is_opened_for_a_moment() {
    let turns = vec![turn(1, &[answered(1, 0, "Three")])];
    let mut servers = Servers::new(&starts(), turns);
    servers.sub.is_unknown = true;
    let task = servers.read(&mut Past::new(THREAD), &row());
    assert_eq!(task.expect("a subagent").result, "Three");
    assert_eq!(servers.sub.count("thread/resume"), 1);
    assert_eq!(servers.sub.count("thread/unsubscribe"), 1);
}

/// Its turn is known by whoever read the page it is on, and looked for by anybody else.
#[test]
fn an_id_that_does_not_name_its_turn_is_found_all_the_same() {
    let mut long = starts();
    long["id"] = json!("call_0000000000000s1");
    let turns = vec![turn(1, &[answered(1, 0, "Three")])];
    for has_read in [true, false] {
        let mut servers = Servers::new(&long, turns.clone());
        let mut past = Past::new(THREAD);
        if has_read {
            let mut place: Option<String> = None;
            loop {
                place = page(&mut past, &mut servers.main, place.as_deref(), Some(20)).earlier;
                if place.is_none() {
                    break;
                }
            }
            servers.main.asked.clear();
        }
        let task = servers.read(&mut past, "call_0000000000000s1");
        assert_eq!(task.expect("a subagent").result, "Three");
        let looked = servers.main.count("thread/turns/list");
        assert_eq!(looked == 0, has_read, "{looked} pages looked through");
    }
}

#[test]
fn what_started_none_has_nothing_to_open() {
    let mut waits = starts();
    waits["kind"] = json!("completed");
    let turns = vec![turn(1, &[answered(1, 0, "Three")])];
    let mut servers = Servers::new(&waits, turns);
    let mut past = Past::new(THREAD);
    assert_eq!(servers.read(&mut past, &row()), None);
    assert_eq!(servers.read(&mut past, "call_of_nobody_at_all"), None);
    assert!(servers.sub.asked.is_empty());
    let mut kept = Past::kept(THREAD, Vec::new(), false);
    assert_eq!(servers.read(&mut kept, &row()), None);
}
