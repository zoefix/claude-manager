//! A goal that starts from a local branch the person or its pilot chose.

use cm_proto::{ApiError, CrewBranchesQuery, CrewGoal, StartCrewGoal, UpdateCrewGoal};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::{Fixture, fixture};

async fn starting_from(fixture: &Fixture, base: &str) -> Result<CrewGoal, ApiError> {
    let start = StartCrewGoal {
        project: fixture.project.clone(),
        text: "Hotfix the sign-in".into(),
        images: Vec::new(),
        folder: None,
        lead: None,
        base: Some(base.into()),
    };
    fixture.crew.start_goal(start).await
}

async fn moved_to(fixture: &Fixture, base: &str) -> Result<CrewGoal, ApiError> {
    let update = UpdateCrewGoal {
        goal: fixture.goal.clone(),
        title: None,
        is_archived: None,
        base: Some(base.into()),
    };
    fixture.crew.update_goal(update).await
}

fn with_branches(fixture: &Fixture, branches: &[&str]) {
    let mut listed = fixture.places.branches.lock().unwrap();
    listed.extend(branches.iter().map(|branch| (*branch).to_owned()));
}

/// SRPTGR5E.
#[tokio::test]
async fn the_branches_offered_are_local_and_none_of_claude_managers() {
    let fixture = fixture().await;
    with_branches(&fixture, &["release", "cm/goal/o00001"]);
    let query = CrewBranchesQuery {
        project: fixture.project.clone(),
        folder: None,
    };
    let found = fixture.crew.branches(query).await.unwrap();
    assert_eq!(found.current.as_deref(), Some("main"));
    assert_eq!(found.branches, ["main", "release"]);
}

/// SRPTGR5E.
#[tokio::test]
async fn a_goal_cannot_start_from_a_branch_the_repository_does_not_have() {
    let fixture = fixture().await;
    with_branches(&fixture, &["release", "cm/goal/o00001"]);
    for (base, reason) in [
        ("nope", "not_found"),
        ("cm/goal/o00001", "ours"),
        ("bad..name", "invalid"),
    ] {
        let error = starting_from(&fixture, base).await.unwrap_err();
        assert_eq!(error.param("reason"), Some(reason), "{base}");
    }
    let goal = starting_from(&fixture, "release").await.unwrap();
    assert_eq!(goal.work_branch.as_deref(), Some("release"));
    let goal = starting_from(&fixture, "").await.unwrap();
    assert_eq!(goal.work_branch, None, "the folder's, as before");
}

/// SRPTGR5E.
#[tokio::test]
async fn where_a_goal_starts_can_change_until_its_first_task_makes_its_branch() {
    let fixture = fixture().await;
    with_branches(&fixture, &["release"]);
    let goal = moved_to(&fixture, "release").await.unwrap();
    assert_eq!(goal.work_branch.as_deref(), Some("release"));
    let goal = moved_to(&fixture, " ").await.unwrap();
    assert_eq!(goal.work_branch, None, "the folder's branch again");
    moved_to(&fixture, "release").await.unwrap();

    fixture.start("Front").await;
    fixture.engines.next().await;
    fixture.until_branch().await;
    let goal = fixture.crew.goal_view(&fixture.goal).unwrap();
    assert_eq!(goal.work_branch.as_deref(), Some("release"));
    let error = moved_to(&fixture, "main").await.unwrap_err();
    assert_eq!(error.param("reason"), Some("already_made"));
    assert!(error.message.contains("made from release"), "{error:?}");
}

/// SRPTGR5E.
#[tokio::test]
async fn a_pilot_opens_a_goal_that_starts_from_the_branch_it_names() {
    let fixture = fixture().await;
    with_branches(&fixture, &["release"]);
    let opening = json!({"title": "Hotfix", "brief": "Fix sign-in.", "base": "release"});
    let opened = fixture.lead("goals", opening).await.unwrap();
    let goal = opened["goal"]["id"].as_str().unwrap();
    let goal = fixture.crew.goal_view(goal).unwrap();
    assert_eq!(goal.work_branch.as_deref(), Some("release"));

    let opening = json!({"title": "Hotfix", "brief": "Fix sign-in.", "base": "nope"});
    let refused = fixture.lead("goals", opening).await.unwrap_err();
    assert!(refused.contains("no local branch nope"), "{refused}");
}
