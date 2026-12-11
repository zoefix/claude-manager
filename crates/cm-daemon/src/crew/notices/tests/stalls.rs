//! Turns that get nowhere, told to the pilot once a stall.

use std::time::Duration;

use cm_proto::{CrewPostKind, CrewReview, CrewTaskState};
use jiff::Timestamp;
use pretty_assertions::assert_eq;
use serde_json::json;

use crate::crew::notices::Turned;
use crate::crew::tests::play::Played;
use crate::crew::tests::{Fixture, fixture};
use crate::crew::threads::NewPost;

/// Sends the working task a message it reads when its turn ends, and ends the turn without a
/// report: the message makes it go on.
async fn idle_turn(fixture: &Fixture, task: &str, run: &mut Played) {
    fixture
        .lead("send", json!({"task": task, "text": "Go on."}))
        .await
        .unwrap();
    run.turn_ended("Still reading.").await;
    run.message().await;
}

/// Waits until the pilot's news holds `words`, or for a while when `is_there` is false.
async fn news_has(fixture: &Fixture, words: &str, is_there: bool) -> bool {
    for _ in 0..200 {
        if fixture.news().contains(words) {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    if is_there {
        panic!("no news with {words}: {}", fixture.news());
    }
    false
}

#[tokio::test(start_paused = true)]
async fn turns_that_get_nowhere_tell_the_pilot_once_a_stall() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Codex").await;
    let stalled = format!("({task}) without changing a file");
    // Its run's start is where it starts from.
    for _ in 0..2 {
        idle_turn(&fixture, &task, &mut run).await;
    }
    assert!(!news_has(&fixture, &stalled, false).await, "not yet");
    idle_turn(&fixture, &task, &mut run).await;
    assert!(news_has(&fixture, &stalled, true).await);
    // It wakes the pilot, with what else came within a few seconds.
    tokio::time::sleep(std::time::Duration::from_secs(4)).await;
    assert!(fixture.leads.woken.lock().unwrap().contains(&fixture.goal));
    fixture.read_news().await;

    // Once a stall.
    idle_turn(&fixture, &task, &mut run).await;
    assert!(!news_has(&fixture, &stalled, false).await);

    // A changed file starts the count again.
    fixture
        .places
        .marks
        .lock()
        .unwrap()
        .insert(task.clone(), "moved".into());
    idle_turn(&fixture, &task, &mut run).await;
    for _ in 0..2 {
        idle_turn(&fixture, &task, &mut run).await;
    }
    assert!(!news_has(&fixture, &stalled, false).await);
    idle_turn(&fixture, &task, &mut run).await;
    assert!(news_has(&fixture, &stalled, true).await, "a new stall");
}

#[tokio::test(start_paused = true)]
async fn turns_that_end_while_all_is_paused_do_not_count() {
    let fixture = fixture().await;
    let (task, _run) = fixture.playing("Codex").await;
    fixture.crew.state().paused = Some(Timestamp::now());
    for _ in 0..5 {
        fixture.crew.notice_turn(&task, Some(Turned::Went));
    }
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert_eq!(fixture.crew.idle_turns(&task), Some(0));
    fixture.crew.state().paused = None;
    for turned in [Some(Turned::Went), None] {
        fixture.crew.notice_turn(&task, turned);
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert_eq!(
        fixture.crew.idle_turns(&task),
        Some(1),
        "a turn that does not go on"
    );
}

/// Says turns to the count directly, each read before the next.
async fn turns(fixture: &Fixture, task: &str, count: usize) {
    for _ in 0..count {
        fixture.crew.notice_turn(task, Some(Turned::Went));
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_worktree_git_cannot_read_counts_no_turn() {
    let fixture = fixture().await;
    let (task, _run) = fixture.playing("Codex").await;
    tokio::time::sleep(Duration::from_millis(20)).await;
    fixture
        .places
        .marks
        .lock()
        .unwrap()
        .insert(task.clone(), "!unread".into());
    turns(&fixture, &task, 5).await;
    assert_eq!(fixture.crew.idle_turns(&task), Some(0));
}

#[tokio::test(start_paused = true)]
async fn a_post_on_the_board_is_progress() {
    let fixture = fixture().await;
    let (task, _run) = fixture.playing("Codex").await;
    let other = fixture
        .start_with("Front", json!({"title": "Other", "depends_on": [task]}))
        .await;
    turns(&fixture, &task, 2).await;
    assert_eq!(fixture.crew.idle_turns(&task), Some(2));
    let warning = NewPost {
        kind: CrewPostKind::Warning,
        text: "The schema changes.".into(),
        to: vec![other],
        is_to_lead: false,
        is_to_all: false,
        paths: Vec::new(),
        thread: None,
    };
    fixture.crew.board_post(&task, warning).await.unwrap();
    turns(&fixture, &task, 1).await;
    assert_eq!(fixture.crew.idle_turns(&task), Some(0));
}

#[tokio::test(start_paused = true)]
async fn asking_turns_reviews_and_another_member_count_nothing() {
    let fixture = fixture().await;
    let (task, _run) = fixture.playing("Codex").await;
    turns(&fixture, &task, 2).await;
    assert_eq!(fixture.crew.idle_turns(&task), Some(2));

    let set_state = |state| {
        fixture.crew.state().tasks.get_mut(&task).unwrap().state = state;
    };
    set_state(CrewTaskState::Asking);
    turns(&fixture, &task, 3).await;
    assert_eq!(fixture.crew.idle_turns(&task), Some(2), "it asks");
    set_state(CrewTaskState::Working);

    fixture.crew.state().tasks.get_mut(&task).unwrap().review = Some(CrewReview {
        of: "tzzzzz".into(),
        round: 1,
        verdict: None,
        is_sent_back: false,
    });
    turns(&fixture, &task, 3).await;
    assert_eq!(
        fixture.crew.idle_turns(&task),
        Some(2),
        "a review changes nothing"
    );
    fixture.crew.state().tasks.get_mut(&task).unwrap().review = None;

    fixture.crew.started_over(&task);
    assert_eq!(
        fixture.crew.idle_turns(&task),
        None,
        "handed to another member"
    );
    fixture.crew.state().tasks.get_mut(&task).unwrap().member = Some("mother".into());
    turns(&fixture, &task, 1).await;
    assert_eq!(
        fixture.crew.idle_turns(&task),
        Some(0),
        "another card starts anew"
    );
}
