//! What keeps the board from becoming noise, and what it may cost.

use cm_proto::{
    CREW_BOARD_TURNS_PER_HOUR, CrewBoardMode, CrewPassUp, CrewPostKind, CrewThreadState,
    UpdateCrewProject,
};
use pretty_assertions::assert_eq;

use super::{answer, post, posted};
use crate::crew::tests::{Fixture, fixture};
use crate::crew::threads::{NewPost, ReadWhen};

async fn refused(fixture: &Fixture, task: &str, new: NewPost) -> cm_proto::ApiError {
    match fixture.crew.board_post(task, new).await {
        Ok(posted) => panic!("it was posted: {posted:?}"),
        Err(error) => error,
    }
}

#[tokio::test(start_paused = true)]
async fn three_open_questions_twenty_posts_an_hour_and_claims_apart() {
    let fixture = fixture().await;
    let (author, _codex) = fixture.playing("Codex").await;
    let (other, _front) = fixture.playing("Front").await;
    for number in 0..3 {
        let text = format!("Question {number}?");
        posted(
            &fixture,
            &author,
            post(CrewPostKind::Question, &text, &[&other]),
        )
        .await;
    }
    let error = refused(
        &fixture,
        &author,
        post(CrewPostKind::Question, "One more?", &[&other]),
    )
    .await;
    assert_eq!(error.param("reason"), Some("too_many_questions"));
    for number in 3..20 {
        let text = format!("Warning {number}");
        posted(
            &fixture,
            &author,
            post(CrewPostKind::Warning, &text, &[&other]),
        )
        .await;
    }
    let error = refused(
        &fixture,
        &author,
        post(CrewPostKind::Warning, "Warning 20", &[&other]),
    )
    .await;
    assert_eq!(error.param("reason"), Some("too_many_posts"));
    assert!(error.message.contains("post again in"), "{}", error.message);

    let claim = |paths: &[&str]| NewPost {
        paths: paths.iter().map(|path| (*path).to_owned()).collect(),
        ..post(CrewPostKind::Claim, "", &[])
    };
    let many: Vec<String> = (0..20)
        .map(|number| format!("src/part{number}.rs"))
        .collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    posted(&fixture, &author, claim(&many)).await;
    let claimed = fixture.crew.state().board.claims.get(&author).map(Vec::len);
    assert_eq!(claimed, Some(20));
    let error = refused(&fixture, &author, claim(&["src/more.rs"])).await;
    assert_eq!(error.param("reason"), Some("too_many_posts"));
}

#[tokio::test(start_paused = true)]
async fn the_same_words_again_are_not_sent_again() {
    let fixture = fixture().await;
    let (author, _codex) = fixture.playing("Codex").await;
    let (other, _front) = fixture.playing("Front").await;
    let first = posted(
        &fixture,
        &author,
        post(CrewPostKind::Warning, "Schema changed", &[&other]),
    )
    .await;
    let again = posted(
        &fixture,
        &author,
        post(CrewPostKind::Warning, "Schema changed ", &[&other]),
    )
    .await;
    assert!(again.is_duplicate && !first.is_duplicate);
    assert_eq!(again.post, first.post);
    assert!(again.reached.is_empty());
    assert_eq!(
        fixture
            .crew
            .board_thread(&first.thread.id)
            .await
            .unwrap()
            .posts
            .len(),
        1
    );
}

#[tokio::test(start_paused = true)]
async fn a_thread_goes_to_the_pilot_after_four_posts_of_members() {
    let fixture = fixture().await;
    let (asker, _codex) = fixture.playing("Codex").await;
    let (asked, _front) = fixture.playing("Front").await;
    let question = posted(
        &fixture,
        &asker,
        post(CrewPostKind::Question, "Which table?", &[&asked]),
    )
    .await;
    let thread = question.thread.id.clone();
    posted(&fixture, &asked, answer(&thread, "accounts")).await;
    let follow = NewPost {
        thread: Some(thread.clone()),
        ..post(CrewPostKind::Question, "And which column?", &[])
    };
    let follow = posted(&fixture, &asker, follow).await;
    assert_eq!(
        follow.reached[0].task.as_deref(),
        Some(asked.as_str()),
        "the same one"
    );
    posted(&fixture, &asked, answer(&thread, "email")).await;
    assert_eq!(fixture.news(), "", "four posts are fine");
    let fifth = NewPost {
        thread: Some(thread.clone()),
        ..post(CrewPostKind::Question, "Are you sure?", &[])
    };
    let fifth = posted(&fixture, &asker, fifth).await;
    assert_eq!(fifth.thread.state, CrewThreadState::WithLead);
    assert_eq!(fifth.thread.passed_up, Some(CrewPassUp::TooLong));
    assert_eq!(fifth.reached.len(), 1);
    assert_eq!(fifth.reached[0].task, None, "the pilot only");
    assert!(!fixture.news().is_empty());
    let more = posted(&fixture, &asked, answer(&thread, "yes")).await;
    assert!(more.reached.iter().all(|reached| reached.task.is_none()));

    // The pilot opens it again: members talk in it again.
    fixture
        .crew
        .board_settle(
            Some(&fixture.goal),
            &thread,
            cm_proto::CrewSettleTo::Open,
            None,
            crate::crew::threads::Settler::Lead,
        )
        .await
        .unwrap();
    let again = NewPost {
        thread: Some(thread.clone()),
        ..post(CrewPostKind::Question, "One last thing?", &[])
    };
    let again = posted(&fixture, &asker, again).await;
    assert_eq!(again.reached[0].task.as_deref(), Some(asked.as_str()));
}

#[tokio::test(start_paused = true)]
async fn past_twenty_board_turns_an_hour_members_reach_the_pilot_only() {
    let fixture = fixture().await;
    let (asker, _codex) = fixture.playing("Codex").await;
    let (asked, _front) = fixture.playing("Front").await;
    for _ in 0..CREW_BOARD_TURNS_PER_HOUR {
        fixture.crew.board_turn(&fixture.goal).await;
    }
    let budget = fixture.crew.budget_of(&fixture.goal).unwrap();
    assert_eq!(budget.turns, CREW_BOARD_TURNS_PER_HOUR);
    assert!(budget.braked_until.is_some());
    assert_eq!(
        budget.mode,
        CrewBoardMode::On,
        "the project's setting stays"
    );
    let told = fixture.read_news().await;
    assert!(!told.is_empty(), "the pilot hears once");
    fixture.crew.board_turn(&fixture.goal).await;
    assert_eq!(fixture.news(), "", "only once");

    let question = posted(
        &fixture,
        &asker,
        post(CrewPostKind::Question, "Which table?", &[&asked]),
    )
    .await;
    assert_eq!(question.thread.passed_up, Some(CrewPassUp::LeadOnly));
    assert_eq!(question.reached[0].when, ReadWhen::PassedUp);
    assert!(question.notes.iter().any(|note| note.contains("this hour")));
}

#[tokio::test(start_paused = true)]
async fn the_project_decides_whether_members_have_a_board() {
    let fixture = fixture().await;
    let (author, _codex) = fixture.playing("Codex").await;
    let (other, _front) = fixture.playing("Front").await;
    let set = |mode| UpdateCrewProject {
        project: fixture.project.clone(),
        board: Some(mode),
        ..UpdateCrewProject::default()
    };
    fixture
        .crew
        .update_project(set(CrewBoardMode::LeadOnly))
        .await
        .unwrap();
    let warned = posted(
        &fixture,
        &author,
        post(CrewPostKind::Warning, "Careful", &[&other]),
    )
    .await;
    assert_eq!(warned.reached.len(), 1);
    assert_eq!(
        warned.reached[0].when,
        ReadWhen::OnTheBoard,
        "to the pilot only"
    );
    assert!(super::digest(&fixture, &other).is_none());

    fixture
        .crew
        .update_project(set(CrewBoardMode::Off))
        .await
        .unwrap();
    let error = refused(
        &fixture,
        &author,
        post(CrewPostKind::Warning, "Again", &[&other]),
    )
    .await;
    assert!(error.message.contains("board is off"), "{}", error.message);
    assert_eq!(fixture.crew.teammates_text(&author), "");
    // Members could not read or answer it: nobody posts to them, and they have no board.
    let lead = fixture
        .crew
        .lead_board_post(
            &fixture.goal,
            post(CrewPostKind::Decision, "Use email", &[]),
        )
        .await
        .unwrap_err();
    assert!(lead.message.contains("board is off"), "{}", lead.message);
    let person = cm_proto::PostCrewBoard {
        goal: fixture.goal.clone(),
        thread: None,
        kind: CrewPostKind::Warning,
        to: vec![other.clone()],
        is_to_lead: false,
        is_to_all: false,
        paths: Vec::new(),
        text: "Careful".into(),
    };
    assert!(fixture.crew.person_board_post(person).await.is_err());
    let read = fixture
        .crew
        .board_read(&author, crate::crew::threads::ReadQuery::Unread)
        .await
        .unwrap_err();
    assert!(read.message.contains("board is off"), "{}", read.message);
    assert!(fixture.crew.board_peers(&author).is_err());
    let wait = fixture
        .member(&author, "wait", serde_json::json!({"answer": "hnothing"}))
        .await
        .unwrap_err();
    assert!(wait.contains("board is off"), "{wait}");
}

#[tokio::test(start_paused = true)]
async fn members_never_decide_or_post_to_everyone() {
    let fixture = fixture().await;
    let (author, _codex) = fixture.playing("Codex").await;
    let error = refused(
        &fixture,
        &author,
        post(CrewPostKind::Decision, "We use email", &[]),
    )
    .await;
    assert_eq!(error.param("reason"), Some("not_yours"));
    let to_all = NewPost {
        is_to_all: true,
        ..post(CrewPostKind::Warning, "Everyone!", &[])
    };
    assert_eq!(
        refused(&fixture, &author, to_all).await.param("reason"),
        Some("all")
    );
    let long = "x".repeat(cm_proto::MAX_CREW_POST_CHARS + 1);
    let error = refused(
        &fixture,
        &author,
        post(CrewPostKind::Warning, &long, &["pilot"]),
    )
    .await;
    assert_eq!(error.param("reason"), Some("too_long"));
    let secret = concat!("token: ghp", "_0123456789abcdefghijABCDEFGHIJ012345");
    let error = refused(
        &fixture,
        &author,
        post(CrewPostKind::Warning, secret, &["pilot"]),
    )
    .await;
    assert_eq!(error.param("reason"), Some("secret"));
}
