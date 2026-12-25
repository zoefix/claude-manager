//! Hand-ins against what happens meanwhile: a message, the daemon closing, or a change by hand
//! while the command runs or another change is made.
#![cfg(unix)]

use std::sync::Arc;
use std::time::Duration;

use cm_proto::{
    ApiError, ChangeCrewHandIn, CrewHandInState, CrewHandInStep, CrewTask, CrewTaskState, TeamActor,
};
use pretty_assertions::assert_eq;
use serde_json::json;
use tokio::task::JoinHandle;

use super::tests::{STATUS, merged_done, queueing, says, until_hand_in, until_news};
use crate::crew::engine::{End, Input, Start};
use crate::crew::git::Confirmed;
use crate::crew::tests::Fixture;

/// The next look for the merged commit does not find it.
fn not_there(fixture: &Fixture) {
    *fixture.places.trees.confirms.lock().unwrap() = vec![Ok(Confirmed::NotThere {
        into: "main".into(),
    })];
}

/// The person's change of the hand-in, not waited for.
fn changes(
    fixture: &Fixture,
    task: &str,
    step: CrewHandInStep,
) -> JoinHandle<Result<CrewTask, ApiError>> {
    let crew = Arc::clone(&fixture.crew);
    let change = ChangeCrewHandIn {
        task: task.to_owned(),
        step,
        reason: None,
        commit: None,
    };
    tokio::spawn(async move { crew.change_hand_in(change, TeamActor::User).await })
}

async fn a_moment() {
    tokio::time::sleep(Duration::from_millis(100)).await;
}

#[tokio::test]
async fn a_message_that_comes_while_it_is_handed_in_is_gone_on_with_instead() {
    let fixture = queueing("true", Some(STATUS)).await;
    let (task, mut run) = fixture.playing("Front").await;
    let report = json!({"outcome": "succeeded", "summary": "x"});
    fixture.member(&task, "report", report).await.unwrap();
    run.turn_ended("bye").await;
    fixture.until(&task, CrewTaskState::Done).await;
    let merging = {
        let crew = Arc::clone(&fixture.crew);
        let (goal, id) = (fixture.goal.clone(), task.clone());
        tokio::spawn(async move {
            crew.call_lead_tool(&goal, "merge", json!({"tasks": [id]}))
                .await
        })
    };
    assert!(matches!(run.heard().await, Input::Stop));
    // Comes while its run ends for the merge.
    fixture
        .crew
        .send(
            &task,
            &crate::crew::actions::By::You,
            "One more thing.",
            &[],
            false,
        )
        .await
        .unwrap();
    run.end(End::Stopped);
    let answer = merging.await.unwrap().unwrap();
    assert_eq!(answer["results"][0]["result"], "refused", "{answer}");
    assert_eq!(fixture.view(&task).await.hand_in, None);
    let next = fixture.engines.next().await;
    let Start::Resume {
        message: Some(message),
        ..
    } = &next.spec.start
    else {
        panic!("{:?}", next.spec.start);
    };
    assert_eq!(next.spec.task, task);
    assert_eq!(message.text, "One more thing.");
}

#[tokio::test]
async fn a_rejection_found_as_the_daemon_closes_still_reaches_the_lead() {
    let fixture = queueing("true", Some(STATUS)).await;
    let (task, _) = merged_done(&fixture).await;
    until_hand_in(&fixture, &task, CrewHandInState::Queued).await;
    says(
        &fixture,
        &json!({"state": "rejected", "reason": "tests fail"}),
    );
    // Dropped, as the polling loop is when the daemon closes, once the task says it.
    let mut looking = Box::pin(fixture.crew.look_at_hand_in(&task));
    while futures::poll!(&mut looking).is_pending() {
        tokio::time::sleep(Duration::from_millis(5)).await;
        let hand_in = fixture.view(&task).await.hand_in.unwrap();
        if hand_in.state == CrewHandInState::Rejected {
            break;
        }
    }
    drop(looking);
    until_news(&fixture, "rejected").await;
}

#[tokio::test]
async fn what_its_command_says_while_a_mark_fails_is_not_lost() {
    // The command takes it once the test lets it.
    let takes =
        r#"while [ ! -e "$CM_PROJECT_DIR/go" ]; do /bin/sleep 0.01; done; echo '{"id":"mq-1"}'"#;
    let fixture = queueing(takes, None).await;
    let (task, _) = merged_done(&fixture).await;
    until_hand_in(&fixture, &task, CrewHandInState::Sending).await;
    not_there(&fixture);
    let release = fixture.hold_store();
    let marking = changes(&fixture, &task, CrewHandInStep::MarkMerged);
    a_moment().await;
    std::fs::write(fixture.repo.join("go"), "").unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    drop(release);
    marking.await.unwrap().unwrap_err();
    let view = until_hand_in(&fixture, &task, CrewHandInState::Queued).await;
    assert_eq!(view.hand_in.unwrap().id.as_deref(), Some("mq-1"));
}

#[tokio::test]
async fn a_withdrawal_made_while_a_mark_fails_stands() {
    let fixture = queueing("true", None).await;
    let (task, _) = merged_done(&fixture).await;
    until_hand_in(&fixture, &task, CrewHandInState::Queued).await;
    not_there(&fixture);
    let release = fixture.hold_store();
    let marking = changes(&fixture, &task, CrewHandInStep::MarkMerged);
    a_moment().await;
    let withdrawing = changes(&fixture, &task, CrewHandInStep::Withdraw);
    a_moment().await;
    drop(release);
    marking.await.unwrap().unwrap_err();
    withdrawing.await.unwrap().unwrap();
    let hand_in = fixture.view(&task).await.hand_in.unwrap();
    assert_eq!(hand_in.state, CrewHandInState::Withdrawn);
}
