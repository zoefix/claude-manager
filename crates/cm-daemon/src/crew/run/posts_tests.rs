//! Board posts read from the last words of a member without the `task` tools.

use cm_proto::{
    CrewBoardFilter, CrewBoardMode, CrewPost, CrewPostKind, CrewQuestionTo, CrewTaskState,
    HostAgentKind,
};
use pretty_assertions::assert_eq;
use serde_json::json;

use crate::crew::tests::play::Played;
use crate::crew::tests::{Fixture, fixture};

/// Codex as a program without the `task` tools, working on a task; a task of Front's that
/// waits for it, to be warned.
async fn written(fixture: &Fixture) -> (String, Played, String) {
    fixture
        .crew
        .state()
        .agents
        .entry("a0001".into())
        .or_default()
        .kind = Some(HostAgentKind::Custom);
    let (task, run) = fixture.playing("Codex").await;
    let other = fixture
        .start_with("Front", json!({"title": "Other", "depends_on": [task]}))
        .await;
    (task, run, other)
}

fn set_board(fixture: &Fixture, mode: CrewBoardMode) {
    let mut state = fixture.crew.state();
    let project = state
        .projects
        .iter_mut()
        .find(|project| project.view.id == fixture.project)
        .unwrap();
    project.view.board = mode;
}

async fn posts(fixture: &Fixture) -> Vec<CrewPost> {
    let page = fixture
        .crew
        .board_page(&fixture.goal, CrewBoardFilter::default(), None)
        .await
        .unwrap();
    page.threads
        .into_iter()
        .flat_map(|thread| thread.posts)
        .collect()
}

/// What the task's history noted of its post lines.
async fn noted(fixture: &Fixture, task: &str) -> Vec<String> {
    let wanted = task.to_owned();
    let history = fixture
        .store
        .call(move |store| store.crew_history(&wanted))
        .await
        .unwrap();
    history
        .into_iter()
        .filter_map(|entry| entry.text)
        .filter(|text| text.contains("not posted:"))
        .collect()
}

async fn report_text(fixture: &Fixture, task: &str) -> String {
    let wanted = task.to_owned();
    let texts = fixture
        .store
        .call(move |store| store.crew_task_texts(&wanted))
        .await
        .unwrap();
    texts.and_then(|(_, report)| report).unwrap_or_default()
}

#[tokio::test(start_paused = true)]
async fn a_warning_in_words_is_posted_and_left_out_of_the_report() {
    let fixture = fixture().await;
    let (task, run, other) = written(&fixture).await;
    run.turn_ended(&format!(
        "Fixed it.\nCM-POST warning @{other} src/api/users.rs: users.rs changes its signature.\n\
         CM-REPORT: succeeded"
    ))
    .await;
    fixture.until(&task, CrewTaskState::Done).await;
    let posts = posts(&fixture).await;
    assert_eq!(posts.len(), 1, "{posts:#?}");
    assert_eq!(posts[0].kind, CrewPostKind::Warning);
    assert!(posts[0].is_from_text);
    assert_eq!(posts[0].text, "users.rs changes its signature.");
    assert_eq!(posts[0].paths, ["src/api/users.rs"]);
    assert_eq!(report_text(&fixture, &task).await, "Fixed it.");
    assert!(noted(&fixture, &task).await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_member_with_the_tools_is_never_read_for_posts() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Front").await;
    run.turn_ended("CM-POST warning: careful\nCM-REPORT: succeeded\nDone.")
        .await;
    fixture.until(&task, CrewTaskState::Done).await;
    assert!(posts(&fixture).await.is_empty());
    assert!(noted(&fixture, &task).await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn two_a_turn_and_lines_in_code_quotes_or_malformed_are_not_posted() {
    let fixture = fixture().await;
    let (task, run, other) = written(&fixture).await;
    run.turn_ended(&format!(
        "```\nCM-POST warning @{other}: in code\n```\n> CM-POST warning @{other}: quoted\n\
         CM-POST warning @{other}: one\nCM-POST warning @{other}: two\n\
         CM-POST warning @{other}: three\nCM-POST note: what kind\n\
         CM-REPORT: succeeded"
    ))
    .await;
    fixture.until(&task, CrewTaskState::Done).await;
    let mut texts: Vec<String> = posts(&fixture)
        .await
        .into_iter()
        .map(|post| post.text)
        .collect();
    texts.sort();
    assert_eq!(texts, ["one", "two"]);
    let notes = noted(&fixture, &task).await;
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(notes.iter().any(|note| note.contains("more than 2")));
    assert!(
        notes
            .iter()
            .any(|note| note.contains("warning, answer or question"))
    );
    let report = report_text(&fixture, &task).await;
    assert!(
        report.contains(": in code") && report.contains(": quoted") && !report.contains(": one"),
        "{report}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_board_that_is_off_takes_nothing_and_says_so() {
    let fixture = fixture().await;
    let (task, run, other) = written(&fixture).await;
    set_board(&fixture, CrewBoardMode::Off);
    run.turn_ended(&format!(
        "CM-POST warning @{other}: careful\nCM-REPORT: succeeded\nDone."
    ))
    .await;
    fixture.until(&task, CrewTaskState::Done).await;
    assert!(posts(&fixture).await.is_empty());
    let notes = noted(&fixture, &task).await;
    assert_eq!(notes.len(), 1, "{notes:?}");
}

#[tokio::test(start_paused = true)]
async fn on_a_pilot_only_board_a_warning_reaches_the_pilot_only() {
    let fixture = fixture().await;
    let (task, run, other) = written(&fixture).await;
    set_board(&fixture, CrewBoardMode::LeadOnly);
    run.turn_ended(&format!(
        "CM-POST warning @{other}: careful\nCM-REPORT: succeeded\nDone."
    ))
    .await;
    fixture.until(&task, CrewTaskState::Done).await;
    let posts = posts(&fixture).await;
    assert_eq!(posts.len(), 1, "{posts:#?}");
    assert!(
        posts[0]
            .to
            .iter()
            .all(|to| to.who.task.as_deref() != Some(other.as_str())),
        "{posts:#?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_question_in_words_goes_to_the_pilot() {
    let fixture = fixture().await;
    let (task, run, _) = written(&fixture).await;
    run.turn_ended("Stuck.\nCM-POST question: Which port does the API use?")
        .await;
    let view = fixture.until(&task, CrewTaskState::Asking).await;
    let question = view.question.expect("a question");
    assert_eq!(question.text, "Which port does the API use?");
    assert_eq!(question.to, CrewQuestionTo::Lead);
    assert!(posts(&fixture).await.is_empty(), "no board post");
}

#[tokio::test(start_paused = true)]
async fn a_question_held_back_leaves_room_for_two_warnings() {
    let fixture = fixture().await;
    let (task, run, other) = written(&fixture).await;
    run.turn_ended(&format!(
        "CM-POST question: Which port?\nCM-POST warning @{other}: one\n\
         CM-POST warning @{other}: two\nCM-REPORT: succeeded\nDone."
    ))
    .await;
    fixture.until(&task, CrewTaskState::Done).await;
    let mut texts: Vec<String> = posts(&fixture)
        .await
        .into_iter()
        .map(|post| post.text)
        .collect();
    texts.sort();
    assert_eq!(texts, ["one", "two"]);
    let notes = noted(&fixture, &task).await;
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(
        notes[0].starts_with("1 CM-POST line not posted: "),
        "{notes:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_cm_ask_line_is_asked_before_a_question_post() {
    let fixture = fixture().await;
    let (task, run, _) = written(&fixture).await;
    run.turn_ended("CM-POST question: Which port?\nCM-ASK: Which database?")
        .await;
    let view = fixture.until(&task, CrewTaskState::Asking).await;
    assert_eq!(view.question.unwrap().text, "Which database?");
    let notes = noted(&fixture, &task).await;
    assert!(
        notes.iter().any(|note| note.contains("CM-ASK")),
        "{notes:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn lines_held_back_for_one_reason_are_noted_once() {
    let fixture = fixture().await;
    let (task, run, _) = written(&fixture).await;
    run.turn_ended(
        "CM-POST note: one\nCM-POST note: two\nCM-POST note: three\nCM-REPORT: succeeded\n\
         Done.",
    )
    .await;
    fixture.until(&task, CrewTaskState::Done).await;
    let notes = noted(&fixture, &task).await;
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(
        notes[0].starts_with("3 CM-POST lines not posted: "),
        "{notes:?}"
    );
}
