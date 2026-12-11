//! Rounds: what the verifier showed goes back, the fix comes round again in a worktree put at
//! it, a verdict on work since changed counts for nothing, and past the last round the pilot
//! judges.

use cm_proto::CrewVerifyState;
use pretty_assertions::assert_eq;
use serde_json::json;

use super::{all_news, finish, merged, resumed, until_state, verdict, verified};
use crate::crew::engine::End;
use crate::crew::tests::fixture;

#[tokio::test(start_paused = true)]
async fn what_the_verifier_showed_goes_back_and_the_fix_comes_round_again() {
    let fixture = fixture().await;
    let (author, review, look) = verified(&fixture).await;
    let comments = json!([
        {"file": "src/a.rs", "line": 3, "text": "Off by one.", "evidence": "cargo test: 1 failed"},
        {"file": "src/b.rs", "text": "Feels slow.", "unproven": true},
        {"file": "src/c.rs", "text": "No proof given."},
    ]);
    fixture
        .member(&review, "report", verdict("fix_then_merge", comments))
        .await
        .unwrap();
    look.turn_ended("looked").await;
    look.end(End::Stopped);
    let verify = until_state(&fixture, &author, CrewVerifyState::SentBack).await;
    assert_eq!(verify.round, 1);

    let (fixing, sent) = resumed(&fixture, &author).await;
    assert!(sent.contains("1. src/a.rs:3: Off by one."), "{sent}");
    assert!(sent.contains("Evidence: cargo test: 1 failed"), "{sent}");
    assert!(!sent.contains("Feels slow."), "{sent}");
    assert!(!sent.contains("No proof given."), "{sent}");
    assert_eq!(merged(&fixture, &author).await["result"], "refused");
    // The fix is a new commit.
    *fixture.places.trees.work.lock().unwrap() = Some(Ok(Some("f".repeat(40))));
    finish(&fixture, &author, fixing, "Fixed it.").await;

    let (_again, back) = resumed(&fixture, &review).await;
    assert!(back.contains("round 2 of 3"), "{back}");
    assert!(back.contains("latest commit ffffffffffff"), "{back}");
    let pinned = fixture.places.pinned.lock().unwrap().clone();
    assert_eq!(pinned, [(review.clone(), "f".repeat(40))]);
    let verify = until_state(&fixture, &author, CrewVerifyState::Verifying).await;
    assert_eq!(verify.round, 2);
}

#[tokio::test(start_paused = true)]
async fn a_verdict_on_work_changed_since_counts_for_nothing() {
    let fixture = fixture().await;
    let (author, review, look) = verified(&fixture).await;
    until_state(&fixture, &author, CrewVerifyState::Verifying).await;
    // The author's work moved on after the commit its verifier was given.
    *fixture.places.trees.work.lock().unwrap() = Some(Ok(Some("f".repeat(40))));
    fixture
        .member(&review, "report", verdict("ready", json!([])))
        .await
        .unwrap();
    look.turn_ended("looked").await;
    look.end(End::Stopped);

    let (look, back) = resumed(&fixture, &review).await;
    assert!(back.contains("latest commit ffffffffffff"), "{back}");
    let verify = until_state(&fixture, &author, CrewVerifyState::Verifying).await;
    assert_eq!(verify.round, 2, "not passed on the old commit");
    let pinned = fixture.places.pinned.lock().unwrap().clone();
    assert_eq!(pinned, [(review.clone(), "f".repeat(40))]);

    fixture
        .member(&review, "report", verdict("ready", json!([])))
        .await
        .unwrap();
    look.turn_ended("looked").await;
    look.end(End::Stopped);
    until_state(&fixture, &author, CrewVerifyState::Passed).await;
}

#[tokio::test(start_paused = true)]
async fn after_its_last_round_the_pilot_judges_it() {
    let fixture = fixture().await;
    let (author, review, mut look) = verified(&fixture).await;
    let comments = json!([{"file": "src/a.rs", "text": "Off by one.", "test": "a_test"}]);
    for round in 1..=3 {
        fixture
            .member(
                &review,
                "report",
                verdict("fix_then_merge", comments.clone()),
            )
            .await
            .unwrap();
        look.turn_ended("looked").await;
        look.end(End::Stopped);
        let verify = until_state(&fixture, &author, CrewVerifyState::SentBack).await;
        assert_eq!(verify.round, round);
        let (fixing, _) = resumed(&fixture, &author).await;
        finish(&fixture, &author, fixing, "Fixed it.").await;
        if round == 3 {
            break;
        }
        (look, _) = resumed(&fixture, &review).await;
        until_state(&fixture, &author, CrewVerifyState::Verifying).await;
    }
    let verify = until_state(&fixture, &author, CrewVerifyState::WithLead).await;
    assert_eq!(verify.round, 3);
    // News within three seconds come as one, then the pilot wakes for it.
    tokio::time::sleep(std::time::Duration::from_secs(4)).await;
    let woken = fixture.leads.woken.lock().unwrap().clone();
    assert!(woken.contains(&fixture.goal), "{woken:?}");
    assert!(all_news(&fixture).await.contains("needs your judgment"));
    assert_eq!(merged(&fixture, &author).await["result"], "merged");
}
