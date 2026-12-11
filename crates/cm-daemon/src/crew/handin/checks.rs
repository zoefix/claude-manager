//! Having the project's status command asked about a hand-in now, rather than at its next look.
#![cfg(unix)]

use std::time::Duration;

use cm_proto::{ApiError, ChangeCrewHandIn, CrewHandInState, CrewHandInStep, CrewTask, TeamActor};
use pretty_assertions::assert_eq;
use serde_json::json;
use tokio::time::Instant;

use super::HandIns;
use super::tests::{STATUS, TAKES, merged_done, queueing, says, step, until_hand_in};
use crate::crew::tests::Fixture;

async fn check(fixture: &Fixture, task: &str) -> Result<CrewTask, ApiError> {
    let change = ChangeCrewHandIn {
        task: task.to_owned(),
        step: CrewHandInStep::Check,
        reason: None,
        commit: None,
    };
    fixture.crew.change_hand_in(change, TeamActor::User).await
}

/// SRPTGR5E.
#[tokio::test]
async fn a_check_asks_the_status_command_at_once_and_not_again_within_ten_seconds() {
    let fixture = queueing(TAKES, Some(STATUS)).await;
    let (task, _) = merged_done(&fixture).await;
    until_hand_in(&fixture, &task, CrewHandInState::Queued).await;

    says(&fixture, &json!({"state": "verifying", "position": 2}));
    let checking = json!({"task": task, "hand_in": "check"});
    fixture.lead("update", checking).await.unwrap();
    let hand_in = fixture.view(&task).await.hand_in.unwrap();
    assert_eq!(
        (hand_in.state, hand_in.position),
        (CrewHandInState::Verifying, Some(2))
    );

    says(&fixture, &json!({"state": "verifying", "position": 1}));
    let error = check(&fixture, &task).await.unwrap_err();
    assert_eq!(error.param("reason"), Some("too_soon"));
    let hand_in = fixture.view(&task).await.hand_in.unwrap();
    assert_eq!(hand_in.position, Some(2), "not asked");
}

/// SRPTGR5E.
#[tokio::test]
async fn only_a_pending_hand_in_with_a_status_command_is_checked() {
    let fixture = queueing("true", None).await;
    let (task, _) = merged_done(&fixture).await;
    until_hand_in(&fixture, &task, CrewHandInState::Queued).await;
    let error = check(&fixture, &task).await.unwrap_err();
    assert_eq!(error.param("reason"), Some("not_now"));
    assert!(error.message.contains("no status command"), "{error:?}");

    let rejected = CrewHandInStep::MarkRejected;
    step(&fixture, &task, rejected, TeamActor::User)
        .await
        .unwrap();
    let error = check(&fixture, &task).await.unwrap_err();
    assert_eq!(error.param("reason"), Some("no_hand_in"));

    let never = fixture.start("Codex").await;
    let error = check(&fixture, &never).await.unwrap_err();
    assert_eq!(error.param("reason"), Some("no_hand_in"));
}

/// SRPTGR5E.
#[test]
fn a_hand_in_is_checked_again_only_ten_seconds_later() {
    let hand_ins = HandIns::default();
    let now = Instant::now();
    assert!(hand_ins.may_check("t00001", now));
    assert!(!hand_ins.may_check("t00001", now + Duration::from_secs(9)));
    assert!(hand_ins.may_check("t00002", now), "another task's");
    assert!(hand_ins.may_check("t00001", now + Duration::from_secs(10)));
}
