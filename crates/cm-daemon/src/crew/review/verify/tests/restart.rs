//! What outlives the daemon, and closing a verification or its author first.

use std::sync::Arc;

use cm_proto::{CrewClosedHow, CrewTaskState, CrewVerifySkip, CrewVerifyState};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::{authored, busy, finish, merged, until_state, verdict, verification, verified};
use crate::crew::engine::End;
use crate::crew::tests::fixture;

#[tokio::test(start_paused = true)]
async fn a_verification_due_when_the_daemon_stopped_goes_on_after_it_starts() {
    let mut fixture = fixture().await;
    let (author, run) = authored(&fixture).await;
    // This daemon never gets to give it to its verifier.
    let stopped = Arc::clone(&fixture.crew);
    let _held = stopped.reviews.turn.lock().await;
    finish(&fixture, &author, run, "Built it.").await;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let verify = verification(&fixture, &author).await;
    assert_eq!(
        (verify.state, verify.review),
        (CrewVerifyState::Pending, None)
    );

    fixture.restart().await;
    let look = fixture.engines.next().await;
    look.started("s-2").await;
    let verify = until_state(&fixture, &author, CrewVerifyState::Verifying).await;
    assert_eq!(verify.review.as_deref(), Some(look.spec.task.as_str()));

    // What it is now outlives the next restart too.
    fixture.restart().await;
    let verify = verification(&fixture, &author).await;
    assert_eq!(verify.review.as_deref(), Some(look.spec.task.as_str()));
    assert_ne!(verify.state, CrewVerifyState::Pending);
}

#[tokio::test(start_paused = true)]
async fn a_verdict_the_daemon_stopped_before_taking_is_taken_after_it_starts() {
    let mut fixture = fixture().await;
    let (author, review, look) = verified(&fixture).await;
    until_state(&fixture, &author, CrewVerifyState::Verifying).await;
    // The verdict is kept, but this daemon never gets to take it.
    let stopped = Arc::clone(&fixture.crew);
    let _held = stopped.reviews.turn.lock().await;
    fixture
        .member(&review, "report", verdict("ready", json!([])))
        .await
        .unwrap();
    look.turn_ended("looked").await;
    look.end(End::Stopped);
    fixture.until(&review, CrewTaskState::Done).await;
    assert_eq!(
        verification(&fixture, &author).await.state,
        CrewVerifyState::Verifying
    );

    fixture.restart().await;
    until_state(&fixture, &author, CrewVerifyState::Passed).await;
}

#[tokio::test(start_paused = true)]
async fn closing_the_review_first_leaves_the_work_unverified_and_free_to_merge() {
    let fixture = fixture().await;
    let _seats = busy(&fixture).await;
    let (author, run) = authored(&fixture).await;
    finish(&fixture, &author, run, "Built it.").await;
    let review = until_state(&fixture, &author, CrewVerifyState::Waiting)
        .await
        .review
        .unwrap();
    fixture
        .lead("close", json!({"task": review, "how": "discarded"}))
        .await
        .unwrap();
    let skip = until_state(&fixture, &author, CrewVerifyState::Skipped).await;
    assert_eq!(skip.skip, Some(CrewVerifySkip::Declined));
    assert_eq!(merged(&fixture, &author).await["result"], "merged");
}

#[tokio::test(start_paused = true)]
async fn an_author_closed_takes_its_waiting_verification_with_it() {
    let fixture = fixture().await;
    let _seats = busy(&fixture).await;
    let (author, run) = authored(&fixture).await;
    finish(&fixture, &author, run, "Built it.").await;
    let review = until_state(&fixture, &author, CrewVerifyState::Waiting)
        .await
        .review
        .unwrap();
    fixture
        .lead("close", json!({"task": author, "how": "discarded"}))
        .await
        .unwrap();
    let closed = fixture.until(&review, CrewTaskState::Closed).await;
    assert_eq!(
        closed.closed.map(|closed| closed.how),
        Some(CrewClosedHow::Discarded)
    );
}
