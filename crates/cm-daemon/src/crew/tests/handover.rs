//! A goal's handover page: where the goal stands, from the crew's own state.

use std::sync::Arc;

use cm_proto::{AnswerCrewAsk, CrewTask, CrewTaskState, CrewWaitReason};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::fixture;
use crate::crew::engine::{End, Input};
use crate::crew::git::{Cleaned, Merged};

fn ids(tasks: &[CrewTask]) -> Vec<String> {
    tasks.iter().map(|task| task.id.clone()).collect()
}

/// Each of `parts`, in order, in `text`.
fn in_order(text: &str, parts: &[String]) {
    let mut from = 0;
    for words in parts {
        let found = text[from..].find(words.as_str());
        assert!(found.is_some(), "{words:?} after {from}: {text}");
        from += found.unwrap_or_default();
    }
}

#[tokio::test(start_paused = true)]
async fn the_page_says_what_the_goal_stands_on_and_what_was_settled_today() {
    let fixture = fixture().await;
    let (merged, run) = fixture.playing("Front").await;
    fixture
        .member(
            &merged,
            "report",
            json!({"outcome": "succeeded", "summary": "x"}),
        )
        .await
        .unwrap();
    run.turn_ended("bye").await;
    fixture.until(&merged, CrewTaskState::Done).await;
    *fixture.places.merges.lock().unwrap() = vec![Ok(Merged::Done {
        commit: "c".repeat(40),
        cleaned: Cleaned::GONE,
    })];
    let crew = Arc::clone(&fixture.crew);
    let (goal, id) = (fixture.goal.clone(), merged.clone());
    let merging = tokio::spawn(async move {
        crew.call_lead_tool(&goal, "merge", json!({"tasks": [id]}))
            .await
    });
    let mut run = run;
    assert!(matches!(run.heard().await, Input::Stop));
    run.end(End::Stopped);
    let answer = merging.await.unwrap().unwrap();
    assert_eq!(answer["results"][0]["result"], "merged");

    let (done, done_run) = fixture.playing("Front").await;
    let report = json!({"outcome": "succeeded", "summary": "y"});
    fixture.member(&done, "report", report).await.unwrap();
    done_run.turn_ended("bye").await;
    fixture.until(&done, CrewTaskState::Done).await;
    let (working, _run) = fixture.playing("Codex").await;
    let question = json!({"question": "Which way?", "options": ["Left", "Right"]});
    fixture.lead("ask_user", question).await.unwrap();
    let timer = json!({"after_minutes": 30, "label": "look at the deploy"});
    fixture.lead("watch", timer).await.unwrap();

    let page = fixture.crew.handover(&fixture.goal).await.unwrap();
    assert_eq!(ids(&page.tasks), [working.clone(), done.clone()]);
    let merges: Vec<&str> = page
        .merged
        .iter()
        .map(|merge| merge.task.as_str())
        .collect();
    assert_eq!(merges, [merged.as_str()]);
    assert_eq!((page.asks.len(), page.watches.len()), (1, 1));
    assert!(page.answered.is_empty() && page.notes.is_empty() && page.planned.is_none());
    let text = fixture.crew.handover_text(&fixture.goal).await;
    // What waits for the lead comes before what goes on by itself.
    let order = [
        format!("Tasks done, not closed:\n- {done} "),
        "Waiting for the person:\n- you asked with ask_user".to_owned(),
        "Which way?".to_owned(),
        format!("Tasks at work:\n- {working} "),
        "You watch (timers too):".to_owned(),
        "look at the deploy".to_owned(),
        format!("Merged today:\n- {merged} "),
    ];
    in_order(&text, &order);

    let answered = AnswerCrewAsk {
        goal: fixture.goal.clone(),
        ask: page.asks[0].id.clone(),
        answer: "Left".into(),
    };
    fixture.crew.answer_ask(answered).await.unwrap();
    let page = fixture.crew.handover(&fixture.goal).await.unwrap();
    assert!(page.asks.is_empty());
    let settled: Vec<(&str, Option<&str>)> = page
        .answered
        .iter()
        .map(|answer| (answer.text.as_str(), answer.answer.as_deref()))
        .collect();
    assert_eq!(settled, [("Which way?", Some("Left"))]);
    let text = fixture.crew.handover_text(&fixture.goal).await;
    assert!(
        text.contains("The person answered today:\n- your question “Which way?”: answered “Left”"),
        "{text}"
    );
    assert!(fixture.crew.handover("oxyz99").await.is_err());
    assert_eq!(fixture.crew.handover_text("oxyz99").await, "");
}

/// 09JFB2J1, SRPTGR5E: of each task, what it asks, came to and said last, and what its members
/// wait for.
#[tokio::test(start_paused = true)]
async fn the_page_tells_what_each_task_asks_came_to_and_waits_for() {
    let fixture = fixture().await;
    fixture.places.use_folder(&fixture.repo);
    let folder = |task: &str| std::fs::create_dir_all(fixture.repo.join(task)).unwrap();
    let (asking, asked) = fixture.playing("Codex").await;
    folder(&asking);
    let question = json!({"question": "Which font?", "options": ["Inter", "System"]});
    fixture.member(&asking, "ask", question).await.unwrap();
    asked.turn_ended("I need the font before I go on.").await;
    fixture.until(&asking, CrewTaskState::Asking).await;
    let (waiting, waits) = fixture.playing("Front").await;
    folder(&waiting);
    let wait = json!({"after_minutes": 30, "note": "Look at the deploy again."});
    fixture.member(&waiting, "wait", wait).await.unwrap();
    waits.turn_ended("Waiting for the deploy.").await;
    fixture
        .until_that(&waiting, |view| {
            view.wait
                .as_ref()
                .is_some_and(|wait| wait.reason == CrewWaitReason::Condition)
        })
        .await;
    let (done, reported) = fixture.playing("Codex").await;
    folder(&done);
    let report = json!({"standing": "done", "conclusion": "Login works; tests pass."});
    fixture.member(&done, "report", report).await.unwrap();
    reported.turn_ended("All set.").await;
    fixture.until(&done, CrewTaskState::Done).await;

    let page = fixture.crew.handover(&fixture.goal).await.unwrap();
    assert!(page.watches.is_empty());
    let watched: Vec<Option<&str>> = page.waits.iter().map(|wait| wait.task.as_deref()).collect();
    assert_eq!(watched, [Some(waiting.as_str())]);
    let asked = fixture.view(&asking).await.question.unwrap().id;
    let text = fixture.crew.handover_text(&fixture.goal).await;
    in_order(
        &text,
        &[
            format!("Tasks that ask:\n- {asking} "),
            format!("\n  question {asked}: “Which font?” (options: Inter / System)"),
            "\n  its member said last: “I need the font before I go on.”".to_owned(),
            format!("Tasks done, not closed:\n- {done} "),
            "\n  conclusion: “Login works; tests pass.”".to_owned(),
            "\n  its member said last: “All set.”".to_owned(),
            format!("Tasks waiting:\n- {waiting} "),
            "Members wait:\n- ".to_owned(),
            format!(" of {waiting}: for the time "),
            "; its note: “Look at the deploy again.”".to_owned(),
        ],
    );
    assert!(text.len() <= 15 * 1024, "{}", text.len());
}
