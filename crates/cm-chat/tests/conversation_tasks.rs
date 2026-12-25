//! Subagents, background tasks and worktrees: the desktop's `chatModel.test.ts`,
//! `chatModel.turns.test.ts` and `tasks/taskModel.test.ts`, through the bridge's events.

mod support;

use cm_chat::conversation::{Fact, Task, TaskKind, TaskState};
use cm_chat_proto::{ItemBody, TaskEnd, ToolState};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::{Harness, assert_matches, event, text, tool_end, tool_start, turn_end, turn_start};

fn agent_start(tool: &str, agent: &str, description: &str, is_background: bool) -> Value {
    event(
        json!({ "kind": "agent_start", "tool": tool, "agent": agent, "description": description,
        "type": "Explore", "isBackground": is_background }),
    )
}

fn agent_end(agent: &str, reason: &str, answer: &str) -> Value {
    event(json!({ "kind": "agent_end", "agent": agent, "reason": reason, "answer": answer }))
}

fn step_start(id: &str, tool: &str, input: Value, agent: &str) -> Value {
    event(json!({ "kind": "tool_start", "id": id, "tool": tool, "input": input, "agent": agent }))
}

fn task_end(task: &str, tool: Option<&str>, status: &str, summary: &str, result: &str) -> Value {
    event(
        json!({ "kind": "task_end", "task": task, "tool": tool, "status": status, "summary": summary, "result": result }),
    )
}

fn tasks(harness: &Harness) -> Vec<Task> {
    harness.conversation.tasks().to_vec()
}

fn results(harness: &Harness) -> Vec<(String, ItemBody)> {
    harness
        .items()
        .into_iter()
        .filter(|item| matches!(item.body, ItemBody::TaskResult { .. }))
        .map(|item| (item.id, item.body))
        .collect()
}

fn background() -> Vec<Value> {
    vec![
        tool_start(
            "b",
            "Bash",
            json!({ "command": "npm run build", "run_in_background": true }),
        ),
        tool_end("b", json!({ "task": { "id": "bash_7", "name": "build" } })),
    ]
}

#[test]
fn lists_a_subagent_and_what_it_called_as_a_task_under_the_call_that_started_it() {
    let mut harness = Harness::started();
    harness.lines(vec![
        tool_start("call", "Agent", json!({})),
        event(json!({ "kind": "agent_start", "tool": "call", "agent": "a1", "description": "Count files", "type": "general-purpose", "isBackground": false })),
        step_start("n1", "Bash", json!({}), "a1"),
        tool_end("n1", json!({ "text": "ok", "agent": "a1" })),
        agent_end("a1", "answer", "Twelve."),
        tool_end("call", json!({ "text": "x" })),
    ]);
    assert_eq!(harness.kinds(), ["tool"]);
    assert_matches(
        &harness.items()[0],
        json!({ "body": { "state": "done", "category": "agent" } }),
    );
    let task = tasks(&harness).remove(0);
    assert_eq!(
        (
            task.id.as_str(),
            task.title.as_str(),
            task.state,
            task.result.as_str()
        ),
        ("call", "Count files", TaskState::Done, "Twelve.")
    );
    assert_eq!(
        task.steps
            .iter()
            .map(|step| (step.id.as_str(), step.state, step.output.as_str()))
            .collect::<Vec<_>>(),
        [("n1", ToolState::Done, "ok")]
    );
}

#[test]
fn gives_each_subagent_what_its_own_requests_ran_on_leaving_the_sessions_own_alone() {
    let mut harness = Harness::started();
    harness.lines(vec![
        event(json!({ "kind": "step", "model": "claude-fable-5-1", "effort": "xhigh" })),
        tool_start("c1", "Agent", json!({})),
        agent_start("c1", "a1", "a1", true),
        tool_start("c2", "Agent", json!({})),
        agent_start("c2", "a2", "a2", true),
        event(json!({ "kind": "agent_step", "agent": "a2", "model": "claude-haiku-5-5", "effort": null })),
        event(json!({ "kind": "agent_step", "agent": "a1", "model": "claude-sonnet-5-5", "effort": "low" })),
        event(json!({ "kind": "agent_step", "agent": "a1", "model": "claude-opus-5-5", "effort": "high" })),
        event(json!({ "kind": "agent_step", "agent": "stranger", "model": "claude-opus-5-5", "effort": "max" })),
    ]);
    let runs: Vec<_> = tasks(&harness)
        .into_iter()
        .map(|task| (task.id, task.model, task.effort))
        .collect();
    let named = |id: &str, model: &str, effort: Option<&str>| {
        (
            id.to_owned(),
            Some(model.to_owned()),
            effort.map(str::to_owned),
        )
    };
    assert_eq!(
        runs,
        [
            named("c1", "claude-opus-5-5", Some("high")),
            named("c2", "claude-haiku-5-5", None)
        ]
    );
    let controls = harness.viewer().controls.expect("controls");
    assert_eq!(
        (controls.model.as_deref(), controls.effort.as_deref()),
        (Some("claude-fable-5-1"), Some("xhigh"))
    );
}

#[test]
fn keeps_a_background_task_going_past_the_end_of_its_turn_and_ends_it_on_its_own_word() {
    let mut harness = Harness::started();
    harness.lines(vec![
        turn_start("t"),
        tool_start(
            "b",
            "Bash",
            json!({ "command": "make", "description": "Build", "run_in_background": true }),
        ),
        tool_end(
            "b",
            json!({ "text": "running", "task": { "id": "shell", "name": "" } }),
        ),
        turn_end("t", "answer"),
    ]);
    let task = tasks(&harness).remove(0);
    assert_eq!(
        (task.state, task.cli_id.as_deref(), task.result.as_str()),
        (TaskState::Running, Some("shell"), "")
    );
    harness.line(task_end(
        "shell",
        Some("b"),
        "failed",
        "Background command \"Build\" failed (exit code 2)",
        "boom",
    ));
    let task = tasks(&harness).remove(0);
    assert_eq!(
        (task.state, task.result.as_str()),
        (TaskState::Failed, "boom")
    );
}

#[test]
fn keeps_what_a_task_wrote_when_a_later_look_finds_nothing_to_read() {
    let mut harness = Harness::started();
    harness.lines(background());
    harness.lines(vec![
        event(json!({ "kind": "task_output", "task": "bash_7", "text": "step 1" })),
        event(json!({ "kind": "task_output", "task": "bash_7", "text": "", "isUnreadable": true })),
    ]);
    assert_eq!(tasks(&harness).remove(0).result, "step 1");
}

#[test]
fn keeps_what_a_task_ended_with_when_a_look_from_before_comes_in_late() {
    let mut harness = Harness::started();
    harness.lines(background());
    harness.lines(vec![
        task_end("bash_7", Some("b"), "failed", "", "step 1\nstep 2: failed"),
        event(json!({ "kind": "task_output", "task": "bash_7", "text": "step 1" })),
    ]);
    assert_eq!(tasks(&harness).remove(0).result, "step 1\nstep 2: failed");
}

#[test]
fn settles_a_subagent_the_turn_was_waiting_for_when_the_turn_ends_without_it() {
    let mut harness = Harness::started();
    harness.lines(vec![
        turn_start("t"),
        tool_start("a", "Agent", json!({})),
        turn_end("t", "aborted"),
    ]);
    assert_eq!(tasks(&harness)[0].state, TaskState::Stopped);
}

#[test]
fn says_how_many_tasks_a_stopped_turn_leaves_running_in_the_background() {
    let notice = |harness: &Harness| {
        let params = harness
            .items()
            .into_iter()
            .find_map(|item| match item.body {
                ItemBody::Notice { code, params } if code == "turn_stopped" => Some(params),
                _ => None,
            });
        params.expect("a notice")
    };
    let mut alone = Harness::started();
    let agent = tool_start("a", "Agent", json!({}));
    alone.lines(vec![
        turn_start("t"),
        agent.clone(),
        turn_end("t", "aborted"),
    ]);
    assert!(notice(&alone).is_empty(), "it went with the turn");
    let mut harness = Harness::started();
    harness.line(turn_start("t"));
    harness.lines(background());
    harness.lines(vec![agent, turn_end("t", "aborted")]);
    assert_eq!(notice(&harness)["tasks"], "1");
}

#[test]
fn moves_a_command_to_the_tasks_when_the_cli_sends_it_to_the_background_midway() {
    let mut harness = Harness::started();
    harness.lines(vec![
        tool_start(
            "b",
            "Bash",
            json!({ "command": "sleep 999", "description": "Wait" }),
        ),
        tool_end(
            "b",
            json!({ "text": "moved", "task": { "id": "shell", "name": "" } }),
        ),
    ]);
    let task = tasks(&harness).remove(0);
    assert_eq!(
        (
            task.id.as_str(),
            task.kind,
            task.title.as_str(),
            task.state,
            task.cli_id.as_deref()
        ),
        (
            "b",
            TaskKind::Shell,
            "Wait",
            TaskState::Running,
            Some("shell")
        )
    );
}

#[test]
fn stops_every_task_when_the_session_goes_away() {
    let mut harness = Harness::started();
    harness.line(tool_start("m", "Monitor", json!({})));
    harness.fact(Fact::BridgeExited);
    assert_eq!(tasks(&harness)[0].state, TaskState::Stopped);
}

#[test]
fn adds_a_row_when_a_background_task_ends_and_updates_it_in_place() {
    let mut harness = Harness::started();
    harness.lines(background());
    harness.lines(vec![
        event(json!({ "kind": "task_end", "task": "bash_7", "tool": null, "status": "completed", "summary": "done (exit code 0)", "result": "" })),
        text("t", "0", "later"),
    ]);
    let row = ItemBody::TaskResult {
        task: "b".to_owned(),
        title: "npm run build".to_owned(),
        state: TaskEnd::Done,
        summary: "done (exit code 0)".to_owned(),
    };
    assert_eq!(results(&harness), [("task-result-b".to_owned(), row)]);
    let place = harness
        .kinds()
        .iter()
        .position(|kind| *kind == "taskResult");
    harness.line(event(json!({ "kind": "task_end", "task": "bash_7", "tool": null, "status": "failed", "summary": "failed (exit code 1)", "result": "" })));
    assert_eq!(results(&harness).len(), 1);
    assert_eq!(
        harness
            .kinds()
            .iter()
            .position(|kind| *kind == "taskResult"),
        place
    );
    assert!(
        matches!(&results(&harness)[0].1, ItemBody::TaskResult { state: TaskEnd::Failed, summary, .. } if summary == "failed (exit code 1)")
    );
}

/// A command on the computer that the CLI moved to the background as `k1`.
fn moved(tool: &str, command: &str) -> Vec<Value> {
    let said = format!(
        "MCP tool \"host/{tool}\" is still running after 120s. It was moved to the background as \
        task k1 and keeps running; you'll receive a notification with the result."
    );
    let name = format!("mcp__host__{tool}");
    vec![
        tool_start("c1", &name, json!({ "command": command })),
        tool_end("c1", json!({ "text": said })),
    ]
}

#[test]
fn a_command_on_the_computer_ends_as_its_answer_says_not_as_the_cli_calls_it() {
    let completed = "MCP task k1 (host/run) completed.";
    for (command, answer, end) in [
        ("cargo build", "exit code 101 · 190.00 s", TaskEnd::Failed),
        ("cargo build", "exit code 0 · 190.00 s", TaskEnd::Done),
        ("cat log | grep x", "exit code 1 · 130.00 s", TaskEnd::Done),
        ("cargo build", "Error: result exceeds", TaskEnd::Unknown),
    ] {
        let mut harness = Harness::started();
        harness.lines(moved("run", command));
        harness.line(task_end("k1", None, "completed", completed, answer));
        let row = ItemBody::TaskResult {
            task: "k1".to_owned(),
            title: command.to_owned(),
            state: end,
            summary: completed.to_owned(),
        };
        assert_eq!(results(&harness), [("task-result-k1".to_owned(), row)]);
    }
}

#[test]
fn a_command_that_only_began_has_no_row_and_its_call_says_so() {
    let completed = "MCP task k1 (host/job_start) completed.";
    let started = "started job j1 (pid 42); read its output with job_read";
    let mut harness = Harness::started();
    harness.lines(moved("job_start", "cargo test"));
    harness.line(task_end("k1", None, "completed", completed, started));
    assert!(results(&harness).is_empty());
    assert!(tasks(&harness).is_empty());
    let output = |harness: &Harness| {
        harness
            .items()
            .into_iter()
            .find_map(|item| match item.body {
                ItemBody::Tool(call) => call.output,
                _ => None,
            })
    };
    assert_eq!(output(&harness).as_deref(), Some(started));
    // It never did: that is an end, and a row.
    let mut refused = Harness::started();
    refused.lines(moved("job_start", "cargo test"));
    refused.line(task_end("k1", None, "failed", "", "two builds are running"));
    assert!(matches!(
        &results(&refused)[..],
        [(_, ItemBody::TaskResult { state: TaskEnd::Failed, title, .. })] if title == "cargo test"
    ));
}

#[test]
fn stops_a_task_at_once_when_a_stop_worked_and_the_clis_word_only_updates_it() {
    let mut harness = Harness::started();
    harness.lines(background());
    harness.line(event(json!({ "kind": "task_stop", "requestId": "s-1", "task": "bash_7", "ok": true, "text": "" })));
    assert_eq!(tasks(&harness)[0].state, TaskState::Stopped);
    assert!(matches!(
        &results(&harness)[0].1,
        ItemBody::TaskResult {
            state: TaskEnd::Stopped,
            ..
        }
    ));
    harness.line(event(json!({ "kind": "task_end", "task": "bash_7", "tool": null, "status": "killed", "summary": "killed", "result": "" })));
    assert!(
        matches!(&results(&harness)[0].1, ItemBody::TaskResult { state: TaskEnd::Stopped, summary, .. } if summary == "killed")
    );
}

#[test]
fn adds_no_row_for_a_refused_stop_or_an_end_only_inferred() {
    let mut refused = Harness::started();
    refused.lines(background());
    refused.line(event(json!({ "kind": "task_stop", "requestId": "s-1", "task": "bash_7", "ok": false, "text": "no" })));
    assert_eq!(tasks(&refused)[0].state, TaskState::Running);
    assert!(results(&refused).is_empty());
    let mut inferred = Harness::started();
    inferred.lines(background());
    inferred.line(event(json!({ "kind": "tasks_inflight", "tasks": [] })));
    assert_eq!(tasks(&inferred)[0].state, TaskState::Done);
    assert!(results(&inferred).is_empty());
}

#[test]
fn adds_a_row_for_a_background_subagents_end_and_never_for_one_the_turn_waited_for() {
    let mut harness = Harness::started();
    harness.lines(vec![
        tool_start(
            "bg",
            "Agent",
            json!({ "description": "scan", "run_in_background": true }),
        ),
        agent_start("bg", "a1", "scan", true),
        tool_start("fg", "Agent", json!({ "description": "inline" })),
        agent_start("fg", "a2", "inline", false),
        agent_end("a2", "answer", ""),
        agent_end("a1", "aborted", ""),
    ]);
    let rows = results(&harness);
    assert_eq!(rows.len(), 1);
    assert!(
        matches!(&rows[0].1, ItemBody::TaskResult { task, title, state: TaskEnd::Stopped, .. } if task == "bg" && title == "scan")
    );
}

#[test]
fn shows_a_subagents_report_from_its_hand_back_not_what_points_to_it() {
    let pointer =
        "This agent’s report was delivered to you as a message from \"x\". Read it there.";
    let mut harness = Harness::started();
    harness.lines(vec![
        tool_start("a", "Agent", json!({ "run_in_background": true })),
        agent_start("a", "x", "Look", true),
        step_start(
            "h",
            "SubagentHandback",
            json!({ "message": "## Found it" }),
            "x",
        ),
        agent_end("x", "answer", ""),
        task_end("x", Some("a"), "completed", "", pointer),
    ]);
    let task = tasks(&harness).remove(0);
    assert_eq!(
        (task.result.as_str(), task.is_handed_back, task.state),
        ("## Found it", true, TaskState::Done)
    );
}

#[test]
fn reads_the_clis_word_on_how_a_task_ended_and_lists_one_nobody_announced() {
    for (status, state) in [
        ("completed", TaskState::Done),
        ("failed", TaskState::Failed),
        ("killed", TaskState::Stopped),
        ("something new", TaskState::Done),
    ] {
        let mut harness = Harness::started();
        harness.line(task_end("shell-1", None, status, "", ""));
        assert_eq!(tasks(&harness)[0].state, state, "{status}");
    }
    let mut harness = Harness::started();
    harness.line(task_end(
        "shell-1",
        None,
        "completed",
        "Agent \"x\" completed",
        "",
    ));
    let task = tasks(&harness).remove(0);
    assert_eq!(
        (
            task.id.as_str(),
            task.kind,
            task.title.as_str(),
            task.started_at
        ),
        ("shell-1", TaskKind::Other, "Agent \"x\" completed", None)
    );
}

#[test]
fn takes_up_what_no_call_announced_from_the_in_flight_list_and_keeps_what_is_listed() {
    let mut harness = Harness::started();
    harness.lines(background());
    let item = |id: &str, kind: &str| json!({ "id": id, "type": kind, "description": "Tail", "command": "", "detail": "" });
    harness.line(event(json!({ "kind": "tasks_inflight", "tasks": [item("bash_7", "shell"), item("new", "shell"), item("m", "MCP task")] })));
    let listed: Vec<_> = tasks(&harness)
        .into_iter()
        .map(|task| (task.id, task.kind, task.state, task.detail))
        .collect();
    assert_eq!(
        listed,
        [
            (
                "b".to_owned(),
                TaskKind::Shell,
                TaskState::Running,
                String::new()
            ),
            (
                "new".to_owned(),
                TaskKind::Shell,
                TaskState::Running,
                String::new()
            ),
            (
                "m".to_owned(),
                TaskKind::Other,
                TaskState::Running,
                "MCP task".to_owned()
            ),
        ]
    );
}

#[test]
fn keeps_what_is_still_running_when_the_conversation_starts_over() {
    let mut harness = Harness::started();
    harness.lines(background());
    harness.lines(vec![
        tool_start("w", "Monitor", json!({})),
        task_end("bash_7", None, "completed", "", ""),
    ]);
    harness.line(event(
        json!({ "kind": "command_output", "name": "clear", "args": "", "text": "" }),
    ));
    harness.line(event(
        json!({ "kind": "turn_start", "turn": "t", "session": support::NEXT_SESSION }),
    ));
    assert_eq!(
        tasks(&harness)
            .into_iter()
            .map(|task| task.id)
            .collect::<Vec<_>>(),
        ["w"]
    );
}

#[test]
fn a_subagent_another_one_starts_is_nested_under_it_and_listed_while_it_runs() {
    let mut harness = Harness::started();
    harness.lines(vec![
        tool_start(
            "c1",
            "Agent",
            json!({ "description": "Plan", "run_in_background": true }),
        ),
        agent_start("c1", "a1", "Plan", true),
        step_start(
            "c2",
            "Agent",
            json!({ "description": "Read the parser" }),
            "a1",
        ),
        event(json!({ "kind": "agent_start", "tool": "c2", "agent": "a2",
            "description": "Read the parser", "type": "Explore", "isBackground": false,
            "parent": "a1" })),
        step_start("s1", "Read", json!({ "file_path": "/src/parse.rs" }), "a2"),
        step_start(
            "b1",
            "Bash",
            json!({ "command": "cargo test", "run_in_background": true }),
            "a1",
        ),
    ]);
    let parents: Vec<(String, Option<String>)> = tasks(&harness)
        .into_iter()
        .map(|task| (task.id, task.parent))
        .collect();
    assert_eq!(
        parents,
        [
            ("c1".to_owned(), None),
            ("c2".to_owned(), Some("a1".to_owned())),
            ("b1".to_owned(), Some("a1".to_owned())),
        ]
    );
    let desktop = harness.conversation.chat_desktop();
    assert_eq!(desktop.tasks[1].parent.as_deref(), Some("a1"));

    let running = harness.conversation.running_tasks();
    assert_eq!(running.len(), 3);
    let nested = &running[1];
    assert_eq!(nested.cli_id.as_deref(), Some("a2"));
    let step = nested.latest_step.as_ref().expect("its latest call");
    assert_eq!(step.tool, "Read");
    assert_eq!(
        step.input
            .as_ref()
            .and_then(|input| input["file_path"].as_str()),
        Some("/src/parse.rs")
    );

    harness.lines(vec![agent_end("a2", "answer", "Found it")]);
    let still: Vec<String> = harness
        .conversation
        .running_tasks()
        .into_iter()
        .map(|task| task.id)
        .collect();
    assert_eq!(still, ["c1", "b1"]);
}
