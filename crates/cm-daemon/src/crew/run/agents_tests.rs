//! A task's subagents with the crew, its engines and the test's runs.

use std::time::Duration;

use cm_proto::{CrewAgentState, CrewTask, Event, TeamJobItem};
use pretty_assertions::assert_eq;
use serde_json::json;

use crate::crew::engine::Output;
use crate::crew::tests::fixture;

fn call(id: &str, name: &str, parent: Option<&str>) -> TeamJobItem {
    TeamJobItem::Tool {
        id: id.into(),
        name: name.into(),
        input: json!({"description": format!("Do {id}"), "pattern": "auth"}),
        parent: parent.map(str::to_owned),
    }
}

fn result(id: &str, is_error: bool) -> TeamJobItem {
    TeamJobItem::ToolResult {
        id: id.into(),
        output: String::new(),
        is_error,
        images: 0,
    }
}

fn counts(view: &CrewTask) -> (u32, u32, u32) {
    view.agents.as_ref().map_or((0, 0, 0), |agents| {
        (agents.running, agents.done, agents.failed)
    })
}

#[tokio::test(start_paused = true)]
async fn a_program_s_subagents_show_on_its_task_and_last_its_runs() {
    let mut fixture = fixture().await;
    let (task, run) = fixture.playing("Codex").await;
    run.say(Output::Items(vec![
        call("a1", "Task", None),
        call("s1", "Grep", Some("a1")),
        call("a2", "Agent", None),
    ]))
    .await;
    let view = fixture
        .until_that(&task, |view| counts(view) == (2, 0, 0))
        .await;
    let first = &view.agents.as_ref().unwrap().items[0];
    assert_eq!((first.title.as_str(), first.steps), ("Do a1", 1));
    assert_eq!(first.now.as_deref(), Some("Grep auth"));

    run.say(Output::Items(vec![result("a1", false), result("a2", true)]))
        .await;
    let view = fixture
        .until_that(&task, |view| counts(view) == (0, 1, 1))
        .await;
    let states: Vec<CrewAgentState> = view
        .agents
        .unwrap()
        .items
        .iter()
        .map(|agent| agent.state)
        .collect();
    assert_eq!(states, [CrewAgentState::Done, CrewAgentState::Failed]);

    // A daemon that starts again does not read its runs' items back.
    run.end(crate::crew::engine::End::Stopped);
    fixture.restart().await;
    assert_eq!(fixture.view(&task).await.agents, None);
}

#[tokio::test(start_paused = true)]
async fn a_busy_burst_is_told_twice_a_second_with_exact_counts_at_its_end() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Codex").await;
    let mut events = fixture.events.subscribe();
    for index in 0..30 {
        let id = format!("a{index:02}");
        run.say(Output::Items(vec![
            call(&id, "Task", None),
            result(&id, false),
        ]))
        .await;
    }
    let view = fixture
        .until_that(&task, |view| counts(view) == (0, 30, 0))
        .await;
    assert_eq!(
        view.agents.unwrap().items.len(),
        cm_proto::MAX_CREW_AGENT_ITEMS
    );
    tokio::time::sleep(Duration::from_secs(1)).await;
    let mut told = 0;
    while let Ok(event) = events.try_recv() {
        if let Event::CrewTask(view) = event
            && view.id == task
            && view.agents.is_some()
        {
            told += 1;
        }
    }
    // Thirty changes come to a few updates: the subagents' own, and others' that carry them.
    assert!((1..=5).contains(&told), "{told} updates for one burst");
    let last = fixture.view(&task).await;
    assert_eq!(counts(&last), (0, 30, 0));
}

#[tokio::test(start_paused = true)]
async fn what_runs_when_its_run_ends_is_stopped_with_it() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Codex").await;
    run.say(Output::Items(vec![call("a1", "Task", None)])).await;
    fixture
        .until_that(&task, |view| counts(view) == (1, 0, 0))
        .await;
    run.end(crate::crew::engine::End::Stopped);
    fixture
        .until_that(&task, |view| counts(view) == (0, 0, 1))
        .await;
}
