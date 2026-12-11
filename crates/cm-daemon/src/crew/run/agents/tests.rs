//! What a task's subagents come to, item by item.

use pretty_assertions::assert_eq;
use serde_json::json;

use super::*;

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + second).unwrap()
}

fn call(id: &str, name: &str, input: Value, parent: Option<&str>) -> TeamJobItem {
    TeamJobItem::Tool {
        id: id.into(),
        name: name.into(),
        input,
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

fn counts(agents: &Agents) -> (u32, u32, u32) {
    let view = agents.view().unwrap_or_default();
    (view.running, view.done, view.failed)
}

#[test]
fn a_subagent_runs_with_its_steps_until_its_result() {
    let mut agents = Agents::default();
    assert!(agents.view().is_none());
    let input = json!({"description": "Find the login handlers", "subagent_type": "Explore",
        "model": "haiku"});
    assert!(agents.heard(&[call("a1", "Task", input, None)], at(0)));
    assert!(
        !agents.heard(&[call("b1", "Read", json!({}), None)], at(1)),
        "its own call"
    );
    agents.heard(
        &[
            call("s1", "Grep", json!({"pattern": "auth"}), Some("a1")),
            call(
                "s2",
                "Read",
                json!({"file_path": "/w/src/login.rs"}),
                Some("a1"),
            ),
            TeamJobItem::Text {
                text: "hm".into(),
                group: None,
                parent: Some("a1".into()),
            },
            result("s2", false),
        ],
        at(2),
    );
    let view = agents.view().unwrap();
    assert_eq!((view.running, view.done, view.failed), (1, 0, 0));
    let agent = &view.items[0];
    assert_eq!(agent.title, "Find the login handlers");
    assert_eq!(agent.kind.as_deref(), Some("Explore"));
    assert_eq!(agent.model.as_deref(), Some("haiku"));
    assert_eq!(
        (agent.steps, agent.now.as_deref()),
        (2, Some("Read login.rs"))
    );
    agents.heard(&[result("a1", false)], at(3));
    let view = agents.view().unwrap();
    assert_eq!((view.running, view.done), (0, 1));
    assert_eq!(
        (view.items[0].ended, view.items[0].now.clone()),
        (Some(at(3)), None)
    );
}

#[test]
fn errors_cancels_and_a_run_that_ends_fail_them() {
    let mut agents = Agents::default();
    agents.heard(
        &[
            call("a1", "Agent", json!({"description": "one"}), None),
            call(
                "a2",
                "Task",
                json!({"description": "two", "run_in_background": true}),
                None,
            ),
            call("a3", "Task", json!({}), None),
        ],
        at(0),
    );
    agents.heard(&[result("a1", true)], at(1));
    assert_eq!(counts(&agents), (2, 0, 1));
    assert!(agents.view().unwrap().items[1].is_background);
    assert_eq!(agents.view().unwrap().items[2].title, "Agent");
    assert!(agents.ended(at(2)));
    assert_eq!(counts(&agents), (0, 0, 3));
    assert!(!agents.ended(at(3)));
}

#[test]
fn steps_of_a_call_not_heard_still_show_a_subagent() {
    let mut agents = Agents::default();
    agents.heard(
        &[call(
            "s1",
            "Bash",
            json!({"command": "cargo test"}),
            Some("a9"),
        )],
        at(0),
    );
    let view = agents.view().unwrap();
    assert_eq!((view.running, view.items[0].steps), (1, 1));
    assert_eq!(view.items[0].now.as_deref(), Some("Bash cargo test"));
    // Its nested calls are its steps, not subagents of their own.
    agents.heard(&[call("s2", "Task", json!({}), Some("a9"))], at(1));
    assert_eq!(counts(&agents), (1, 0, 0));
    assert_eq!(agents.view().unwrap().items[0].steps, 2);
}

#[test]
fn the_list_holds_every_running_one_then_the_newest_ended_oldest_first() {
    let mut agents = Agents::default();
    for index in 0..20 {
        let id = format!("a{index:02}");
        agents.heard(&[call(&id, "Task", json!({}), None)], at(index));
        if index % 2 == 0 {
            agents.heard(&[result(&id, false)], at(index));
        }
    }
    let view = agents.view().unwrap();
    assert_eq!((view.running, view.done), (10, 10));
    assert_eq!(view.items.len(), MAX_CREW_AGENT_ITEMS);
    let ids: Vec<&str> = view.items.iter().map(|agent| agent.id.as_str()).collect();
    let running: Vec<&str> = ids
        .iter()
        .copied()
        .filter(|id| {
            view.items
                .iter()
                .any(|agent| agent.id == *id && agent.state == CrewAgentState::Running)
        })
        .collect();
    assert_eq!(running.len(), 10, "every running one");
    assert!(ids.contains(&"a18") && ids.contains(&"a16") && !ids.contains(&"a14"));
    assert!(ids.windows(2).all(|pair| pair[0] < pair[1]), "{ids:?}");
}

#[test]
fn many_ended_ones_are_counted_after_they_are_let_go() {
    let mut agents = Agents::default();
    for index in 0..(MAX_KEPT as i64 + 50) {
        let id = format!("a{index:04}");
        agents.heard(
            &[
                call(&id, "Task", json!({}), None),
                result(&id, index % 5 == 0),
            ],
            at(index),
        );
    }
    let view = agents.view().unwrap();
    assert_eq!(view.done + view.failed, MAX_KEPT as u32 + 50);
    assert_eq!(view.failed, 50);
    assert!(agents.kept.len() <= MAX_KEPT);
}

#[test]
fn an_account_panel_is_taken_as_it_stands() {
    let task = |id: &str, kind, state| DesktopTask {
        id: id.into(),
        kind,
        title: "Review the diff".into(),
        detail: "code-reviewer".into(),
        command: String::new(),
        state,
        is_background: false,
        started_at: Some(at(0)),
        ended_at: None,
        cli_id: None,
        steps: Vec::new(),
        step_count: 3,
        summary: String::new(),
        result: String::new(),
        result_total: None,
        is_handed_back: false,
        model: Some("opus".into()),
        effort: None,
        branch: None,
        parent: None,
        is_stopping: false,
    };
    let panel = [
        task("t1", DesktopTaskKind::Agent, DesktopTaskState::Running),
        task("t2", DesktopTaskKind::Shell, DesktopTaskState::Running),
        task("t3", DesktopTaskKind::Agent, DesktopTaskState::Stopped),
    ];
    let mut agents = Agents::default();
    assert!(agents.said(of_panel(&panel)));
    assert_eq!(counts(&agents), (1, 0, 1));
    let first = &agents.view().unwrap().items[0];
    assert_eq!(
        (first.kind.as_deref(), first.steps),
        (Some("code-reviewer"), 3)
    );
    assert!(!agents.said(of_panel(&panel)), "nothing new");
    // A later panel joins what is known: the one it no longer holds stays.
    let mut done = task("t1", DesktopTaskKind::Agent, DesktopTaskState::Done);
    done.ended_at = Some(at(5));
    assert!(agents.said(of_panel(&[done])));
    assert_eq!(counts(&agents), (0, 1, 1));
}

#[test]
fn updates_come_at_most_twice_a_second_and_the_last_one_always() {
    let mut agents = Agents::default();
    let start = Instant::now();
    assert_eq!(agents.may_tell(start), Ok(()));
    let wait = agents.may_tell(start + Duration::from_millis(100));
    assert_eq!(wait, Err(Some(Duration::from_millis(400))));
    assert_eq!(
        agents.may_tell(start + Duration::from_millis(200)),
        Err(None),
        "one waits"
    );
    assert_eq!(agents.may_tell(start + Duration::from_millis(500)), Ok(()));
}

#[test]
fn the_list_lasts_the_task_until_another_member_or_a_new_conversation() {
    let mut agents = Agents::default();
    assert!(!agents.run_of(Some("mfront")), "nothing to start anew");
    agents.heard(
        &[call("a1", "Task", json!({}), None), result("a1", false)],
        at(0),
    );
    assert!(!agents.run_of(Some("mfront")), "its next run keeps them");
    assert_eq!(counts(&agents), (0, 1, 0));
    assert!(agents.run_of(Some("mback")), "another card");
    assert!(agents.view().is_none());
    agents.heard(&[call("a2", "Task", json!({}), None)], at(1));
    agents.anew();
    assert!(agents.view().is_none(), "handed over");
}

#[test]
fn a_background_one_runs_on_past_its_call_until_it_fails_or_its_run_ends() {
    let mut agents = Agents::default();
    let background = json!({"description": "watch", "run_in_background": true});
    agents.heard(
        &[
            call("a1", "Task", background.clone(), None),
            call("a2", "Task", background, None),
        ],
        at(0),
    );
    assert!(!agents.heard(&[result("a1", false)], at(1)), "its launch");
    assert_eq!(counts(&agents), (2, 0, 0));
    agents.heard(&[result("a2", true)], at(1));
    assert_eq!(counts(&agents), (1, 0, 1), "refused outright");
    agents.ended(at(2));
    assert_eq!(counts(&agents), (0, 0, 2));
}

#[test]
fn only_a_codex_spawn_starts_a_helper() {
    let mut agents = Agents::default();
    agents.heard(
        &[
            call(
                "c1",
                "Agent",
                json!({"description": "x", "tool": "spawnAgent"}),
                None,
            ),
            call(
                "c2",
                "Agent",
                json!({"description": "x", "tool": "sendInput"}),
                None,
            ),
            call(
                "c3",
                "Agent",
                json!({"description": "x", "tool": "wait"}),
                None,
            ),
            call(
                "c4",
                "Agent",
                json!({"description": "x", "tool": null}),
                None,
            ),
        ],
        at(0),
    );
    let ids: Vec<String> = agents
        .view()
        .unwrap()
        .items
        .into_iter()
        .map(|agent| agent.id)
        .collect();
    assert_eq!(ids, ["c1", "c4"]);
}

#[test]
fn a_panel_never_brings_back_one_let_go_of() {
    let mut agents = Agents::default();
    let ended = |id: String| CrewAgent {
        id,
        title: "t".into(),
        kind: None,
        model: None,
        state: CrewAgentState::Done,
        started: at(0),
        ended: Some(at(1)),
        steps: 0,
        now: None,
        is_background: false,
    };
    let panel: Vec<CrewAgent> = (0..MAX_KEPT + 20)
        .map(|at| ended(format!("p{at:04}")))
        .collect();
    agents.said(panel.clone());
    assert_eq!(counts(&agents), (0, MAX_KEPT as u32 + 20, 0));
    assert!(!agents.said(panel), "the same panel again");
    assert_eq!(counts(&agents), (0, MAX_KEPT as u32 + 20, 0));
}

#[test]
fn long_kinds_and_models_are_cut() {
    let long = "x".repeat(500);
    let agent = started("a1", &json!({"subagent_type": long, "model": long}), at(0));
    assert!(agent.kind.unwrap().chars().count() <= MAX_NOW_CHARS);
    assert!(agent.model.unwrap().chars().count() <= MAX_NOW_CHARS);
}

#[test]
fn an_update_held_back_is_made_once_its_time_comes() {
    let mut agents = Agents::default();
    let start = Instant::now();
    assert_eq!(agents.may_tell(start), Ok(()));
    assert!(agents.may_tell(start + Duration::from_millis(100)).is_err());
    // Told meanwhile when its time came anyway, the held one has nothing left to say.
    assert_eq!(agents.may_tell(start + Duration::from_millis(600)), Ok(()));
    assert!(!agents.take_due(start + Duration::from_millis(610)));
    // Held back, it is made when its timer runs, and only once.
    assert!(agents.may_tell(start + Duration::from_millis(700)).is_err());
    assert!(agents.take_due(start + Duration::from_millis(1100)));
    assert!(!agents.take_due(start + Duration::from_millis(1100)));
    assert!(
        agents
            .may_tell(start + Duration::from_millis(1200))
            .is_err()
    );
}
