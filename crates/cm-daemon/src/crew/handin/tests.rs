//! Hand-ins played through the crew; the project's commands run in `/bin/sh`.
#![cfg(unix)]

use std::sync::Arc;
use std::time::Duration;

use cm_proto::{
    ChangeCrewHandIn, CrewBranchState, CrewClosedHow, CrewHandInCommands, CrewHandInState,
    CrewHandInStep, CrewLanding, CrewLandingState, CrewTask, CrewTaskResult, CrewTaskState,
    TeamActor, UpdateCrewProject,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::command;
use crate::crew::engine::{End, Input};
use crate::crew::git::Confirmed;
use crate::crew::lead_port::CrewForLead;
use crate::crew::tests::{Fixture, fixture};

/// Takes what is handed in, noting what it was given.
pub(super) const TAKES: &str = r#"printf '%s %s %s' "$CM_TASK_ID" "$CM_BRANCH" "$CM_COMMIT" > "$CM_PROJECT_DIR/handed"; echo '{"id":"mq-1"}'"#;
/// Says what the test wrote.
pub(super) const STATUS: &str = r#"/bin/cat "$CM_PROJECT_DIR/status""#;

async fn set_commands(fixture: &Fixture, command: &str, status: Option<&str>) {
    fixture
        .crew
        .update_project(UpdateCrewProject {
            project: fixture.project.clone(),
            hand_in: Some(CrewHandInCommands {
                command: command.to_owned(),
                status: status.map(str::to_owned),
            }),
            ..UpdateCrewProject::default()
        })
        .await
        .unwrap();
}

pub(super) async fn queueing(command: &str, status: Option<&str>) -> Fixture {
    let fixture = fixture().await;
    let _ = fixture.crew.hand_ins.shell.set(command::plain_shell());
    set_commands(&fixture, command, status).await;
    fixture
}

pub(super) fn says(fixture: &Fixture, status: &Value) {
    std::fs::write(fixture.repo.join("status"), status.to_string()).unwrap();
}

/// A task of Front that reported done, and what merging it answered.
pub(super) async fn merged_done(fixture: &Fixture) -> (String, Value) {
    let (task, mut run) = fixture.playing("Front").await;
    fixture
        .member(
            &task,
            "report",
            json!({"outcome": "succeeded", "summary": "x"}),
        )
        .await
        .unwrap();
    run.turn_ended("bye").await;
    fixture.until(&task, CrewTaskState::Done).await;
    let crew = Arc::clone(&fixture.crew);
    let (goal, id) = (fixture.goal.clone(), task.clone());
    let merging = tokio::spawn(async move {
        crew.call_lead_tool(&goal, "merge", json!({"tasks": [id]}))
            .await
    });
    assert!(matches!(run.heard().await, Input::Stop));
    run.end(End::Stopped);
    let answer = merging.await.unwrap().unwrap();
    (task, answer["results"][0].clone())
}

pub(super) async fn merge(fixture: &Fixture, task: &str) -> Value {
    let answer = fixture
        .lead("merge", json!({"tasks": [task]}))
        .await
        .unwrap();
    answer["results"][0].clone()
}

pub(super) async fn until_hand_in(
    fixture: &Fixture,
    task: &str,
    state: CrewHandInState,
) -> CrewTask {
    fixture
        .until_that(task, |view| {
            view.hand_in
                .as_ref()
                .is_some_and(|found| found.state == state)
        })
        .await
}

pub(super) async fn until_news(fixture: &Fixture, words: &str) -> String {
    for _ in 0..2000 {
        let news = fixture.news();
        if news.contains(words) {
            return news;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("no news of {words}: {}", fixture.news());
}

pub(super) async fn step(
    fixture: &Fixture,
    task: &str,
    step: CrewHandInStep,
    by: TeamActor,
) -> Result<CrewTask, String> {
    let change = ChangeCrewHandIn {
        task: task.to_owned(),
        step,
        reason: None,
        commit: None,
    };
    fixture
        .crew
        .change_hand_in(change, by)
        .await
        .map_err(|error| error.message)
}

#[tokio::test]
async fn a_handed_in_task_closes_only_once_the_merge_is_here() {
    let fixture = queueing(TAKES, Some(STATUS)).await;
    let (task, answer) = merged_done(&fixture).await;
    assert_eq!(answer["result"], "handed_in", "{answer}");
    let dependent = fixture
        .start_with("Codex", json!({"depends_on": [task]}))
        .await;
    let view = until_hand_in(&fixture, &task, CrewHandInState::Queued).await;
    assert_eq!(view.state, CrewTaskState::Done);
    assert_eq!(view.result, Some(CrewTaskResult::Unlanded));
    let hand_in = view.hand_in.unwrap();
    assert_eq!(hand_in.id.as_deref(), Some("mq-1"));
    assert!(!hand_in.by_hand);
    let handed = std::fs::read_to_string(fixture.repo.join("handed")).unwrap();
    assert_eq!(handed, format!("{task} cm/{task} {}", "d".repeat(40)));

    // Nothing moves it while it is pending.
    assert_eq!(merge(&fixture, &task).await["result"], "refused");
    for (tool, arguments) in [
        ("close", json!({"task": task, "how": "discarded"})),
        ("send", json!({"task": task, "text": "more"})),
    ] {
        let refused = fixture.lead(tool, arguments).await.unwrap_err();
        assert!(refused.contains("handed in"), "{tool}: {refused}");
    }

    says(
        &fixture,
        &json!({"state": "verifying", "position": 2, "branch": "red"}),
    );
    assert!(fixture.crew.look_at_hand_in(&task).await);
    let branch = fixture.crew.flow(&fixture.goal).await.unwrap().branch;
    assert_eq!(
        branch.map(|branch| branch.state),
        Some(CrewBranchState::Red)
    );
    let hand_in = fixture.view(&task).await.hand_in.unwrap();
    assert_eq!(
        (hand_in.state, hand_in.position),
        (CrewHandInState::Verifying, Some(2))
    );
    assert!(
        !fixture.crew.look_at_hand_in(&task).await,
        "nothing changed"
    );

    // The queue merged it, but the goal's branch cannot take that yet.
    let commit = "e".repeat(40);
    says(&fixture, &json!({"state": "merged", "commit": commit}));
    *fixture.places.trees.confirms.lock().unwrap() = vec![Ok(Confirmed::Conflict {
        into: "main".into(),
        files: vec!["a.rs".into()],
    })];
    assert!(fixture.crew.look_at_hand_in(&task).await);
    let view = fixture.view(&task).await;
    assert_eq!(view.state, CrewTaskState::Done);
    let hand_in = view.hand_in.unwrap();
    assert_eq!(hand_in.state, CrewHandInState::Merged);
    assert!(hand_in.reason.unwrap().contains("conflicts in a.rs"));
    assert!(fixture.engines.is_idle().await, "what depends on it waits");
    until_news(&fixture, "cannot be taken in here yet").await;

    fixture.crew.look_at_hand_in(&task).await;
    let closed = fixture
        .until(&task, CrewTaskState::Closed)
        .await
        .closed
        .unwrap();
    assert_eq!(
        (closed.how, closed.commit.as_deref()),
        (CrewClosedHow::Merged, Some(commit.as_str()))
    );
    assert_eq!(
        closed.landed_at,
        Some(closed.at),
        "the queue's merge is in the work branch"
    );
    let counts = fixture.crew.goal_view(&fixture.goal).unwrap().counts;
    assert_eq!((counts.landed, counts.unlanded), (1, 0));
    let confirmed = fixture.places.trees.confirmed.lock().unwrap().clone();
    assert_eq!(confirmed, vec![(task.clone(), commit.clone()); 2]);
    assert_eq!(fixture.engines.next().await.spec.task, dependent);
    let news = fixture.read_news().await;
    assert!(news.contains("The project's queue merged"), "{news}");
}

#[tokio::test]
async fn a_hand_in_the_command_refuses_is_rejected_and_can_be_made_again() {
    let fixture = queueing("echo 'the queue is full' >&2; exit 3", None).await;
    let (task, answer) = merged_done(&fixture).await;
    assert_eq!(answer["result"], "handed_in", "{answer}");
    let view = until_hand_in(&fixture, &task, CrewHandInState::Rejected).await;
    assert_eq!(view.state, CrewTaskState::Done);
    let reason = view.hand_in.unwrap().reason.unwrap();
    assert!(reason.contains("the queue is full"), "{reason}");
    // The lead hears of it once the task says so.
    let news = until_news(&fixture, "rejected").await;
    assert!(news.contains("the queue is full"), "{news}");

    set_commands(&fixture, "true", None).await;
    assert_eq!(merge(&fixture, &task).await["result"], "handed_in");
    let view = until_hand_in(&fixture, &task, CrewHandInState::Queued).await;
    assert!(view.hand_in.unwrap().by_hand);
}

#[tokio::test]
async fn without_a_status_command_someone_says_how_it_went() {
    let fixture = queueing("true", None).await;
    let (task, _) = merged_done(&fixture).await;
    until_hand_in(&fixture, &task, CrewHandInState::Queued).await;
    let theirs = || -> Vec<String> {
        let waiting = fixture.crew.waiting_beside_inbox(&fixture.project);
        waiting.into_iter().map(|task| task.id).collect()
    };
    assert_eq!(theirs(), [task.as_str()]);

    *fixture.places.trees.confirms.lock().unwrap() = vec![Ok(Confirmed::NotThere {
        into: "main".into(),
    })];
    let merged = CrewHandInStep::MarkMerged;
    let refused = step(&fixture, &task, merged, TeamActor::User)
        .await
        .unwrap_err();
    assert!(refused.contains("main does not have commit"), "{refused}");
    let hand_in = fixture.view(&task).await.hand_in.unwrap();
    assert_eq!(hand_in.state, CrewHandInState::Queued, "as it was");

    let view = step(&fixture, &task, merged, TeamActor::User)
        .await
        .unwrap();
    assert_eq!(view.state, CrewTaskState::Closed);
    assert!(theirs().is_empty());
}

#[tokio::test]
async fn it_can_be_withdrawn_and_what_depends_on_it_need_not_wait() {
    let fixture = queueing("true", Some(STATUS)).await;
    let (task, _) = merged_done(&fixture).await;
    until_hand_in(&fixture, &task, CrewHandInState::Queued).await;
    let dependent = fixture
        .start_with("Codex", json!({"depends_on": [task]}))
        .await;

    let refused = step(
        &fixture,
        &task,
        CrewHandInStep::MarkRejected,
        TeamActor::Lead,
    )
    .await
    .unwrap_err();
    assert!(refused.contains("status command"), "{refused}");

    step(&fixture, &task, CrewHandInStep::DontWait, TeamActor::User)
        .await
        .unwrap();
    assert_eq!(fixture.engines.next().await.spec.task, dependent);

    let view = step(&fixture, &task, CrewHandInStep::Withdraw, TeamActor::User)
        .await
        .unwrap();
    assert_eq!(view.hand_in.unwrap().state, CrewHandInState::Withdrawn);
    until_news(&fixture, "The person withdrew").await;
    assert_eq!(merge(&fixture, &task).await["result"], "handed_in");
}

#[tokio::test]
async fn a_rejection_ends_not_waiting_for_it() {
    let fixture = queueing("true", None).await;
    let (task, _) = merged_done(&fixture).await;
    until_hand_in(&fixture, &task, CrewHandInState::Queued).await;
    for each in [CrewHandInStep::DontWait, CrewHandInStep::MarkRejected] {
        step(&fixture, &task, each, TeamActor::User).await.unwrap();
    }
    assert!(!fixture.view(&task).await.hand_in.unwrap().is_released);
    // Its member reworks it.
    assert_eq!(fixture.engines.next().await.spec.task, task);

    // What comes to depend on it now waits for the rework.
    fixture
        .start_with("Codex", json!({"depends_on": [task]}))
        .await;
    assert!(fixture.engines.is_idle().await);
}

#[tokio::test]
async fn deleting_the_project_ends_what_runs_for_a_hand_in() {
    // It says it runs; `late` appears a second later unless all of it was ended.
    let slow = r#"echo > "$CM_PROJECT_DIR/started"; (/bin/sleep 1; echo > "$CM_PROJECT_DIR/late") & /bin/sleep 30"#;
    for (command, status) in [(slow, None), ("true", Some(slow))] {
        let fixture = queueing(command, status).await;
        let (task, _) = merged_done(&fixture).await;
        if status.is_some() {
            until_hand_in(&fixture, &task, CrewHandInState::Queued).await;
            let (crew, id) = (Arc::clone(&fixture.crew), task.clone());
            tokio::spawn(async move { crew.look_at_hand_in(&id).await });
        }
        for _ in 0..2000 {
            if fixture.repo.join("started").exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(fixture.repo.join("started").exists());

        fixture.crew.delete_project(&fixture.project).await.unwrap();
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert!(!fixture.repo.join("late").exists(), "{status:?}");
    }
}

#[tokio::test]
async fn a_command_cut_off_by_a_restart_leaves_the_hand_in_waiting() {
    let mut fixture = queueing("sleep 5", None).await;
    let (task, _) = merged_done(&fixture).await;
    fixture.restart().await;
    fixture.crew.recover_hand_ins().await;
    let hand_in = fixture.view(&task).await.hand_in.unwrap();
    assert_eq!(hand_in.state, CrewHandInState::Queued);
    let reason = hand_in.reason.unwrap();
    assert!(reason.contains("closed while"), "{reason}");
}

#[tokio::test]
async fn what_a_cut_off_command_left_running_is_ended_at_the_next_start() {
    // A program in a session of its own, which ending the command's group does not reach.
    let command = "(/usr/bin/perl -MPOSIX -e 'POSIX::setsid(); sleep 3; open(F, q(>), q(late))' \
                   >/dev/null 2>&1 & echo > started; sleep 30)";
    let mut fixture = queueing(command, None).await;
    let (task, _) = merged_done(&fixture).await;
    for _ in 0..2000 {
        if fixture.repo.join("started").exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // Long enough to be noted.
    tokio::time::sleep(Duration::from_millis(300)).await;
    fixture.restart().await;
    fixture.crew.recover_hand_ins().await;
    let hand_in = fixture.view(&task).await.hand_in.unwrap();
    assert_eq!(hand_in.state, CrewHandInState::Queued);
    tokio::time::sleep(Duration::from_millis(3500)).await;
    assert!(!fixture.repo.join("late").exists());
}

#[tokio::test]
async fn a_lead_of_a_project_with_its_own_queue_is_not_told_to_land() {
    let fixture = queueing(TAKES, Some(STATUS)).await;
    let brief = fixture.crew.brief(&fixture.goal);
    assert!(brief.contains("its own queue"), "{brief}");
    assert!(!brief.contains("asks before landing"), "{brief}");
    if let Some(goal) = fixture.crew.state().goals.get_mut(&fixture.goal) {
        goal.landing = Some(CrewLanding {
            state: CrewLandingState::Open,
            into: "main".into(),
            ahead: 2,
            commit: None,
            at: None,
            by: None,
            problem: None,
            files: Vec::new(),
            dismissed: None,
        });
    }
    let open = fixture.crew.open_items_text(&fixture.goal).await;
    assert!(!open.contains("not landed"), "{open}");
}
