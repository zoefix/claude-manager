//! The board's own delivery class with real runs: next step or turn end, never letting a parked
//! task go on, never ending what it waits for, and what blocks a report and a merge.

use cm_proto::{CrewPostKind, CrewPostStage, CrewSpeaker, CrewTaskState, CrewThreadState};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::{digest, post, posted, report, state_of};
use crate::crew::board::Stage;
use crate::crew::engine::Input;
use crate::crew::tests::fixture;
use crate::crew::threads::{DIGEST_HEADER, ReadWhen};

#[tokio::test(start_paused = true)]
async fn a_member_that_reads_while_it_works_reads_a_question_at_its_next_step() {
    let fixture = fixture().await;
    let (asker, _codex) = fixture.playing("Codex").await;
    let (asked, mut front) = fixture.playing("Front").await;
    let sent = posted(
        &fixture,
        &asker,
        post(
            CrewPostKind::Question,
            "Which field holds the email?",
            &[&asked],
        ),
    )
    .await;
    assert_eq!(sent.reached.len(), 1);
    assert_eq!(sent.reached[0].task.as_deref(), Some(asked.as_str()));
    assert_eq!(sent.reached[0].when, ReadWhen::NextStep);
    assert_eq!(sent.thread.state, CrewThreadState::Open);

    let Input::Message { message, interrupt } = front.heard().await else {
        panic!("a message");
    };
    assert!(!interrupt);
    assert_eq!(message.from, CrewSpeaker::Member);
    assert!(message.text.starts_with(DIGEST_HEADER), "{}", message.text);
    assert!(message.text.contains("Which field holds the email?"));
    let view = fixture.view(&asked).await;
    assert_eq!(view.unread, 0, "the digest is not a message");
    assert_eq!(view.board.as_ref().map(|board| board.owed), Some(1));
    assert_eq!(
        fixture.view(&asker).await.board.map(|board| board.asked),
        Some(1)
    );

    front.delivered(&message.id).await;
    let mut stage = None;
    for _ in 0..2000 {
        let thread = fixture.crew.board_thread(&sent.thread.id).await.unwrap();
        stage = Some(thread.posts[0].to[0].stage);
        if stage == Some(CrewPostStage::Read) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert_eq!(stage, Some(CrewPostStage::Read));
    assert!(digest(&fixture, &asked).is_none());
    assert_eq!(fixture.news(), "", "nothing went to the pilot");
}

#[tokio::test(start_paused = true)]
async fn one_that_cannot_read_while_it_works_reads_as_its_turn_ends_and_that_turn_counts() {
    let fixture = fixture().await;
    let (asker, _front) = fixture.playing("Front").await;
    let (asked, mut codex) = fixture.playing("Codex").await;
    let sent = posted(
        &fixture,
        &asker,
        post(CrewPostKind::Warning, "I renamed User::mail", &[&asked]),
    )
    .await;
    assert_eq!(sent.reached[0].when, ReadWhen::TurnEnd);
    assert!(codex.is_quiet());
    codex.turn_ended("working on it").await;
    let (_, text, _) = codex.message().await;
    assert!(text.contains("I renamed User::mail"));
    let budget = fixture.crew.budget_of(&fixture.goal).unwrap();
    assert_eq!(budget.turns, 1, "the board made it take a turn");
}

#[tokio::test(start_paused = true)]
async fn a_done_or_waiting_task_is_never_woken_and_its_wait_never_ends() {
    let fixture = fixture().await;
    let (author, _front) = fixture.playing("Front").await;
    let (done, codex) = fixture.playing("Codex").await;
    report(&fixture, &done).await;
    codex.turn_ended("done").await;
    fixture.until(&done, CrewTaskState::Done).await;

    let (waiting, other) = fixture.playing("Codex").await;
    let waits = fixture
        .member(&waiting, "wait", json!({"after_minutes": 30}))
        .await
        .unwrap();
    assert!(waits["waiting_for"].is_string(), "{waits}");
    other.turn_ended("waiting").await;
    fixture.until(&waiting, CrewTaskState::Waiting).await;

    let sent = posted(
        &fixture,
        &author,
        post(
            CrewPostKind::Warning,
            "The schema changed",
            &[&done, &waiting],
        ),
    )
    .await;
    let when: Vec<ReadWhen> = sent.reached.iter().map(|reached| reached.when).collect();
    assert_eq!(when, [ReadWhen::Later, ReadWhen::AtStart]);
    assert!(fixture.engines.is_idle().await, "nothing went on");
    assert_eq!(state_of(&fixture, &done).await, CrewTaskState::Done);
    assert_eq!(digest(&fixture, &done).unwrap().1, Stage::Later);
    let still = fixture.crew.state().tasks[&waiting].live.hold.clone();
    assert!(still.is_some(), "its wait goes on");
    assert_eq!(state_of(&fixture, &waiting).await, CrewTaskState::Waiting);
    assert!(
        !fixture.news().is_empty(),
        "the pilot hears a warning reached a done task"
    );

    // A decision is kept for later too, and holds up no merge.
    let decision = fixture
        .crew
        .lead_board_post(
            &fixture.goal,
            post(CrewPostKind::Decision, "Email, not SMS", &[&done]),
        )
        .await
        .unwrap();
    assert_eq!(decision.thread.state, CrewThreadState::Decided);
    assert!(fixture.engines.is_idle().await);
    assert!(!fixture.crew.state().tasks[&done].has_unread());
    let warnings = fixture.crew.unread_warnings(&done).await;
    assert_eq!(warnings.len(), 1, "merge lists the warning it did not read");
}

#[tokio::test(start_paused = true)]
async fn an_unread_question_holds_up_a_report_and_a_warning_does_not() {
    let fixture = fixture().await;
    let (author, _front) = fixture.playing("Front").await;
    let (asked, mut codex) = fixture.playing("Codex").await;
    posted(
        &fixture,
        &author,
        post(CrewPostKind::Warning, "Heads up", &[&asked]),
    )
    .await;
    posted(
        &fixture,
        &author,
        post(CrewPostKind::Question, "Is the API frozen?", &[&asked]),
    )
    .await;
    let notes = fixture.crew.report_notes(&asked).await;
    assert_eq!(notes.owed.len(), 1);
    assert!(notes.owed[0].text.contains("Is the API frozen?"));
    let answer = report(&fixture, &asked).await;
    assert!(
        answer["next"].as_str().unwrap().contains("not read"),
        "{answer}"
    );
    codex.turn_ended("done").await;
    let (id, text, _) = codex.message().await;
    assert!(text.contains("Is the API frozen?") && text.contains("Heads up"));
    codex.delivered(&id).await;
    codex.turn_ended("read it").await;
    fixture.until(&asked, CrewTaskState::Done).await;

    // A warning alone never holds it up.
    let (other, run) = fixture.playing("Codex").await;
    posted(
        &fixture,
        &author,
        post(CrewPostKind::Warning, "One more thing", &[&other]),
    )
    .await;
    report(&fixture, &other).await;
    run.turn_ended("done").await;
    fixture.until(&other, CrewTaskState::Done).await;
    assert_eq!(digest(&fixture, &other).unwrap().1, Stage::Later);
}

#[tokio::test(start_paused = true)]
async fn digests_and_their_stages_outlive_a_restart() {
    let mut fixture = fixture().await;
    let (author, _front) = fixture.playing("Front").await;
    let (asked, codex) = fixture.playing("Codex").await;
    report(&fixture, &asked).await;
    codex.turn_ended("done").await;
    fixture.until(&asked, CrewTaskState::Done).await;
    posted(
        &fixture,
        &author,
        post(CrewPostKind::Warning, "Kept for later", &[&asked]),
    )
    .await;
    fixture.restart().await;
    let (text, stage) = digest(&fixture, &asked).unwrap();
    assert!(text.contains("Kept for later"));
    assert_eq!(stage, Stage::Later);
    assert_eq!(
        fixture.view(&asked).await.board.map(|board| board.warnings),
        Some(1)
    );
}

#[test]
fn a_speaker_the_store_cannot_read_has_the_least_say() {
    let record = cm_store::CrewMessageRecord {
        id: "s1".into(),
        task: "taaaaa".into(),
        speaker: "boss".into(),
        text: "do it".into(),
        images: Vec::new(),
        at: jiff::Timestamp::UNIX_EPOCH,
    };
    let unread = crate::crew::messages::unread(record, CrewTaskState::Working);
    assert_eq!(unread.from, CrewSpeaker::Member);
}
