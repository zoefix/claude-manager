//! A merge of several tasks, told task by task, and what of it its lead did not hear.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::CrewTaskState;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use tokio::time::Instant;

use super::{Fixture, fixture};
use crate::crew::engine::End;
use crate::crew::tools::MERGE_BUDGET;
use crate::mcp::builtin_progress::testing::{self, Listener};
use crate::mcp::builtin_rpc::Progress;

const LATE: &str = "Your merge went on after it answered and is done now";
const LOST: &str = "Your merge is done, but its answer did not reach you";

/// Tasks done and their runs over, ready to merge.
async fn done(fixture: &Fixture, count: usize) -> Vec<String> {
    let mut done = Vec::new();
    for _ in 0..count {
        let (task, run) = fixture.playing("Codex").await;
        fixture
            .member(
                &task,
                "report",
                json!({"outcome": "succeeded", "summary": "x"}),
            )
            .await
            .unwrap();
        run.turn_ended("x").await;
        fixture.until(&task, CrewTaskState::Done).await;
        run.end(End::Stopped);
        done.push(task);
    }
    done
}

/// The lead merges `tasks`, heard by `progress`, in a task of its own.
fn merging(
    fixture: &Fixture,
    tasks: &[String],
    progress: Progress,
) -> tokio::task::JoinHandle<Result<Value, String>> {
    let (crew, goal) = (Arc::clone(&fixture.crew), fixture.goal.clone());
    let arguments = json!({"tasks": tasks});
    tokio::spawn(async move {
        crew.call_lead_tool_heard(&goal, "merge", arguments, progress)
            .await
    })
}

/// What the call told, once it told `count` things.
async fn told(listener: &mut Listener, count: usize) -> Vec<String> {
    let mut told = Vec::new();
    for _ in 0..2000 {
        told.extend(listener.told());
        if told.len() >= count {
            return told;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("it told only {told:?}");
}

/// The news of a merge that starts with `head`, up to what to do next.
async fn merge_news(fixture: &Fixture, head: &str) -> String {
    for _ in 0..2000 {
        let news = fixture.news();
        if let Some(at) = news.find(head) {
            let told = &news[at..];
            return told[..told.find("\nNext: ").unwrap_or(told.len())].to_owned();
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("no news of the merge: {}", fixture.news());
}

fn line(task: &str) -> String {
    format!("{task} “Do it”: merged as {}", "c".repeat(40))
}

fn results(answer: &Value) -> Vec<(String, String)> {
    answer["results"]
        .as_array()
        .unwrap_or_else(|| panic!("{answer}"))
        .iter()
        .map(|row| {
            let id = row["task"]["id"].as_str().unwrap_or_default();
            let result = row["result"].as_str().unwrap_or_default();
            (id.to_owned(), result.to_owned())
        })
        .collect()
}

fn merged(tasks: &[String]) -> Vec<(String, String)> {
    tasks
        .iter()
        .map(|task| (task.clone(), "merged".to_owned()))
        .collect()
}

/// JAG18CWA.
#[tokio::test(start_paused = true)]
async fn a_merge_tells_how_far_it_is_after_each_task() {
    let fixture = fixture().await;
    let tasks = done(&fixture, 3).await;
    let (progress, mut listener) = testing::progress();
    let answer = fixture
        .crew
        .call_lead_tool_heard(&fixture.goal, "merge", json!({"tasks": tasks}), progress)
        .await
        .unwrap();
    assert_eq!(results(&answer), merged(&tasks));
    assert_eq!(answer.get("pending"), None, "{answer}");
    let expected: Vec<String> = tasks
        .iter()
        .enumerate()
        .map(|(at, task)| format!("{}/3: {task} merged", at + 1))
        .collect();
    assert_eq!(listener.told(), expected);
    listener.settle(true);
    tokio::time::sleep(Duration::from_secs(10)).await;
    assert!(!fixture.news().contains("Your merge"), "{}", fixture.news());
}

/// JAG18CWA.
#[tokio::test(start_paused = true)]
async fn a_long_merge_answers_with_what_is_done_and_tells_the_rest_when_all_are() {
    let fixture = fixture().await;
    let tasks = done(&fixture, 3).await;
    let gate = fixture.places.close_gate();
    gate.add_permits(1);
    let (progress, mut listener) = testing::progress();
    let began = Instant::now();
    let answer = merging(&fixture, &tasks, progress).await.unwrap().unwrap();
    assert_eq!(began.elapsed().as_secs(), MERGE_BUDGET.as_secs());
    assert_eq!(results(&answer), merged(&tasks[..1]));
    assert_eq!(answer["pending"], json!(tasks[1..]));
    let next = answer["next"].as_str().unwrap_or_default();
    assert!(next.contains("Do not merge them again"), "{answer}");
    assert_eq!(
        told(&mut listener, 1).await,
        [format!("1/3: {} merged", tasks[0])]
    );
    listener.settle(true);
    fixture.leads.woken.lock().unwrap().clear();
    gate.add_permits(10);
    let news = merge_news(&fixture, LATE).await;
    assert!(
        news.contains("merged: 2 of the 2 tasks it was still merging."),
        "{news}"
    );
    assert!(!news.contains(&line(&tasks[0])), "{news}");
    for task in &tasks[1..] {
        assert!(news.contains(&line(task)), "{news}");
    }
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(fixture.leads.woken.lock().unwrap().contains(&fixture.goal));
    for task in &tasks {
        assert_eq!(fixture.view(task).await.state, CrewTaskState::Closed);
    }
}

/// JAG18CWA.
#[tokio::test(start_paused = true)]
async fn a_merge_whose_answer_did_not_get_out_tells_all_of_it() {
    let fixture = fixture().await;
    let tasks = done(&fixture, 2).await;
    let (progress, listener) = testing::progress();
    let answer = merging(&fixture, &tasks, progress).await.unwrap().unwrap();
    assert_eq!(results(&answer), merged(&tasks));
    listener.settle(false);
    let news = merge_news(&fixture, LOST).await;
    assert!(news.contains("merged: 2 of its 2 tasks."), "{news}");
    for task in &tasks {
        assert!(news.contains(&line(task)), "{news}");
    }
}

/// JAG18CWA.
#[tokio::test(start_paused = true)]
async fn a_long_merge_whose_first_answer_was_lost_tells_every_task() {
    let fixture = fixture().await;
    let tasks = done(&fixture, 2).await;
    let gate = fixture.places.close_gate();
    gate.add_permits(1);
    let (progress, listener) = testing::progress();
    let answer = merging(&fixture, &tasks, progress).await.unwrap().unwrap();
    assert_eq!(answer["pending"], json!(tasks[1..]));
    listener.settle(false);
    gate.add_permits(10);
    let news = merge_news(&fixture, LOST).await;
    assert!(news.contains("merged: 2 of its 2 tasks."), "{news}");
    for task in &tasks {
        assert!(news.contains(&line(task)), "{news}");
    }
}

/// JAG18CWA.
#[tokio::test(start_paused = true)]
async fn a_merge_that_fails_inside_names_what_was_merged_and_what_was_not() {
    let fixture = fixture().await;
    let tasks = done(&fixture, 3).await;
    let gate = fixture.places.close_gate();
    gate.add_permits(1);
    let (progress, mut listener) = testing::progress();
    let call = merging(&fixture, &tasks, progress);
    told(&mut listener, 1).await;
    // The merge waiting at a closed gate fails as nothing outside Claude Manager would.
    gate.close();
    let answer = call.await.unwrap().unwrap();
    assert_eq!(results(&answer), merged(&tasks[..1]));
    assert_eq!(answer["unfinished"], json!(tasks[1..]));
    assert_eq!(answer.get("pending"), None, "{answer}");
}
