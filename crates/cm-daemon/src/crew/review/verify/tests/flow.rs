//! A verification from start to verdict: its own worktree, merging that waits, a busy verifier,
//! a verifier that stops.

use cm_proto::{CrewClosedHow, CrewTaskState, CrewVerifyState};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::{all_news, authored, busy, finish, merged, until_state, verdict, verified, verifier};
use crate::crew::engine::End;
use crate::crew::tests::fixture;

#[tokio::test(start_paused = true)]
async fn a_done_task_goes_to_its_verifier_in_a_worktree_of_its_own_and_passes() {
    let fixture = fixture().await;
    let (author, review, look) = verified(&fixture).await;
    let placed = fixture.places.placed.lock().unwrap().clone();
    assert!(
        placed.contains(&(review.clone(), Some("e".repeat(40)))),
        "its branch is made at the author's commit: {placed:?}"
    );
    let author_view = fixture.view(&author).await;
    assert_ne!(
        Some(look.spec.worktree.display().to_string()),
        author_view.worktree
    );
    let view = fixture.view(&review).await;
    assert_eq!(view.member_name, "Codex");
    assert!(view.title.starts_with("Verify: Do it"), "{}", view.title);
    assert_eq!(view.review.unwrap().of, author);
    let spec = fixture.crew.task_detail(&review).await.unwrap().spec;
    assert!(spec.contains("latest commit eeeeeeeeeeee"), "{spec}");
    assert!(spec.contains("Never touch the author's worktree"), "{spec}");
    let verify = until_state(&fixture, &author, CrewVerifyState::Verifying).await;
    assert_eq!(verify.review.as_deref(), Some(review.as_str()));
    assert_eq!(verify.round, 1);

    let refused = merged(&fixture, &author).await;
    assert_eq!(refused["result"], "refused", "{refused}");
    assert_eq!(refused["reason"], crate::crew::review::VERIFYING);

    fixture
        .member(&review, "report", verdict("ready", json!([])))
        .await
        .unwrap();
    look.turn_ended("looked").await;
    look.end(End::Stopped);
    until_state(&fixture, &author, CrewVerifyState::Passed).await;
    let closed = fixture.until(&review, CrewTaskState::Closed).await;
    assert_eq!(
        closed.closed.map(|closed| closed.how),
        Some(CrewClosedHow::Discarded),
        "its branch goes with it"
    );
    let committed = fixture.places.committed.lock().unwrap().clone();
    assert!(committed.contains(&author), "{committed:?}");
    assert!(
        !committed.contains(&review),
        "a verifier's leftovers are never committed: {committed:?}"
    );
    assert!(all_news(&fixture).await.contains("ready"));
    assert_eq!(merged(&fixture, &author).await["result"], "merged");
}

#[tokio::test(start_paused = true)]
async fn a_merge_waits_from_the_report_until_its_verifier_is_given_it() {
    let fixture = fixture().await;
    let (author, run) = authored(&fixture).await;
    // Its verifier cannot be given the work yet: it stays to be verified meanwhile.
    *fixture.places.trees.work.lock().unwrap() = Some(Err("git is busy".into()));
    finish(&fixture, &author, run, "Built it.").await;
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    assert_eq!(
        super::verification(&fixture, &author).await.state,
        CrewVerifyState::Pending
    );
    let refused = merged(&fixture, &author).await;
    assert_eq!(
        refused["reason"],
        crate::crew::review::VERIFYING,
        "{refused}"
    );

    // Tried again a few times, then left to the pilot, who may merge it.
    tokio::time::sleep(std::time::Duration::from_secs(240)).await;
    until_state(&fixture, &author, CrewVerifyState::WithLead).await;
    assert!(all_news(&fixture).await.contains("needs your judgment"));
    assert_eq!(merged(&fixture, &author).await["result"], "merged");
}

#[tokio::test(start_paused = true)]
async fn a_busy_verifier_is_waited_for_and_never_replaced() {
    let fixture = fixture().await;
    verifier(&fixture, "Codex").await;
    let [(first, first_run), _second] = busy(&fixture).await;
    let author = fixture
        .start_with("Front", json!({"verify": "Codex"}))
        .await;
    let run = fixture.engines.next().await;
    run.started("s-1").await;
    finish(&fixture, &author, run, "Built it.").await;
    let verify = until_state(&fixture, &author, CrewVerifyState::Waiting).await;
    let review = verify.review.unwrap();
    let waiting = fixture.view(&review).await;
    assert_eq!(waiting.state, CrewTaskState::Waiting);
    assert_eq!(waiting.member_name, "Codex");
    // Told once it was given: the news may come a moment after its state.
    let mut news = String::new();
    for _ in 0..200 {
        news.push_str(&all_news(&fixture).await);
        if news.contains("nobody else takes it") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert!(news.contains("nobody else takes it"), "{news}");
    let moved = fixture
        .lead("move", json!({"task": review, "member": "Front"}))
        .await;
    let error = format!("{moved:?}");
    assert!(error.contains("marked as a verifier"), "{error}");

    finish(&fixture, &first, first_run, "Done.").await;
    let look = fixture.engines.next().await;
    assert_eq!(look.spec.task, review);
    look.started("s-3").await;
    until_state(&fixture, &author, CrewVerifyState::Verifying).await;
    assert_eq!(fixture.view(&review).await.member_name, "Codex");
}

#[tokio::test(start_paused = true)]
async fn a_verifier_that_stops_leaves_the_pilot_to_judge() {
    let fixture = fixture().await;
    let (author, review, look) = verified(&fixture).await;
    until_state(&fixture, &author, CrewVerifyState::Verifying).await;
    fixture.lead("stop", json!({"task": review})).await.unwrap();
    look.end(End::Stopped);
    fixture.until(&review, CrewTaskState::Stopped).await;
    until_state(&fixture, &author, CrewVerifyState::WithLead).await;
    assert!(all_news(&fixture).await.contains("needs your judgment"));
    assert_eq!(merged(&fixture, &author).await["result"], "merged");
}
