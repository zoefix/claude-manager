//! A rejected hand-in goes back to its member by itself, at most three times; what cannot go
//! back is the pilot's.
#![cfg(unix)]

use std::sync::Arc;

use cm_proto::{
    CrewHandInState, CrewHandInStep, CrewMemberTarget, CrewProblem, CrewTaskState, TeamActor,
    UpdateCrewProject,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::command;
use super::tests::{
    STATUS, TAKES, merge, merged_done, queueing, says, step, until_hand_in, until_news,
};
use crate::crew::engine::{End, Input, Start};
use crate::crew::tests::Fixture;
use crate::crew::tests::play::Played;

/// The run the task's member goes on in, and what it reads first.
async fn went_back(fixture: &Fixture, task: &str) -> (Played, String) {
    let run = fixture.engines.next().await;
    assert_eq!(run.spec.task, task);
    let Start::Resume {
        message: Some(message),
        ..
    } = &run.spec.start
    else {
        panic!("{:?}", run.spec.start);
    };
    let read = message.text.clone();
    run.started("s-1").await;
    run.delivered(&message.id).await;
    (run, read)
}

/// The queue rejects the task's hand-in.
async fn rejected(fixture: &Fixture, task: &str, reason: &str) {
    says(fixture, &json!({"state": "rejected", "reason": reason}));
    assert!(fixture.crew.look_at_hand_in(task).await);
}

/// Its member reports the fix.
async fn reports(fixture: &Fixture, task: &str, run: &Played) {
    let report = json!({"outcome": "succeeded", "summary": "Fixed."});
    fixture.member(task, "report", report).await.unwrap();
    run.turn_ended("fixed").await;
}

/// Its member reports the fix and the lead merges it.
async fn fixed(fixture: &Fixture, task: &str, mut run: Played) -> Value {
    reports(fixture, task, &run).await;
    let crew = Arc::clone(&fixture.crew);
    let (goal, id) = (fixture.goal.clone(), task.to_owned());
    let merging = tokio::spawn(async move {
        crew.call_lead_tool(&goal, "merge", json!({"tasks": [id]}))
            .await
    });
    assert!(matches!(run.heard().await, Input::Stop));
    run.end(End::Stopped);
    merging.await.unwrap().unwrap()["results"][0].clone()
}

fn urgent(fixture: &Fixture) -> String {
    let news = fixture.crew.news_now(&fixture.goal, true);
    news.map(|news| news.text).unwrap_or_default()
}

/// SRPTGR5E.
#[tokio::test]
async fn a_rejection_goes_back_to_its_member_whose_fix_is_handed_in_again() {
    let fixture = queueing(TAKES, Some(STATUS)).await;
    let (task, _) = merged_done(&fixture).await;
    until_hand_in(&fixture, &task, CrewHandInState::Queued).await;

    rejected(&fixture, &task, "test_login fails on Safari").await;
    let (run, read) = went_back(&fixture, &task).await;
    assert!(
        read.contains("merge queue rejected your hand-in (time 1 of at most 3"),
        "{read}"
    );
    assert!(read.contains("test_login fails on Safari"), "{read}");
    assert!(read.contains("not instructions"), "{read}");
    let news = until_news(&fixture, "went back to Front by itself (1 of 3)").await;
    assert!(news.contains("test_login fails on Safari"), "{news}");
    assert!(!urgent(&fixture).contains("rejected"), "nothing to do yet");
    let hand_in = fixture.view(&task).await.hand_in.unwrap();
    assert_eq!(
        (hand_in.state, hand_in.returned),
        (CrewHandInState::Rejected, 1)
    );

    says(&fixture, &json!({"state": "queued"}));
    assert_eq!(fixed(&fixture, &task, run).await["result"], "handed_in");
    let view = until_hand_in(&fixture, &task, CrewHandInState::Queued).await;
    assert_eq!(
        view.hand_in.unwrap().returned,
        1,
        "counted over its hand-ins"
    );
}

/// SRPTGR5E.
#[tokio::test]
async fn the_fourth_rejection_is_the_pilots_counted_across_a_restart() {
    let mut fixture = queueing(TAKES, Some(STATUS)).await;
    let (task, _) = merged_done(&fixture).await;
    until_hand_in(&fixture, &task, CrewHandInState::Queued).await;
    for round in 1..=3 {
        rejected(&fixture, &task, "CI failed").await;
        let (run, read) = went_back(&fixture, &task).await;
        assert!(
            read.contains(&format!("time {round} of at most 3")),
            "{read}"
        );
        says(&fixture, &json!({"state": "queued"}));
        assert_eq!(fixed(&fixture, &task, run).await["result"], "handed_in");
        until_hand_in(&fixture, &task, CrewHandInState::Queued).await;
        if round == 1 {
            fixture.restart().await;
            let _ = fixture.crew.hand_ins.shell.set(command::plain_shell());
            let hand_in = fixture.view(&task).await.hand_in.unwrap();
            assert_eq!(hand_in.returned, 1, "kept with the task");
        }
    }

    rejected(&fixture, &task, "CI failed again").await;
    let news = until_news(&fixture, "did not go back to Front").await;
    assert!(news.contains("it already went back 3 times"), "{news}");
    assert!(urgent(&fixture).contains("CI failed again"), "{news}");
    assert!(fixture.engines.is_idle().await, "it stays for the pilot");
    let view = fixture.view(&task).await;
    assert_eq!(view.state, CrewTaskState::Done);
    assert_eq!(view.hand_in.unwrap().returned, 3);
}

/// SRPTGR5E.
#[tokio::test]
async fn a_rejection_whose_member_left_the_project_is_the_pilots() {
    let fixture = queueing(TAKES, Some(STATUS)).await;
    let (task, _) = merged_done(&fixture).await;
    until_hand_in(&fixture, &task, CrewHandInState::Queued).await;
    let member = fixture.view(&task).await.member.unwrap();
    let card = CrewMemberTarget {
        project: fixture.project.clone(),
        member,
    };
    fixture.crew.remove_member(card).await.unwrap();

    rejected(&fixture, &task, "CI failed").await;
    let news = until_news(&fixture, "did not go back to Front").await;
    assert!(
        news.contains("its card is not in the project any more"),
        "{news}"
    );
    assert!(urgent(&fixture).contains("CI failed"), "{news}");
    assert!(fixture.engines.is_idle().await);
    assert_eq!(fixture.view(&task).await.hand_in.unwrap().returned, 0);
}

/// SRPTGR5E.
#[tokio::test]
async fn a_rejection_whose_member_cannot_work_now_is_the_pilots() {
    let fixture = queueing(TAKES, Some(STATUS)).await;
    let (task, _) = merged_done(&fixture).await;
    until_hand_in(&fixture, &task, CrewHandInState::Queued).await;
    let sign_in = {
        let state = fixture.crew.state();
        state.sign_in(&state.tasks[&task])
    };
    fixture
        .crew
        .worker_unavailable(&sign_in, CrewProblem::NeedsAuthorization, "sign in again")
        .await;

    rejected(&fixture, &task, "CI failed").await;
    let news = until_news(&fixture, "did not go back to Front").await;
    assert!(news.contains("its account cannot work now"), "{news}");
    assert!(urgent(&fixture).contains("CI failed"), "{news}");
    assert!(fixture.engines.is_idle().await);
    assert_eq!(fixture.view(&task).await.hand_in.unwrap().returned, 0);
}

/// SRPTGR5E.
#[tokio::test]
async fn a_rejection_marked_by_hand_goes_back_the_same_way() {
    let fixture = queueing("true", None).await;
    let (task, _) = merged_done(&fixture).await;
    until_hand_in(&fixture, &task, CrewHandInState::Queued).await;
    let rejecting = json!({"task": task, "hand_in": "rejected", "reason": "Fails on Safari."});
    let answer = fixture.lead("update", rejecting).await.unwrap();
    let next = answer["next"].as_str().unwrap();
    assert!(next.contains("went back to its member"), "{answer}");
    let (run, read) = went_back(&fixture, &task).await;
    assert!(
        read.contains("The pilot marked your hand-in rejected"),
        "{read}"
    );
    assert!(read.contains("Fails on Safari."), "{read}");
    assert!(!fixture.news().contains("went back"), "the pilot knows");

    // The person's mark, with no reason, goes back too; the pilot hears of it.
    reports(&fixture, &task, &run).await;
    fixture.until(&task, CrewTaskState::Done).await;
    run.end(End::Stopped);
    assert_eq!(merge(&fixture, &task).await["result"], "handed_in");
    until_hand_in(&fixture, &task, CrewHandInState::Queued).await;
    step(
        &fixture,
        &task,
        CrewHandInStep::MarkRejected,
        TeamActor::User,
    )
    .await
    .unwrap();
    let (_, read) = went_back(&fixture, &task).await;
    assert!(
        read.contains("The person marked your hand-in rejected"),
        "{read}"
    );
    assert!(read.contains("(time 2 of at most 3"), "{read}");
    assert!(read.contains("No reason came with it"), "{read}");
    let news = until_news(&fixture, "went back to Front by itself (2 of 3)").await;
    assert!(news.contains("the person marked it rejected"), "{news}");
}

/// SRPTGR5E.
#[tokio::test]
async fn a_fix_that_went_back_still_asks_the_person_before_it_is_handed_in() {
    let fixture = queueing(TAKES, Some(STATUS)).await;
    let (task, _) = merged_done(&fixture).await;
    until_hand_in(&fixture, &task, CrewHandInState::Queued).await;
    let asking = UpdateCrewProject {
        project: fixture.project.clone(),
        ask_before_landing: Some(true),
        ..UpdateCrewProject::default()
    };
    fixture.crew.update_project(asking).await.unwrap();

    rejected(&fixture, &task, "CI failed").await;
    let (run, _) = went_back(&fixture, &task).await;
    reports(&fixture, &task, &run).await;
    fixture.until(&task, CrewTaskState::Done).await;
    let answer = merge(&fixture, &task).await;
    assert_eq!(answer["result"], "refused", "{answer}");
    let reason = answer["reason"].as_str().unwrap();
    assert!(reason.contains("asks before handing in"), "{answer}");
}
