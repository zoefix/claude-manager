//! What a phone given `crew4` reads of a goal's board: no place of this computer, a member's
//! words without the lines that look like secrets, paths inside the repository only, and none
//! of it for a phone without `crew4`.

use std::path::PathBuf;
use std::sync::Arc;

use cm_remote::api as phone;
use serde_json::{Value, json};

use super::super::AccountModels;
use super::super::crew3_inputs::{AT, home, model_said};
use super::*;
use crate::crew::tests::{Fixture, fixture};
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

fn local<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("as the crew has it")
}

#[track_caller]
fn is_kept<T: serde::Serialize>(shown: &T) -> String {
    let text = serde_json::to_string(shown).expect("JSON");
    assert_eq!(leaks(&text), Vec::<String>::new(), "{text}");
    assert!(!text.contains("/Users/"), "{text}");
    text
}

fn post(id: &str, text: &str) -> Value {
    json!({
        "id": id, "thread": "h0123456789ab", "kind": "question",
        "by": { "kind": "task", "task": "t00001", "member": "m00001", "name": "前端" },
        "to": [{ "who": { "kind": "task", "task": "t00002", "name": "後端" }, "stage": "delivered" }],
        "paths": ["src/auth/login.rs", home("app/.env")],
        "text": text, "isFromText": true, "at": AT,
    })
}

fn thread(posts: Vec<Value>) -> cm_proto::CrewThread {
    local(json!({
        "id": "h0123456789ab", "project": "g1a2b3", "goal": "o00001", "kind": "question",
        "state": "with_lead", "passedUp": "unanswered", "isForYou": true, "canWake": "t00002",
        "posts": posts, "at": AT, "updatedAt": AT,
    }))
}

#[tokio::test]
async fn a_thread_keeps_no_place_or_secret_of_this_computer() {
    let (_fixture, view) = viewing(true).await;
    let titles = Titles::from([("t00001".to_owned(), "Sign-in\npage".to_owned())]);
    let shown = view.thread(
        &thread(vec![post("p00001", &model_said("Token rotates"))]),
        &titles,
    );
    is_kept(&shown);
    let first = &shown.posts[0];
    assert_eq!(first.text.text, "Token rotates in ~/app/src\n…\nthen done");
    // One outside the repository keeps only its last name.
    assert_eq!(first.paths, ["src/auth/login.rs", "…/.env"]);
    assert!(first.is_from_text);
    assert_eq!(first.by.name.as_deref(), Some("前端"));
    // The task's title on one line; one the computer does not keep has none.
    assert_eq!(first.by.title.as_deref(), Some("Sign-in page"));
    assert_eq!(first.to[0].who.title, None);
    assert_eq!(first.to[0].stage, phone::CrewPostStage::Delivered);
    assert_eq!(
        (shown.state, shown.passed_up, shown.can_wake.as_deref()),
        (
            phone::CrewThreadState::WithLead,
            Some(phone::CrewPassUp::Unanswered),
            Some("t00002")
        )
    );
}

#[tokio::test]
async fn a_page_shows_each_thread_by_its_first_post_and_latest_cut_short() {
    let (_fixture, view) = viewing(true).await;
    let long = "字".repeat(1500);
    let posts = (1..=5).map(|n| post(&format!("p0000{n}"), &long)).collect();
    let board: cm_proto::CrewBoard = local(json!({
        "project": "g1a2b3", "goal": "o00001", "threads": [], "decisions": [],
        "budget": { "turns": 3, "limit": 20, "mode": "lead_only" },
    }));
    let board = cm_proto::CrewBoard {
        threads: vec![thread(posts)],
        ..board
    };
    let page = view.board(&board, &Titles::new());
    let shown = &page.threads[0];
    let ids: Vec<&str> = shown.posts.iter().map(|post| post.id.as_str()).collect();
    assert_eq!(ids, ["p00001", "p00005"]);
    assert_eq!(shown.more, Some(3));
    assert_eq!(shown.posts[0].text.total, Some(4500));
    assert!(shown.posts[0].text.text.len() <= cm_remote::api::limits::CREW_POST_PREVIEW_BYTES);
    assert_eq!(page.budget.mode, phone::CrewBoardMode::LeadOnly);
    let whole = view.thread(&board.threads[0], &Titles::new());
    assert_eq!((whole.posts.len(), whole.more), (5, None));
    assert_eq!(whole.posts[0].text.total, None);
}

#[tokio::test]
async fn only_a_phone_given_crew4_reads_a_tasks_board_mark_and_verification() {
    let mut task = sample::task_json("t1a2b3", "done", "lead");
    task["board"] = json!({ "owed": 1, "asked": 2 });
    task["verification"] = json!({
        "state": "verifying", "member": "m00002", "memberName": "審查", "chosen": "named",
        "review": "t00009", "round": 1, "isSameFamily": true,
    });
    let task: cm_proto::CrewTask = local(task);
    let (_fixture, view) = viewing(false).await;
    let older = view.task(&task);
    assert_eq!((older.board, older.verification), (None, None));
    let view = View {
        crew4: true,
        ..view
    };
    let newer = view.task(&task);
    assert_eq!(
        newer.board,
        Some(phone::CrewTaskBoard {
            owed: 1,
            warnings: 0,
            asked: 2,
        })
    );
    let verification = newer.verification.expect("verification");
    assert_eq!(
        (verification.state, verification.chosen, verification.round),
        (
            phone::CrewVerifyState::Verifying,
            Some(phone::CrewVerifyChoice::Named),
            1
        )
    );
    assert_eq!(verification.member_name.as_deref(), Some("審查"));
    assert_eq!(verification.round_limit, 3);
    assert!(verification.is_same_family);
    let crew2 = View {
        crew3: false,
        ..view
    };
    let oldest = crew2.task(&task);
    assert_eq!((oldest.board, oldest.verification), (None, None));
}

#[tokio::test]
async fn only_a_crew4_phone_reads_and_writes_whether_a_card_verifies() {
    use super::super::project::new_member;
    let card: cm_proto::NewCrewMember = local(json!({
        "name": "審查", "worker": { "account": sample::ACCOUNT }, "isVerifier": true,
    }));
    let places = Places::default();
    let (_older, without) = viewing(false).await;
    assert_eq!(without.draft(&card, &places).is_verifier, None);
    let (_fixture, view) = viewing(true).await;
    let drafted = view.draft(&card, &places);
    assert_eq!(drafted.is_verifier, Some(true));
    let applied: phone::NewCrewMember = drafted.into();
    let read = new_member(applied.clone(), true).expect("a card");
    assert_eq!(read.is_verifier, Some(true));
    let older = new_member(applied, false).expect("a card");
    assert_eq!(older.is_verifier, None);
}

#[tokio::test]
async fn a_posters_title_is_read_from_the_task_the_computer_keeps() {
    let (fixture, view) = viewing(true).await;
    let task = fixture.start("Front").await;
    let kept = fixture.view(&task).await;
    let mut post: cm_proto::CrewPost = local(post("p00001", "Which port?"));
    post.by.task = Some(task.clone());
    let titles = view.titles([&post]).await;
    assert_eq!(titles.get(&task), Some(&kept.title));
    // t00002 is no task of this computer's.
    assert_eq!(titles.len(), 1);
}
