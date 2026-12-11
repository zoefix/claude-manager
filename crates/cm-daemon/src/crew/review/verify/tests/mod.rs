// The fixture runs git and Mac paths.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod flow;
mod restart;
mod rounds;
mod start;

use cm_proto::{CrewTaskState, CrewVerification, CrewVerifyState};
use serde_json::{Value, json};

use crate::crew::engine::{End, Start};
use crate::crew::tests::Fixture;
use crate::crew::tests::play::Played;

fn done(conclusion: &str) -> Value {
    json!({"standing": "done", "conclusion": conclusion})
}

fn verdict(verdict: &str, comments: Value) -> Value {
    json!({"standing": "done", "conclusion": "Looked.", "verdict": verdict, "comments": comments})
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

/// A task of Front to be verified by Codex, playing.
async fn authored(fixture: &Fixture) -> (String, Played) {
    verifier(fixture, "Codex").await;
    let author = fixture
        .start_with("Front", json!({"verify": "Codex"}))
        .await;
    let run = fixture.engines.next().await;
    run.started("s-1").await;
    (author, run)
}

/// A task of Front, verified by Codex, done; its review, playing.
async fn verified(fixture: &Fixture) -> (String, String, Played) {
    let (author, run) = authored(fixture).await;
    finish(fixture, &author, run, "Built it.").await;
    let look = fixture.engines.next().await;
    let review = look.spec.task.clone();
    look.started("s-2").await;
    (author, review, look)
}

/// The next run of `task`, which reads the message it goes on with; that message.
async fn resumed(fixture: &Fixture, task: &str) -> (Played, String) {
    let run = fixture.engines.next().await;
    assert_eq!(run.spec.task, task);
    run.started("s-9").await;
    let mut text = String::new();
    if let Start::Resume {
        message: Some(message),
        ..
    } = &run.spec.start
    {
        text.clone_from(&message.text);
        run.delivered(&message.id).await;
    }
    (run, text)
}

/// Both of Codex's seats taken; their runs.
async fn busy(fixture: &Fixture) -> [(String, Played); 2] {
    [
        fixture.playing("Codex").await,
        fixture.playing("Codex").await,
    ]
}

/// Every news 駕駛員 has, read.
async fn all_news(fixture: &Fixture) -> String {
    let mut news = String::new();
    loop {
        let told = fixture.read_news().await;
        if told.is_empty() {
            return news;
        }
        news.push_str(&told);
    }
}

async fn merged(fixture: &Fixture, task: &str) -> Value {
    let merged = fixture
        .lead("merge", json!({"tasks": [task]}))
        .await
        .unwrap();
    merged["results"][0].clone()
}

#[test]
fn a_merge_that_waits_for_a_verifier_is_said_as_the_app_reads_it() {
    let notes = crate::crew::git::merge_notes();
    assert_eq!(crate::crew::review::VERIFYING, notes["verifying"]);
}
