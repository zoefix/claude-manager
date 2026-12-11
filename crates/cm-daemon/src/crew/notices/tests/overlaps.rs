//! Tasks that cover the same paths, told once as a pair.

use cm_proto::{CrewBoardFact, CrewReview, CrewVariant};
use cm_store::CrewPathKind;
use pretty_assertions::assert_eq;
use serde_json::json;

use super::{about, board, kind};

#[tokio::test(start_paused = true)]
async fn tasks_that_cover_the_same_paths_are_told_once_as_a_pair() {
    let board = board().await;
    let api = board
        .task(json!({"title": "API", "scope": ["src/api"]}))
        .await;
    let users = board.task(json!({"title": "Users"})).await;
    let claims = board.task(json!({"title": "Claims"})).await;
    let fork = board
        .task(json!({"title": "Fork", "scope": ["src/api"]}))
        .await;
    let review = board
        .task(json!({"title": "Review", "scope": ["src/api"]}))
        .await;
    let locks = board.task(json!({"title": "Locks"})).await;
    let (of, origin) = (api.clone(), api.clone());
    board.edit(&fork, |task| task.forked_from = Some(origin));
    board.edit(&review, |task| {
        task.review = Some(CrewReview {
            of,
            round: 1,
            verdict: None,
            is_sent_back: false,
        });
    });
    board.changed(&api, &["Cargo.lock"]).await;
    board
        .changed(&users, &["src/api/users.rs", "Cargo.lock"])
        .await;
    board.changed(&locks, &["Cargo.lock"]).await;
    let wanted = claims.clone();
    board
        .fixture
        .store
        .call(move |store| {
            store.set_crew_task_paths_of(&wanted, CrewPathKind::Claimed, &["src/api/auth".into()])
        })
        .await
        .unwrap();

    let posts = board.fixture.crew.plan_overlaps(&api).await;
    let pairs: Vec<(Vec<String>, Vec<String>)> = posts
        .iter()
        .map(|post| (post.to.clone(), post.paths.clone()))
        .collect();
    assert_eq!(
        pairs,
        [
            (
                vec![api.clone(), users.clone()],
                vec!["src/api/users.rs".to_owned()]
            ),
            (
                vec![api.clone(), claims.clone()],
                vec!["src/api/auth".to_owned()]
            ),
        ],
        "not the fork, the review, or a lock file"
    );
    let told = &posts[0];
    assert_eq!(kind(told), Some(CrewBoardFact::Overlap));
    assert_eq!(about(told), Some(api.as_str()), "the older of the pair");
    assert_eq!(told.once, Some(format!("overlap:{api}:{users}")));
    assert_eq!(
        told.text,
        format!(
            "“API” ({api}) and “Users” ({users}) both change `src/api/users.rs` (scope of \
             {api}: `src/api`; of {users}: none said). Who does what is the pilot's to decide."
        )
    );
    assert_eq!(
        told.for_lead.as_deref(),
        Some(
            format!(
                "“API” ({api}) and “Users” ({users}) both change `src/api/users.rs`: who does \
                 what is yours to decide."
            )
            .as_str()
        )
    );

    // Seen from the other side it is the same pair, said under the same key: once, ever. The
    // fork of `api` is one work with it only, so it overlaps `users` too.
    let again = board.fixture.crew.plan_overlaps(&users).await;
    let pairs: Vec<&Vec<String>> = again.iter().map(|post| &post.to).collect();
    assert_eq!(
        pairs,
        [
            &vec![api.clone(), users.clone()],
            &vec![users.clone(), fork.clone()]
        ]
    );
    assert_eq!(again[0].once, told.once);
    assert_eq!(board.fixture.crew.post_notices(posts).await.len(), 2);
    let posted = board.fixture.crew.post_notices(again).await;
    assert_eq!(posted.len(), 1, "only the pair not said yet");

    // Variants of one work are meant to cover the same files.
    let variant = |index| {
        Some(CrewVariant {
            group: "vaaaaa".into(),
            index,
            of: 2,
        })
    };
    board.edit(&api, |task| task.variant = variant(1));
    board.edit(&users, |task| task.variant = variant(2));
    let posts = board.fixture.crew.plan_overlaps(&api).await;
    assert_eq!(posts.len(), 1, "{posts:#?}");
    assert_eq!(posts[0].to, [api, claims]);

    // A review overlaps nothing.
    assert!(board.fixture.crew.plan_overlaps(&review).await.is_empty());
}
