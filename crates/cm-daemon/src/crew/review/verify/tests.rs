// The fixture runs git and Mac paths.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use cm_proto::{
    CrewTaskState, CrewVerification, CrewVerifyChoice, CrewVerifySkip, CrewVerifyState,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use crate::crew::engine::{End, Start};
use crate::crew::tests::play::Played;
use crate::crew::tests::{Fixture, fixture};

fn done(conclusion: &str) -> Value {
    json!({"standing": "done", "conclusion": conclusion})
}

/// Marks the card a verifier; its id.
async fn verifier(fixture: &Fixture, name: &str) -> String {
    let project = fixture
        .crew
        .change_project(&fixture.project, |project| {
            for member in &mut project.view.members {
                if member.name == name {
                    member.is_verifier = true;
                }
            }
            Ok(())
        })
        .await
        .unwrap();
    let card = project.members.iter().find(|member| member.name == name);
    card.unwrap().id.clone()
}

/// The task reports done and its run ends.
async fn finish(fixture: &Fixture, task: &str, run: Played, conclusion: &str) {
    fixture
        .member(task, "report", done(conclusion))
        .await
        .unwrap();
    run.turn_ended(conclusion).await;
    fixture.until(task, CrewTaskState::Done).await;
    run.end(End::Stopped);
}

async fn verification(fixture: &Fixture, task: &str) -> CrewVerification {
    fixture.view(task).await.verification.unwrap()
}

async fn until_state(fixture: &Fixture, task: &str, state: CrewVerifyState) -> CrewVerification {
    let view = fixture
        .until_that(task, |view| {
            view.verification
                .as_ref()
                .is_some_and(|verify| verify.state == state)
        })
        .await;
    view.verification.unwrap()
}

/// A task of Front, verified by Codex, done; its review, playing.
async fn verified(fixture: &Fixture) -> (String, String, Played) {
    verifier(fixture, "Codex").await;
    let author = fixture
        .start_with("Front", json!({"verify": "Codex"}))
        .await;
    let run = fixture.engines.next().await;
    run.started("s-1").await;
    finish(fixture, &author, run, "Built it.").await;
    let look = fixture.engines.next().await;
    let review = look.spec.task.clone();
    look.started("s-2").await;
    (author, review, look)
}

fn verdict(verdict: &str, comments: Value) -> Value {
    json!({"standing": "done", "conclusion": "Looked.", "verdict": verdict, "comments": comments})
}

#[test]
fn a_merge_that_waits_for_a_verifier_is_said_as_the_app_reads_it() {
    let notes = crate::crew::git::merge_notes();
    assert_eq!(crate::crew::review::VERIFYING, notes["verifying"]);
}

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

    let merged = fixture
        .lead("merge", json!({"tasks": [author]}))
        .await
        .unwrap();
    assert_eq!(merged["results"][0]["result"], "refused", "{merged}");
    assert!(
        merged.to_string().contains(crate::crew::review::VERIFYING),
        "{merged}"
    );

    fixture
        .member(&review, "report", verdict("ready", json!([])))
        .await
        .unwrap();
    look.turn_ended("looked").await;
    look.end(End::Stopped);
    until_state(&fixture, &author, CrewVerifyState::Passed).await;
    fixture.until(&review, CrewTaskState::Closed).await;
    let news = fixture.read_news().await;
    assert!(news.contains("ready"), "{news}");
    let merged = fixture
        .lead("merge", json!({"tasks": [author]}))
        .await
        .unwrap();
    assert_eq!(merged["results"][0]["result"], "merged", "{merged}");
}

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

    let fixing = fixture.engines.next().await;
    assert_eq!(fixing.spec.task, author);
    let Start::Resume {
        message: Some(sent),
        ..
    } = &fixing.spec.start
    else {
        panic!("{:?}", fixing.spec.start);
    };
    assert!(
        sent.text.contains("1. src/a.rs:3: Off by one."),
        "{}",
        sent.text
    );
    assert!(
        sent.text.contains("Evidence: cargo test: 1 failed"),
        "{}",
        sent.text
    );
    assert!(!sent.text.contains("Feels slow."), "{}", sent.text);
    assert!(!sent.text.contains("No proof given."), "{}", sent.text);
    fixing.started("s-1").await;
    fixing.delivered(&sent.id).await;
    let merged = fixture
        .lead("merge", json!({"tasks": [author]}))
        .await
        .unwrap();
    assert_eq!(merged["results"][0]["result"], "refused", "{merged}");
    finish(&fixture, &author, fixing, "Fixed it.").await;

    let again = fixture.engines.next().await;
    assert_eq!(again.spec.task, review);
    let Start::Resume {
        message: Some(back),
        ..
    } = &again.spec.start
    else {
        panic!("{:?}", again.spec.start);
    };
    assert!(back.text.contains("round 2 of 3"), "{}", back.text);
    assert!(back.text.contains("git merge --ff-only"), "{}", back.text);
    let verify = until_state(&fixture, &author, CrewVerifyState::Verifying).await;
    assert_eq!(verify.round, 2);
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
        if round == 3 {
            break;
        }
        until_state(&fixture, &author, CrewVerifyState::SentBack).await;
        let fixing = fixture.engines.next().await;
        assert_eq!(fixing.spec.task, author);
        fixing.started("s-1").await;
        finish(&fixture, &author, fixing, "Fixed it.").await;
        look = fixture.engines.next().await;
        assert_eq!(look.spec.task, review);
        look.started("s-2").await;
        until_state(&fixture, &author, CrewVerifyState::Verifying).await;
    }
    until_state(&fixture, &author, CrewVerifyState::SentBack).await;
    let fixing = fixture.engines.next().await;
    fixing.started("s-1").await;
    finish(&fixture, &author, fixing, "Fixed it again.").await;
    let verify = until_state(&fixture, &author, CrewVerifyState::WithLead).await;
    assert_eq!(verify.round, 3);
    let woken = fixture.leads.woken.lock().unwrap().clone();
    assert!(woken.contains(&fixture.goal), "{woken:?}");
    let merged = fixture
        .lead("merge", json!({"tasks": [author]}))
        .await
        .unwrap();
    assert_eq!(merged["results"][0]["result"], "merged", "{merged}");
}

#[tokio::test(start_paused = true)]
async fn a_busy_verifier_is_waited_for_and_never_replaced() {
    let fixture = fixture().await;
    verifier(&fixture, "Codex").await;
    let (first, first_run) = fixture.playing("Codex").await;
    let (_second, _second_run) = fixture.playing("Codex").await;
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
    assert!(
        fixture.news().contains("no free seat"),
        "{}",
        fixture.news()
    );

    finish(&fixture, &first, first_run, "Done.").await;
    let look = fixture.engines.next().await;
    assert_eq!(look.spec.task, review);
    look.started("s-3").await;
    until_state(&fixture, &author, CrewVerifyState::Verifying).await;
    assert_eq!(fixture.view(&review).await.member_name, "Codex");
}

#[tokio::test(start_paused = true)]
async fn start_says_who_verifies_and_why_nobody_does() {
    let fixture = fixture().await;
    let codex = verifier(&fixture, "Codex").await;
    let declined = fixture.start_with("Front", json!({"verify": false})).await;
    let skip = verification(&fixture, &declined).await;
    assert_eq!(
        (skip.state, skip.skip),
        (CrewVerifyState::Skipped, Some(CrewVerifySkip::Declined))
    );
    let nobody = fixture.start("Front").await;
    assert_eq!(
        verification(&fixture, &nobody).await.skip,
        Some(CrewVerifySkip::NoVerifier)
    );
    let in_goal = fixture
        .start_with("Front", json!({"workspace": "goal", "verify": "Codex"}))
        .await;
    assert_eq!(
        verification(&fixture, &in_goal).await.skip,
        Some(CrewVerifySkip::NoBranch)
    );
    for (named, reason) in [
        ("Nobody", "has no member Nobody"),
        ("Front", "Front is not marked as a verifier"),
    ] {
        let answer = fixture
            .lead(
                "start",
                json!({"tasks": [{"title": "T", "spec": "S.", "member": "Front", "verify": named}]}),
            )
            .await
            .unwrap();
        let error = answer["tasks"][0].to_string();
        assert!(error.contains(reason), "{error}");
    }

    fixture
        .crew
        .change_project(&fixture.project, |project| {
            project.view.default_verifier = Some(codex.clone());
            Ok(())
        })
        .await
        .unwrap();
    let by_default = fixture.start("Front").await;
    let verify = verification(&fixture, &by_default).await;
    assert_eq!(
        (verify.state, verify.chosen, verify.is_same_family),
        (
            CrewVerifyState::Pending,
            Some(CrewVerifyChoice::Default),
            false
        )
    );
    verifier(&fixture, "Front").await;
    let same = fixture
        .start_with("Front", json!({"verify": "Front"}))
        .await;
    assert!(verification(&fixture, &same).await.is_same_family);

    // A card that verifies no more is nobody's default.
    let project = fixture
        .crew
        .change_project(&fixture.project, |project| {
            for member in &mut project.view.members {
                member.is_verifier = false;
            }
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(project.default_verifier, None);
}

#[tokio::test(start_paused = true)]
async fn a_review_and_work_without_a_branch_are_never_verified() {
    let fixture = fixture().await;
    verifier(&fixture, "Codex").await;
    // Nothing of its own was committed: nothing to verify.
    *fixture.places.trees.work.lock().unwrap() = Some(Ok(None));
    let empty = fixture
        .start_with("Front", json!({"verify": "Codex"}))
        .await;
    let run = fixture.engines.next().await;
    run.started("s-1").await;
    finish(&fixture, &empty, run, "Nothing to change.").await;
    let skip = until_state(&fixture, &empty, CrewVerifyState::Skipped).await;
    assert_eq!(skip.skip, Some(CrewVerifySkip::NoBranch));

    let review = fixture
        .start_with("Codex", json!({"review_of": empty, "verify": "Codex"}))
        .await;
    assert_eq!(
        verification(&fixture, &review).await.skip,
        Some(CrewVerifySkip::Review)
    );
}

#[tokio::test(start_paused = true)]
async fn a_verification_due_when_the_daemon_stopped_goes_on_after_it_starts() {
    let mut fixture = fixture().await;
    verifier(&fixture, "Codex").await;
    *fixture.places.trees.work.lock().unwrap() = Some(Err("git is busy".into()));
    let author = fixture
        .start_with("Front", json!({"verify": "Codex"}))
        .await;
    let run = fixture.engines.next().await;
    run.started("s-1").await;
    finish(&fixture, &author, run, "Built it.").await;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let verify = verification(&fixture, &author).await;
    assert_eq!(
        (verify.state, verify.review),
        (CrewVerifyState::Pending, None)
    );

    *fixture.places.trees.work.lock().unwrap() = None;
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
async fn closing_the_review_first_leaves_the_work_unverified_and_free_to_merge() {
    let fixture = fixture().await;
    let (author, review, look) = verified(&fixture).await;
    until_state(&fixture, &author, CrewVerifyState::Verifying).await;
    fixture.lead("stop", json!({"task": review})).await.unwrap();
    look.end(End::Stopped);
    fixture.until(&review, CrewTaskState::Stopped).await;
    fixture
        .lead("close", json!({"task": review, "how": "discarded"}))
        .await
        .unwrap();
    let skip = until_state(&fixture, &author, CrewVerifyState::Skipped).await;
    assert_eq!(skip.skip, Some(CrewVerifySkip::Declined));
    let merged = fixture
        .lead("merge", json!({"tasks": [author]}))
        .await
        .unwrap();
    assert_eq!(merged["results"][0]["result"], "merged", "{merged}");
}

#[tokio::test(start_paused = true)]
async fn an_author_closed_takes_its_waiting_verification_with_it() {
    let fixture = fixture().await;
    verifier(&fixture, "Codex").await;
    let (_first, _first_run) = fixture.playing("Codex").await;
    let (_second, _second_run) = fixture.playing("Codex").await;
    let author = fixture
        .start_with("Front", json!({"verify": "Codex"}))
        .await;
    let run = fixture.engines.next().await;
    run.started("s-1").await;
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
        Some(cm_proto::CrewClosedHow::Discarded)
    );
}
