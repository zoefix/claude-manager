//! Order, seats, dependencies, capacities and pauses as the scheduler keeps them.

use cm_proto::{
    CrewCapacity, CrewNext, CrewTaskState, CrewWaitReason, CrewWorkspace, HoldCrewMember,
    TeamMemberRef, UpdateCrewProject,
};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::fixture;
use crate::crew::engine::End;

async fn reason(fixture: &super::Fixture, task: &str) -> Option<CrewWaitReason> {
    fixture.view(task).await.wait.map(|wait| wait.reason)
}

#[tokio::test(start_paused = true)]
async fn a_card_runs_as_many_as_its_seats_in_the_order_handed_out() {
    let fixture = fixture().await;
    let mut tasks = Vec::new();
    for _ in 0..4 {
        tasks.push(fixture.start("Codex").await);
    }
    let first = fixture.engines.next().await;
    let second = fixture.engines.next().await;
    assert_eq!(
        [&first.spec.task, &second.spec.task],
        [&tasks[0], &tasks[1]]
    );
    assert!(fixture.engines.is_idle().await, "two seats");
    assert_eq!(
        reason(&fixture, &tasks[2]).await,
        Some(CrewWaitReason::Seat)
    );
    let urgent = fixture.start_with("Codex", json!({"first": true})).await;
    // The same agent on another card has that card's seats.
    fixture
        .add("Codex 2", TeamMemberRef::Agent("a0001".into()), 1)
        .await;
    let elsewhere = fixture.start("Codex 2").await;
    assert_eq!(fixture.engines.next().await.spec.task, elsewhere);
    first.end(End::Refused { detail: "x".into() });
    // Kept to the end: a run the test drops gives its seat back at once.
    let third = fixture.engines.next().await;
    assert_eq!(third.spec.task, urgent, "ahead of the rest");
    second.end(End::Refused { detail: "x".into() });
    assert_eq!(fixture.engines.next().await.spec.task, tasks[2]);
}

#[tokio::test(start_paused = true)]
async fn a_held_card_starts_nothing() {
    let fixture = fixture().await;
    let front = {
        let project = fixture.crew.project(&fixture.project).unwrap();
        project.member_named("Front").unwrap().id.clone()
    };
    let hold = |is_held| HoldCrewMember {
        project: fixture.project.clone(),
        member: front.clone(),
        is_held,
    };
    fixture.crew.hold_member(hold(true)).await.unwrap();
    let task = fixture.start("Front").await;
    let view = fixture.view(&task).await;
    assert_eq!(view.wait.unwrap().reason, CrewWaitReason::Seat);
    assert_eq!(view.next, CrewNext::Itself, "the person's own doing");
    fixture.crew.hold_member(hold(false)).await.unwrap();
    assert_eq!(fixture.engines.next().await.spec.task, task);
}

#[tokio::test(start_paused = true)]
async fn a_task_whose_card_is_gone_waits_for_the_lead() {
    let fixture = fixture().await;
    let member = fixture
        .add("Temp", TeamMemberRef::Agent("a0001".into()), 1)
        .await;
    let (task, run) = fixture.playing("Temp").await;
    let remove = || cm_proto::CrewMemberTarget {
        project: fixture.project.clone(),
        member: member.clone(),
    };
    let working = fixture.crew.remove_member(remove()).await.unwrap_err();
    assert!(working.message.contains("stop it first"));
    run.end(End::Exited { detail: "x".into() });
    fixture.until(&task, CrewTaskState::Stopped).await;
    fixture.crew.remove_member(remove()).await.unwrap();
    fixture
        .lead("send", json!({"task": task, "text": "go on"}))
        .await
        .unwrap();
    let view = fixture.view(&task).await;
    assert_eq!((view.member, view.next), (None, CrewNext::Lead));
    assert_eq!(view.member_name, "Temp");
    assert_eq!(view.wait.unwrap().reason, CrewWaitReason::Seat);
    fixture
        .lead("move", json!({"task": task, "member": "Codex"}))
        .await
        .unwrap();
    assert_eq!(fixture.engines.next().await.spec.task, task);
}

#[tokio::test(start_paused = true)]
async fn dependencies_are_met_by_merged_accepted_and_kept() {
    let fixture = fixture().await;
    for (how, is_met) in [("accepted", true), ("kept", true), ("discarded", false)] {
        let (task, run) = fixture.playing("Front").await;
        let dependent = fixture
            .start_with("Codex", json!({"depends_on": [task.clone()]}))
            .await;
        assert_eq!(
            reason(&fixture, &dependent).await,
            Some(CrewWaitReason::Dependency)
        );
        run.end(End::Exited { detail: "x".into() });
        fixture.until(&task, CrewTaskState::Stopped).await;
        let view = fixture.view(&dependent).await;
        assert_eq!(
            view.next,
            CrewNext::Lead,
            "a stopped dependency is the lead's"
        );
        fixture
            .lead("close", json!({"task": task, "how": how}))
            .await
            .unwrap();
        if is_met {
            let run = fixture.engines.next().await;
            assert_eq!(run.spec.task, dependent, "{how}");
            run.end(End::Exited { detail: "x".into() });
            fixture.until(&dependent, CrewTaskState::Stopped).await;
        } else {
            assert!(fixture.engines.is_idle().await, "{how}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn capacities_hold_across_members() {
    let fixture = fixture().await;
    fixture
        .crew
        .update_project(UpdateCrewProject {
            project: fixture.project.clone(),
            capacities: Some(vec![CrewCapacity {
                name: "Build".into(),
                limit: 1,
            }]),
            ..UpdateCrewProject::default()
        })
        .await
        .unwrap();
    let first = fixture
        .start_with("Front", json!({"uses": ["build"]}))
        .await;
    let second = fixture
        .start_with("Codex", json!({"uses": ["Build"]}))
        .await;
    let run = fixture.engines.next().await;
    assert_eq!(run.spec.task, first);
    let wait = fixture.view(&second).await.wait.unwrap();
    assert_eq!(
        (wait.reason, wait.capacity.as_deref()),
        (CrewWaitReason::Capacity, Some("Build"))
    );
    run.end(End::Exited { detail: "x".into() });
    assert_eq!(fixture.engines.next().await.spec.task, second);
}

#[tokio::test(start_paused = true)]
async fn research_works_in_the_goals_worktree_without_a_branch() {
    let fixture = fixture().await;
    let task = fixture
        .start_with("Front", json!({"workspace": "goal"}))
        .await;
    let run = fixture.engines.next().await;
    assert!(run.spec.instructions.contains("Change nothing in it"));
    run.started("s").await;
    run.turn_ended("CM-REPORT: succeeded\nRead it all.").await;
    let view = fixture.until(&task, CrewTaskState::Done).await;
    assert_eq!((view.workspace, view.branch), (CrewWorkspace::Goal, None));
}

#[tokio::test(start_paused = true)]
async fn an_account_that_works_gets_the_folder() {
    let fixture = fixture().await;
    let (task, _run) = fixture.playing("Front").await;
    assert_eq!(
        *fixture.places.shared.lock().unwrap(),
        [(task, TeamMemberRef::Account(fixture.other))]
    );
}
