use cm_proto::{
    CrewClosed, CrewClosedHow, CrewCounts, CrewFlowStep, CrewHandIn, CrewHandInState,
    CrewTaskResult, CrewTaskState, CrewTasksQuery, TeamActor,
};
use jiff::Timestamp;
use pretty_assertions::assert_eq;
use serde_json::json;

use super::result_of;
use crate::crew::board::Task;
use crate::crew::board::record::tests::task;
use crate::crew::engine::End;
use crate::crew::git::Landed;
use crate::crew::tests::{Fixture, fixture};

fn closed(how: CrewClosedHow, landed_at: Option<Timestamp>) -> Task {
    let mut task = task("tclose");
    task.state = CrewTaskState::Closed;
    task.closed = Some(CrewClosed {
        how,
        commit: None,
        by: TeamActor::Lead,
        at: Timestamp::UNIX_EPOCH,
        keeps_worktree: false,
        landed_at,
    });
    task
}

fn handed(state: CrewHandInState) -> CrewHandIn {
    CrewHandIn {
        state,
        id: None,
        position: None,
        reason: None,
        commit: None,
        merged_commit: None,
        by_hand: false,
        is_released: false,
        at: Timestamp::UNIX_EPOCH,
        checked_at: None,
        returned: 0,
    }
}

#[test]
fn a_task_says_what_its_work_came_to() {
    let mut open = task("topen1");
    assert_eq!(result_of(&open), None, "not done yet");
    open.state = CrewTaskState::Done;
    assert_eq!(result_of(&open), Some(CrewTaskResult::Unlanded));
    open.state = CrewTaskState::Stopped;
    open.hand_in = Some(handed(CrewHandInState::Queued));
    assert_eq!(result_of(&open), Some(CrewTaskResult::Unlanded));
    open.hand_in = Some(handed(CrewHandInState::Rejected));
    assert_eq!(result_of(&open), None, "returned: not done");

    let merged = closed(CrewClosedHow::Merged, None);
    assert_eq!(result_of(&merged), Some(CrewTaskResult::Unlanded));
    let landed = closed(CrewClosedHow::Merged, Some(Timestamp::UNIX_EPOCH));
    assert_eq!(result_of(&landed), Some(CrewTaskResult::Landed));
    let mut taken_in = closed(CrewClosedHow::Merged, None);
    taken_in.hand_in = Some(handed(CrewHandInState::Merged));
    assert_eq!(result_of(&taken_in), Some(CrewTaskResult::Landed));
    for how in [
        CrewClosedHow::Accepted,
        CrewClosedHow::Kept,
        CrewClosedHow::Discarded,
    ] {
        assert_eq!(
            result_of(&closed(how, None)),
            Some(CrewTaskResult::Unmerged)
        );
    }
    let mut unknown = closed(CrewClosedHow::Merged, None);
    unknown.closed = None;
    assert_eq!(result_of(&unknown), Some(CrewTaskResult::Unmerged));
}

/// A task of Codex's that is done, its run ended.
async fn done(fixture: &Fixture) -> String {
    let (task, run) = fixture.playing("Codex").await;
    let report = json!({"outcome": "succeeded", "summary": "x"});
    fixture.member(&task, "report", report).await.unwrap();
    run.turn_ended("x").await;
    fixture.until(&task, CrewTaskState::Done).await;
    run.end(End::Stopped);
    task
}

fn counts(fixture: &Fixture) -> CrewCounts {
    fixture.crew.goal_view(&fixture.goal).unwrap().counts
}

/// `(landed, unlanded, unmerged, closed)`.
fn results(fixture: &Fixture) -> (u32, u32, u32, u32) {
    let counts = counts(fixture);
    (
        counts.landed,
        counts.unlanded,
        counts.unmerged,
        counts.closed,
    )
}

async fn listed(fixture: &Fixture, result: CrewTaskResult) -> Vec<String> {
    let page = fixture
        .crew
        .tasks(CrewTasksQuery {
            goal: Some(fixture.goal.clone()),
            result: Some(result),
            ..CrewTasksQuery::default()
        })
        .await
        .unwrap();
    let mut ids: Vec<String> = page.tasks.into_iter().map(|task| task.id).collect();
    ids.sort();
    ids
}

#[tokio::test(start_paused = true)]
async fn closed_work_is_counted_by_whether_it_reached_the_work_branch() {
    let mut fixture = fixture().await;
    let merged = done(&fixture).await;
    let answer = fixture
        .lead("merge", json!({"tasks": [merged]}))
        .await
        .unwrap();
    assert_eq!(answer["results"][0]["result"], "merged", "{answer}");
    fixture.until(&merged, CrewTaskState::Closed).await;
    let dropped = done(&fixture).await;
    fixture
        .lead("close", json!({"task": dropped, "how": "discarded"}))
        .await
        .unwrap();
    let waiting = done(&fixture).await;
    assert_eq!(results(&fixture), (0, 2, 1, 2));
    let view = fixture.view(&merged).await;
    assert_eq!(view.result, Some(CrewTaskResult::Unlanded));
    assert_eq!(view.closed.unwrap().landed_at, None);

    *fixture.places.landed.lock().unwrap() = Some(Landed::Done {
        into: "main".into(),
        commit: "d".repeat(40),
    });
    let landed = fixture.lead("land", json!({})).await.unwrap();
    assert_eq!(landed["landing"]["state"], "landed", "{landed}");
    assert_eq!(results(&fixture), (1, 1, 1, 2));
    let view = fixture.view(&merged).await;
    assert_eq!(view.result, Some(CrewTaskResult::Landed));
    assert!(view.closed.unwrap().landed_at.is_some());
    assert_eq!(
        listed(&fixture, CrewTaskResult::Landed).await,
        [merged.as_str()]
    );
    assert_eq!(
        listed(&fixture, CrewTaskResult::Unlanded).await,
        [waiting.as_str()]
    );
    assert_eq!(
        listed(&fixture, CrewTaskResult::Unmerged).await,
        [dropped.as_str()]
    );

    let flow = fixture.crew.flow(&fixture.goal).await.unwrap();
    assert_eq!((flow.landed_today, flow.queue), (1, 1));
    assert!(flow.queue_since.is_some());
    assert_eq!(flow.branch, None, "only a merge queue says");
    let steps: Vec<CrewFlowStep> = flow.stages.iter().map(|stage| stage.step).collect();
    assert_eq!(
        steps,
        [CrewFlowStep::Lead],
        "the done one is 駕駛員's to look at"
    );

    fixture.restart().await;
    assert_eq!(results(&fixture), (1, 1, 1, 2), "kept");
}

#[tokio::test(start_paused = true)]
async fn what_the_work_branch_already_has_counts_as_landed() {
    let fixture = fixture().await;
    *fixture.places.ahead.lock().unwrap() = Some(0);
    let task = done(&fixture).await;
    fixture
        .lead("merge", json!({"tasks": [task]}))
        .await
        .unwrap();
    fixture.until(&task, CrewTaskState::Closed).await;
    // It closed after the merge looked at the branches.
    assert_eq!(results(&fixture), (0, 1, 0, 1));
    let flow = fixture.crew.flow(&fixture.goal).await.unwrap();
    let steps: Vec<CrewFlowStep> = flow.stages.iter().map(|stage| stage.step).collect();
    assert_eq!(steps, [CrewFlowStep::Land]);
    assert_eq!((flow.queue, flow.stages[0].count), (1, 1));

    fixture.crew.goal_changed(&fixture.goal).await;
    assert_eq!(results(&fixture), (1, 0, 0, 1));
    let view = fixture.view(&task).await;
    assert_eq!(view.result, Some(CrewTaskResult::Landed));
    let flow = fixture.crew.flow(&fixture.goal).await.unwrap();
    assert_eq!((flow.landed_today, flow.queue), (1, 0));
    assert!(flow.stages.is_empty() && flow.queue_since.is_none());
}
