//! `wait{answer}`, answers, and questions that go up to 駕駛員.

use cm_proto::{
    CrewCondition, CrewPassUp, CrewPostKind, CrewSettleTo, CrewTaskState, CrewThreadState,
};
use jiff::{SignedDuration, Timestamp};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::{answer, post, posted, report, run_of, state_of, without_run};
use crate::crew::engine::Start;
use crate::crew::tests::fixture;
use crate::crew::threads::{ReadWhen, Settler};

#[tokio::test(start_paused = true)]
async fn a_member_waits_for_its_answer_and_goes_on_with_it() {
    let fixture = fixture().await;
    let (asker, codex) = fixture.playing("Codex").await;
    let (asked, mut front) = fixture.playing("Front").await;
    let question = posted(
        &fixture,
        &asker,
        post(CrewPostKind::Question, "Which table?", &[&asked]),
    )
    .await;
    let waits = fixture
        .member(&asker, "wait", json!({"answer": question.thread.id}))
        .await
        .unwrap();
    assert!(
        waits["waiting_for"].as_str().unwrap().contains("answer"),
        "{waits}"
    );
    codex.turn_ended("waiting").await;
    let view = fixture.until(&asker, CrewTaskState::Waiting).await;
    let wait = fixture.crew.state().tasks[&asker]
        .live
        .hold
        .clone()
        .unwrap();
    assert_eq!(
        wait.condition,
        CrewCondition::Answer {
            thread: question.thread.id.clone(),
            from: Some(asked.clone()),
        }
    );
    assert_eq!(view.state, CrewTaskState::Waiting);

    // Another post to it does not wake it.
    posted(
        &fixture,
        &asked,
        post(CrewPostKind::Warning, "Meanwhile: users moved", &[&asker]),
    )
    .await;
    assert_eq!(state_of(&fixture, &asker).await, CrewTaskState::Waiting);

    let (id, _, _) = front.message().await;
    front.delivered(&id).await;
    without_run(&fixture, &asker, codex).await;
    let answered = posted(&fixture, &asked, answer(&question.thread.id, "accounts")).await;
    assert_eq!(answered.reached[0].when, ReadWhen::GoesOn);
    assert_eq!(answered.thread.state, CrewThreadState::Answered);
    let run = fixture.engines.next().await;
    assert_eq!(run.spec.task, asker);
    let Start::Resume {
        message: Some(message),
        ..
    } = &run.spec.start
    else {
        panic!("it goes on in its conversation: {:?}", run.spec.start);
    };
    // A teammate's answer comes as the board's words, never as the pilot's.
    assert_eq!(message.from, cm_proto::CrewSpeaker::Member);
    assert!(
        message
            .text
            .starts_with(crate::crew::threads::DIGEST_HEADER)
    );
    assert!(message.text.contains("The answer you waited for came"));
    assert!(message.text.contains("accounts"));
    assert_eq!(
        message
            .text
            .lines()
            .filter(|line| line.starts_with("<<<post "))
            .count(),
        1
    );
    assert_eq!(fixture.crew.budget_of(&fixture.goal).unwrap().turns, 1);
}

#[tokio::test(start_paused = true)]
async fn an_answer_already_there_is_given_at_once_and_one_that_owes_cannot_wait() {
    let fixture = fixture().await;
    let (asker, _codex) = fixture.playing("Codex").await;
    let (asked, _front) = fixture.playing("Front").await;
    let question = posted(
        &fixture,
        &asker,
        post(CrewPostKind::Question, "Which table?", &[&asked]),
    )
    .await;
    // The one asked owes an answer: it cannot wait for its own question's.
    let its_own = posted(
        &fixture,
        &asked,
        post(CrewPostKind::Question, "And which column?", &[&asker]),
    )
    .await;
    let refused = fixture
        .member(&asked, "wait", json!({"answer": its_own.thread.id}))
        .await
        .unwrap_err();
    assert!(
        refused.contains("answer the questions asked of you first"),
        "{refused}"
    );
    // Nor for one that is not its own.
    let refused = fixture
        .member(&asked, "wait", json!({"answer": question.post}))
        .await
        .unwrap_err();
    assert!(refused.contains("a question of your own"), "{refused}");

    posted(&fixture, &asked, answer(&question.thread.id, "accounts")).await;
    let answered = fixture
        .member(&asker, "wait", json!({"answer": question.post}))
        .await
        .unwrap();
    assert_eq!(answered["answered"], true, "{answered}");
    assert!(
        answered["answers"][0]["text"]
            .as_str()
            .unwrap()
            .contains("accounts")
    );
    assert_eq!(state_of(&fixture, &asker).await, CrewTaskState::Working);
}

#[tokio::test(start_paused = true)]
async fn a_wait_for_an_answer_outlives_a_restart() {
    let mut fixture = fixture().await;
    let (asker, codex) = fixture.playing("Codex").await;
    let (asked, _front) = fixture.playing("Front").await;
    let question = posted(
        &fixture,
        &asker,
        post(CrewPostKind::Question, "Which table?", &[&asked]),
    )
    .await;
    fixture
        .member(
            &asker,
            "wait",
            json!({"answer": question.thread.id, "hours": 2}),
        )
        .await
        .unwrap();
    codex.turn_ended("waiting").await;
    fixture.until(&asker, CrewTaskState::Waiting).await;
    fixture.restart().await;
    let hold = fixture.crew.state().tasks[&asker].live.hold.clone();
    assert!(hold.is_some(), "it still waits");
    posted(&fixture, &asked, answer(&question.thread.id, "accounts")).await;
    // Front goes on after the restart too; the asker goes on with its answer.
    let (run, _others) = run_of(&fixture, &asker).await;
    assert_eq!(run.spec.task, asker);
}

#[tokio::test(start_paused = true)]
async fn a_question_nobody_answers_in_30_working_minutes_goes_to_the_pilot_once() {
    let fixture = fixture().await;
    let (asker, _codex) = fixture.playing("Codex").await;
    let (asked, _front) = fixture.playing("Front").await;
    let question = posted(
        &fixture,
        &asker,
        post(CrewPostKind::Question, "Which table?", &[&asked]),
    )
    .await;
    let now = Timestamp::now();
    let at = |minutes| now.checked_add(SignedDuration::from_mins(minutes)).unwrap();
    // Looked at every 5 minutes; the time runs only while it works and nothing is paused.
    let look = |minutes| fixture.crew.check_dues(at(minutes));
    for minutes in [0, 5, 10] {
        look(minutes).await;
    }
    fixture.crew.state().paused = Some(now);
    for minutes in [15, 20, 25] {
        look(minutes).await;
    }
    fixture.crew.state().paused = None;
    for minutes in [30, 35, 40] {
        look(minutes).await;
    }
    assert_eq!(fixture.news(), "", "not yet: 25 working minutes");
    // A long gap, such as a daemon that was down, counts 5 minutes at most.
    look(400).await;
    let thread = fixture
        .crew
        .board_thread(&question.thread.id)
        .await
        .unwrap();
    assert_eq!(thread.state, CrewThreadState::WithLead);
    assert_eq!(thread.passed_up, Some(CrewPassUp::Unanswered));
    assert!(!fixture.news().is_empty(), "the pilot hears");
    fixture.read_news().await;
    look(405).await;
    assert_eq!(fixture.news(), "", "once");
}

#[tokio::test(start_paused = true)]
async fn a_restart_does_not_spend_a_questions_time() {
    let mut fixture = fixture().await;
    let (asker, _codex) = fixture.playing("Codex").await;
    let (asked, _front) = fixture.playing("Front").await;
    let question = posted(
        &fixture,
        &asker,
        post(CrewPostKind::Question, "Which table?", &[&asked]),
    )
    .await;
    let now = Timestamp::now();
    let at = |minutes| now.checked_add(SignedDuration::from_mins(minutes)).unwrap();
    fixture.crew.check_dues(at(0)).await;
    fixture.crew.check_dues(at(5)).await;
    fixture.restart().await;
    // Hours later, after a start: the first look counts nothing.
    fixture.crew.check_dues(at(300)).await;
    let thread = fixture
        .crew
        .board_thread(&question.thread.id)
        .await
        .unwrap();
    assert_eq!(thread.state, CrewThreadState::Open);
}

#[tokio::test(start_paused = true)]
async fn a_stopped_recipients_questions_go_to_the_pilot_and_the_asker_waits_for_it() {
    let fixture = fixture().await;
    let (asker, codex) = fixture.playing("Codex").await;
    let (asked, _front) = fixture.playing("Front").await;
    let question = posted(
        &fixture,
        &asker,
        post(CrewPostKind::Question, "Which table?", &[&asked]),
    )
    .await;
    fixture
        .member(&asker, "wait", json!({"answer": question.thread.id}))
        .await
        .unwrap();
    codex.turn_ended("waiting").await;
    fixture.until(&asker, CrewTaskState::Waiting).await;
    without_run(&fixture, &asker, codex).await;
    fixture.lead("stop", json!({"task": asked})).await.unwrap();
    let thread = fixture
        .crew
        .board_thread(&question.thread.id)
        .await
        .unwrap();
    assert_eq!(thread.state, CrewThreadState::WithLead);
    assert_eq!(thread.passed_up, Some(CrewPassUp::Withdrawn));
    let hold = fixture.crew.state().tasks[&asker]
        .live
        .hold
        .clone()
        .unwrap();
    assert_eq!(
        hold.condition,
        CrewCondition::Answer {
            thread: question.thread.id.clone(),
            from: None,
        },
        "it waits for the pilot's answer now"
    );
    let posts = &thread.posts[0].to;
    assert!(
        posts
            .iter()
            .any(|to| to.stage == cm_proto::CrewPostStage::Withdrawn)
    );

    // The pilot answers: the asker goes on.
    let answered = fixture
        .crew
        .lead_board_post(&fixture.goal, answer(&question.thread.id, "accounts"))
        .await
        .unwrap();
    assert_eq!(answered.reached[0].when, ReadWhen::GoesOn);
    assert_eq!(fixture.engines.next().await.spec.task, asker);
}

#[tokio::test(start_paused = true)]
async fn a_question_to_a_done_task_goes_up_and_the_person_may_wake_it() {
    let fixture = fixture().await;
    let (asker, _front) = fixture.playing("Front").await;
    let (done, codex) = fixture.playing("Codex").await;
    report(&fixture, &done).await;
    codex.turn_ended("done").await;
    fixture.until(&done, CrewTaskState::Done).await;
    let question = posted(
        &fixture,
        &asker,
        post(CrewPostKind::Question, "Why this index?", &[&done]),
    )
    .await;
    assert_eq!(question.reached[0].when, ReadWhen::PassedUp);
    assert_eq!(question.thread.passed_up, Some(CrewPassUp::CannotAnswer));
    assert_eq!(question.thread.can_wake.as_deref(), Some(done.as_str()));
    assert!(fixture.engines.is_idle().await);
    assert!(!fixture.news().is_empty(), "the pilot is asked");
    without_run(&fixture, &done, codex).await;

    let woken = fixture.crew.board_wake(&question.thread.id).await.unwrap();
    assert_eq!(woken.state, CrewThreadState::Open);
    assert_eq!(woken.can_wake, None);
    let run = fixture.engines.next().await;
    assert_eq!(run.spec.task, done);

    // The person settles it.
    let settled = fixture
        .crew
        .board_settle(
            None,
            &question.thread.id,
            CrewSettleTo::Decided,
            Some("Keep the index".into()),
            Settler::Person,
        )
        .await
        .unwrap();
    assert_eq!(settled.state, CrewThreadState::Decided);
    assert_eq!(fixture.crew.board_decisions(&fixture.goal).len(), 1);
    assert!(
        fixture
            .crew
            .decisions_text(&fixture.goal)
            .contains("Keep the index")
    );
}

#[tokio::test(start_paused = true)]
async fn the_time_a_member_waits_for_an_answer_stands_still_while_everything_is_paused() {
    let fixture = fixture().await;
    let (asker, codex) = fixture.playing("Codex").await;
    let (asked, _front) = fixture.playing("Front").await;
    let question = posted(
        &fixture,
        &asker,
        post(CrewPostKind::Question, "Which table?", &[&asked]),
    )
    .await;
    fixture
        .member(&asker, "wait", json!({"answer": question.thread.id}))
        .await
        .unwrap();
    codex.turn_ended("waiting").await;
    fixture.until(&asker, CrewTaskState::Waiting).await;
    let now = Timestamp::now();
    let at = |minutes| now.checked_add(SignedDuration::from_mins(minutes)).unwrap();
    let look = |minutes| fixture.crew.check_waits_at(at(minutes));
    // 20 minutes run, 60 are paused, and a long gap counts 5 at most.
    for minutes in (0..=20).step_by(5) {
        look(minutes).await;
    }
    fixture.crew.state().paused = Some(now);
    for minutes in (25..=80).step_by(5) {
        look(minutes).await;
    }
    fixture.crew.state().paused = None;
    look(85).await;
    look(500).await;
    assert_eq!(
        state_of(&fixture, &asker).await,
        CrewTaskState::Waiting,
        "30 of its 60 minutes used"
    );
    for minutes in (505..=530).step_by(5) {
        look(minutes).await;
    }
    let hold = fixture.crew.state().tasks[&asker].live.hold.clone();
    assert!(hold.is_none(), "its time ran out: it goes on");
}
