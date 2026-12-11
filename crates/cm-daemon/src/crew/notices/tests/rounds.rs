//! What a report, a review's rounds and a finished predecessor leave on the board.

use cm_proto::{CrewBoardFact, CrewReview, CrewReviewComment, CrewTaskState, CrewVerdict};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::{about, board, kind};
use crate::crew::notices::ReviewStep;

#[tokio::test(start_paused = true)]
async fn the_report_names_what_the_goal_s_branch_changed_of_its_files() {
    let board = board().await;
    let task = board.task(json!({})).await;
    board.started(&task);
    board
        .changed(&task, &["src/a.rs", "Cargo.lock", "src/mine.rs"])
        .await;
    *board.fixture.places.behind.lock().unwrap() = vec![
        "src/theirs.rs".into(),
        "Cargo.lock".into(),
        "src/a.rs".into(),
    ];
    assert_eq!(board.fixture.crew.behind_files(&task).await, ["src/a.rs"]);

    let in_goal = board.task(json!({"workspace": "goal"})).await;
    board.started_in_goal(&in_goal);
    board.changed(&in_goal, &["src/a.rs"]).await;
    assert!(board.fixture.crew.behind_files(&in_goal).await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_review_s_rounds_are_one_thread_that_reaches_nobody() {
    let board = board().await;
    let author = board.task(json!({"title": "Login"})).await;
    let review = board.task(json!({"title": "Review it"})).await;
    let of = author.clone();
    board.edit(&review, |task| {
        task.review = Some(CrewReview {
            of,
            round: 1,
            verdict: Some(CrewVerdict::FixThenMerge),
            is_sent_back: false,
        });
    });
    let crew = &board.fixture.crew;

    let verdict = crew
        .plan_review(&review, ReviewStep::Verdict)
        .await
        .unwrap();
    assert!(
        verdict.to.is_empty(),
        "the review's own messages go as before"
    );
    assert_eq!(verdict.thread, None);
    assert_eq!(kind(&verdict), Some(CrewBoardFact::Review));
    assert_eq!(about(&verdict), Some(author.as_str()));
    assert_eq!(verdict.once, Some(format!("review:{review}:1:verdict")));
    assert_eq!(
        verdict.text,
        format!(
            "Review {review} (Codex) of “Login” ({author}) reports fix_then_merge, round 1 of 3."
        )
    );

    let comment = CrewReviewComment {
        file: "src/a.rs".into(),
        line: Some(3),
        text: "Off by one.".into(),
        test: None,
        evidence: None,
        is_unproven: false,
    };
    let sent = crew
        .plan_review(
            &review,
            ReviewStep::SentBack {
                comments: &[&comment],
            },
        )
        .await
        .unwrap();
    assert!(sent.to.is_empty());
    assert_eq!(sent.paths, ["src/a.rs"]);
    assert_eq!(sent.once, None, "more of a round's comments are said too");
    assert_eq!(
        sent.text,
        format!(
            "“Login” ({author}) went back to its author with 1 comment of review {review} \
             (Codex), round 1 of 3:\n1. src/a.rs:3: Off by one."
        )
    );

    // Once the board answered with its thread, the next rounds join it.
    crew.mirror_review(&review, ReviewStep::Verdict).await;
    let key = format!("board-review:{review}");
    let thread = board
        .fixture
        .store
        .call(move |store| store.crew_mark(&key))
        .await
        .unwrap()
        .expect("the review's thread is kept");
    board.edit(&review, |task| {
        if let Some(found) = &mut task.review {
            found.round = 2;
        }
    });
    let fixed = crew
        .plan_review(&review, ReviewStep::FixBack)
        .await
        .unwrap();
    assert_eq!(fixed.thread.as_ref(), Some(&thread));
    assert_eq!(fixed.once, Some(format!("review:{review}:2:fix")));
    assert_eq!(
        fixed.text,
        format!(
            "“Login” ({author}) reported its fix; it went back to review {review} (Codex) for \
             round 2 of 3."
        )
    );
    let used = crew
        .plan_review(&review, ReviewStep::RoundsUsed)
        .await
        .unwrap();
    assert_eq!(used.thread.as_ref(), Some(&thread));
    crew.mirror_review(&review, ReviewStep::FixBack).await;
    let page = crew
        .board_thread(&thread)
        .await
        .expect("the board shows the thread");
    assert_eq!(page.posts.len(), 2, "{page:#?}");
    assert!(page.posts.iter().all(|post| post.to.is_empty()));

    // A task that reviews nothing has no rounds.
    assert!(
        crew.plan_review(&author, ReviewStep::Verdict)
            .await
            .is_none()
    );
}

#[tokio::test(start_paused = true)]
async fn a_finished_predecessor_is_linked_once_with_its_files() {
    let board = board().await;
    let before = board.task(json!({"title": "Schema"})).await;
    let after = board.task(json!({"title": "API"})).await;
    board.edit(&before, |task| task.state = CrewTaskState::Done);
    let dependency = before.clone();
    board.edit(&after, |task| task.depends_on = vec![dependency]);
    board
        .changed(&before, &["db/schema.sql", "Cargo.lock"])
        .await;
    let crew = &board.fixture.crew;

    let posts = crew.plan_handoffs(&after).await;
    assert_eq!(posts.len(), 1, "{posts:#?}");
    let link = &posts[0];
    assert_eq!(link.to, std::slice::from_ref(&after));
    assert_eq!(link.paths, ["db/schema.sql"]);
    assert_eq!(kind(link), Some(CrewBoardFact::Handoff));
    assert_eq!(about(link), Some(before.as_str()));
    assert_eq!(link.once, Some(format!("handoff:{before}:{after}")));
    assert_eq!(
        link.text,
        format!(
            "“Schema” ({before}), which this task waited for, is done: its conclusion, the files \
             it changed and the warnings it posted are in this task's first message."
        )
    );
    assert_eq!(crew.post_notices(posts.clone()).await.len(), 1);
    assert!(crew.post_notices(posts).await.is_empty(), "said once");
}

#[tokio::test(start_paused = true)]
async fn a_task_that_waited_for_none_or_began_already_gets_no_handoff() {
    let board = board().await;
    assert!(
        board
            .fixture
            .crew
            .plan_handoffs(&board.blocker)
            .await
            .is_empty()
    );
    let after = board.task(json!({})).await;
    board.edit(&after, |task| task.session = Some("s-9".into()));
    assert!(board.fixture.crew.plan_handoffs(&after).await.is_empty());
}
