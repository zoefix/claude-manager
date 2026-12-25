use std::path::PathBuf;
use std::sync::Arc;

use cm_remote::api::{
    ApiError, ApiRequest, ApiResponse, CrewBoardQuery, CrewPost, CrewPostKind, CrewPoster,
    CrewPosterKind, CrewRefusal, CrewText, CrewThreadState, GetCrewThread, PostCrewBoard,
};
use jiff::Timestamp;

use super::*;
use crate::crew::tests::{Fixture, fixture};
use crate::remote::crew::view::AccountModels;
use crate::remote::testing::crew as sample;
use crate::remote::testing::leaky::leaks;

async fn viewing(crew4: bool) -> (Fixture, View) {
    let fixture = fixture().await;
    let view = View {
        crew: Arc::clone(&fixture.crew),
        home: PathBuf::from(sample::HOME),
        claude: AccountModels::default(),
        crew2: true,
        crew3: true,
        crew4,
        codex: false,
    };
    (fixture, view)
}

fn asked(goal: &str, text: &str) -> ApiRequest {
    ApiRequest::PostCrewBoard(PostCrewBoard {
        key: "k1".to_owned(),
        goal: goal.to_owned(),
        thread: None,
        kind: CrewPostKind::Question,
        to: Vec::new(),
        is_to_lead: true,
        is_to_all: false,
        paths: vec!["src/auth".to_owned()],
        text: text.to_owned(),
    })
}

fn post(id: usize, bytes: usize) -> CrewPost {
    CrewPost {
        id: format!("p{id:012}"),
        thread: "h0123456789ab".to_owned(),
        kind: CrewPostKind::Answer,
        by: CrewPoster {
            kind: CrewPosterKind::Lead,
            task: None,
            title: None,
            member: None,
            name: None,
        },
        to: Vec::new(),
        is_to_all: false,
        paths: Vec::new(),
        text: CrewText {
            text: "x".repeat(bytes),
            total: None,
        },
        fact: None,
        is_from_text: false,
        at: Timestamp::UNIX_EPOCH,
    }
}

fn thread(id: &str, posts: Vec<CrewPost>) -> CrewThread {
    CrewThread {
        id: id.to_owned(),
        project: "g1a2b3".to_owned(),
        goal: "o1a2b3".to_owned(),
        kind: CrewPostKind::Question,
        state: CrewThreadState::Open,
        passed_up: None,
        is_for_you: false,
        can_wake: None,
        posts,
        more: None,
        at: Timestamp::UNIX_EPOCH,
        updated_at: Timestamp::from_millisecond(1_765_400_000_123).expect("a time"),
    }
}

#[test]
fn a_thread_too_long_for_one_answer_keeps_its_first_post_and_latest() {
    let posts = (0..60).map(|id| post(id, 8 * 1024)).collect();
    let shown = fit_thread(thread("h0123456789ab", posts));
    assert!(fit::fits_body(&shown));
    assert_eq!(shown.posts[0].id, format!("p{:012}", 0));
    assert_eq!(
        shown.posts.last().expect("a post").id,
        format!("p{:012}", 59)
    );
    let left_out = 60 - shown.posts.len();
    assert_eq!(shown.more, Some(u32::try_from(left_out).expect("a count")));
}

#[test]
fn a_page_too_long_ends_at_a_thread_the_next_page_starts_after() {
    let threads = (0..50)
        .map(|n| {
            thread(
                &format!("h{n:012}"),
                vec![post(n, 2048), post(n + 100, 2048)],
            )
        })
        .collect();
    let page = CrewBoard {
        project: "g1a2b3".to_owned(),
        goal: "o1a2b3".to_owned(),
        threads,
        decisions: Vec::new(),
        budget: cm_remote::api::CrewBoardBudget {
            turns: 0,
            limit: 20,
            mode: cm_remote::api::CrewBoardMode::On,
            braked_until: None,
        },
        next: None,
    };
    let page = fit_page(page);
    assert!(fit::fits_page(&page));
    assert!(page.threads.len() < 50);
    let last = page.threads.last().expect("a thread");
    assert_eq!(page.next, Some(format!("1765400000123:{}", last.id)));
}

#[tokio::test]
async fn a_session_without_crew4_reads_and_does_nothing_of_the_board() {
    let (fixture, view) = viewing(false).await;
    let unsupported = Err(ApiError::Unsupported {
        what: "crew4".to_owned(),
    });
    let read = ApiRequest::CrewBoard(CrewBoardQuery {
        goal: fixture.goal.clone(),
        filter: None,
        after: None,
    });
    assert_eq!(answer(&view, read).await, Some(unsupported.clone()));
    assert_eq!(
        carry_out(&view, asked(&fixture.goal, "誰負責 auth？")).await,
        Some(unsupported)
    );
    let page = fixture
        .crew
        .board_page(&fixture.goal, cm_proto::CrewBoardFilter::default(), None)
        .await
        .expect("a page");
    assert!(page.threads.is_empty());
}

#[tokio::test]
async fn the_person_posts_from_a_phone_and_reads_it_without_this_computers_places() {
    let (fixture, view) = viewing(true).await;
    let said = format!("token 在 {}/app/src 過期了，誰負責？", sample::HOME);
    let Some(Ok(ApiResponse::PostCrewBoard(posted))) =
        carry_out(&view, asked(&fixture.goal, &said)).await
    else {
        panic!("posted");
    };
    assert_eq!(posted.posts[0].by.kind, CrewPosterKind::You);
    assert_eq!(
        posted.posts[0].text.text,
        "token 在 ~/app/src 過期了，誰負責？"
    );
    let Some(Ok(ApiResponse::CrewThread(read))) = answer(
        &view,
        ApiRequest::CrewThread(GetCrewThread {
            thread: posted.id.clone(),
        }),
    )
    .await
    else {
        panic!("read");
    };
    assert_eq!(read.id, posted.id);
    let Some(Ok(ApiResponse::CrewBoard(page))) = answer(
        &view,
        ApiRequest::CrewBoard(CrewBoardQuery {
            goal: fixture.goal.clone(),
            filter: None,
            after: None,
        }),
    )
    .await
    else {
        panic!("a page");
    };
    assert_eq!(page.threads[0].id, posted.id);
    let text = serde_json::to_string(&page).expect("JSON");
    assert_eq!(leaks(&text), Vec::<String>::new(), "{text}");
    assert!(!text.contains("/Users/"), "{text}");

    let secret = asked(&fixture.goal, "the key is\nexport API_KEY=abc123KEY-SECRET");
    let Some(Err(refused)) = carry_out(&view, secret).await else {
        panic!("a secret was posted");
    };
    assert!(
        matches!(
            refused,
            ApiError::Crew {
                reason: CrewRefusal::Secret,
                ..
            }
        ),
        "{refused:?}"
    );
}
