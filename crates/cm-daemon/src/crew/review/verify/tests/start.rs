//! Who verifies a task, as `start` settles it, and the tasks nobody verifies.

use cm_proto::{CrewVerifyChoice, CrewVerifySkip, CrewVerifyState, TeamMemberRef};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::{finish, until_state, verification, verifier};
use crate::crew::tests::fixture;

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
    let refused = |named: &'static str, member: &'static str| {
        let fixture = &fixture;
        async move {
            let item = json!({"title": "T", "spec": "S.", "member": member, "verify": named});
            let answer = fixture
                .lead("start", json!({"tasks": [item]}))
                .await
                .unwrap();
            answer["tasks"][0].to_string()
        }
    };
    let error = refused("Nobody", "Front").await;
    assert!(error.contains("has no member Nobody"), "{error}");
    let error = refused("Front", "Front").await;
    assert!(
        error.contains("Front is not marked as a verifier"),
        "{error}"
    );
    let error = refused("Codex", "Codex").await;
    assert!(error.contains("Codex does the task itself"), "{error}");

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
    // The default verifier's own work goes unverified: nobody checks their own.
    let own = fixture.start("Codex").await;
    assert_eq!(
        verification(&fixture, &own).await.skip,
        Some(CrewVerifySkip::NoVerifier)
    );
    fixture
        .add("Back", TeamMemberRef::Account(fixture.other), 1)
        .await;
    verifier(&fixture, "Back").await;
    let same = fixture.start_with("Front", json!({"verify": "Back"})).await;
    assert!(verification(&fixture, &same).await.is_same_family);

    // A fork is verified as its original was to be.
    let forked = fixture
        .lead(
            "fork",
            json!({"task": declined, "direction": "Try it another way."}),
        )
        .await
        .unwrap();
    let fork = forked["task"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("{forked}"));
    assert_eq!(
        verification(&fixture, fork).await.skip,
        Some(CrewVerifySkip::Declined)
    );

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
