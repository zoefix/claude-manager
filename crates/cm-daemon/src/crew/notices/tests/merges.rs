//! Merges and landings told to the tasks that change the same files.

use cm_proto::{
    CrewBoardFact, CrewBoardMode, CrewClosed, CrewClosedHow, CrewTaskState, CrewVariant,
    StartCrewGoal, TeamActor,
};
use jiff::Timestamp;
use pretty_assertions::assert_eq;
use serde_json::json;

use super::{about, board, kind, posts};
use crate::crew::notices::words;

#[tokio::test(start_paused = true)]
async fn a_merge_tells_started_tasks_that_change_the_same_files() {
    let board = board().await;
    let goal = board.fixture.goal.clone();
    let merged = board.task(json!({"title": "Login"})).await;
    let same = board.task(json!({"title": "Signup"})).await;
    let apart = board.task(json!({"title": "Docs"})).await;
    let never = board.task(json!({"title": "Later"})).await;
    let in_goal = board
        .task(json!({"title": "Research", "workspace": "goal"}))
        .await;
    board.started(&same);
    board.started(&apart);
    board.started_in_goal(&in_goal);
    board
        .changed(&merged, &["src/a.rs", "src/b.rs", "Cargo.lock"])
        .await;
    board
        .changed(&same, &["src/a.rs", "Cargo.lock", "src/c.rs"])
        .await;
    board.changed(&apart, &["docs/x.md"]).await;
    board.changed(&never, &["src/a.rs"]).await;

    let posts = posts(board.fixture.crew.plan_merged(&merged).await);
    assert_eq!(posts.len(), 2, "{posts:#?}");
    let told = &posts[0];
    assert_eq!(told.goal, goal);
    assert_eq!(
        told.to,
        std::slice::from_ref(&same),
        "not {apart}, which changed others, nor {never}"
    );
    assert_eq!(told.paths, ["src/a.rs"], "a lock file is no change");
    assert_eq!(kind(told), Some(CrewBoardFact::Merged));
    assert_eq!(about(told), Some(merged.as_str()));
    let once = told.once.as_deref().unwrap();
    assert!(once.starts_with(&format!("merged:{merged}:")), "{once}");
    assert!(once.ends_with(&format!(":{same}")), "{once}");
    assert_eq!(
        told.text,
        format!(
            "“Login” ({merged}) was merged into the goal's branch cm/goal/{goal}, changing \
             `src/a.rs`, which you change too. Merge cm/goal/{goal} into your branch before you \
             report."
        )
    );
    let lead = told.for_lead.as_deref().unwrap();
    assert_eq!(
        lead,
        format!(
            "Merging “Login” ({merged}) changed files that open tasks change too: “Signup” \
             ({same}) (`src/a.rs`). Each was told to take the goal's branch in."
        )
    );

    let worktree = &posts[1];
    assert_eq!(worktree.to, [in_goal]);
    assert_eq!(kind(worktree), Some(CrewBoardFact::GoalMerged));
    let once = worktree.once.as_deref().unwrap();
    assert!(
        once.starts_with(&format!("goal_merged:{merged}:")),
        "{once}"
    );
    assert_eq!(
        worktree.text,
        format!("The goal's worktree just changed: “Login” ({merged}) was merged into it.")
    );
    assert_eq!(worktree.for_lead, None);
}

#[tokio::test(start_paused = true)]
async fn files_the_project_ignores_and_a_board_that_is_off_tell_nothing() {
    let board = board().await;
    let merged = board.task(json!({})).await;
    let other = board.task(json!({})).await;
    board.started(&other);
    board
        .changed(&merged, &["gen/api.ts", "web/pnpm-lock.yaml"])
        .await;
    board
        .changed(&other, &["gen/api.ts", "web/pnpm-lock.yaml"])
        .await;
    assert_eq!(board.fixture.crew.plan_merged(&merged).await.len(), 1);

    board.set_project(|project| project.board_ignored = vec!["gen".into()]);
    assert!(board.fixture.crew.plan_merged(&merged).await.is_empty());

    board.set_project(|project| {
        project.board_ignored.clear();
        project.board = CrewBoardMode::Off;
    });
    assert!(board.fixture.crew.plan_merged(&merged).await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_landing_tells_only_the_tasks_of_the_repository_s_other_goals() {
    let board = board().await;
    let landed = board.task(json!({"title": "Login"})).await;
    let same_goal = board.task(json!({})).await;
    board.started(&same_goal);
    let second = board
        .fixture
        .crew
        .start_goal(StartCrewGoal {
            project: board.fixture.project.clone(),
            text: "Billing".into(),
            images: Vec::new(),
            folder: None,
            lead: None,
        })
        .await
        .unwrap()
        .id;
    let theirs = board.task_of(&second, "Front", json!({})).await;
    let run = board.fixture.engines.next().await;
    run.started("s-1").await;
    board.fixture.until(&theirs, CrewTaskState::Working).await;
    board.started(&theirs);
    board
        .changed(&landed, &["src/a.rs", "src/b.rs", "Cargo.lock"])
        .await;
    board.changed(&same_goal, &["src/a.rs"]).await;
    board
        .changed(&theirs, &["src/a.rs", "Cargo.lock", "src/c.rs"])
        .await;

    // The goal landed what `landed` merged into it.
    let at = Timestamp::now();
    let closed = CrewClosed {
        how: CrewClosedHow::Merged,
        commit: Some("c".repeat(40)),
        by: TeamActor::Lead,
        at,
        keeps_worktree: false,
        landed_at: Some(at),
    };
    let wanted = landed.clone();
    board
        .fixture
        .store
        .call(move |store| {
            let mut record = store.crew_task(&wanted)?.unwrap();
            record.state = "closed".into();
            record.closed = Some(serde_json::to_string(&closed).unwrap());
            store.save_crew_task(&record)
        })
        .await
        .unwrap();

    let goal = board.fixture.goal.clone();
    let title = board.goal_title(&goal);
    let posts = posts(board.fixture.crew.plan_landed(&goal, at).await);
    assert_eq!(posts.len(), 1, "{posts:#?}");
    let told = &posts[0];
    assert_eq!(
        (told.goal.as_str(), told.to.as_slice()),
        (second.as_str(), std::slice::from_ref(&theirs))
    );
    assert_eq!(told.paths, ["src/a.rs"]);
    assert_eq!(kind(told), Some(CrewBoardFact::Landed));
    assert_eq!(about(told), None);
    assert_eq!(
        told.fact.as_ref().and_then(|fact| fact.title.as_deref()),
        Some(title.as_str())
    );
    assert_eq!(
        told.text,
        words::landed(&title, "main", &["src/a.rs".to_owned()])
    );
    assert!(told.for_lead.as_deref().unwrap().contains(&theirs));
    assert_eq!(
        told.once,
        Some(format!("landed:{goal}:{}:{theirs}", at.as_millisecond()))
    );

    // What landed before is not this landing's.
    let earlier = Timestamp::UNIX_EPOCH;
    assert!(
        board
            .fixture
            .crew
            .plan_landed(&goal, earlier)
            .await
            .is_empty()
    );
}

#[tokio::test(start_paused = true)]
async fn a_reader_is_told_only_of_files_no_unread_notice_names() {
    let board = board().await;
    let first = board.task(json!({"title": "One"})).await;
    let second = board.task(json!({"title": "Two"})).await;
    let reader = board.task(json!({"title": "Reader"})).await;
    board.started(&reader);
    board.changed(&first, &["src/a.rs"]).await;
    board.changed(&second, &["src/a.rs", "src/b.rs"]).await;
    board.changed(&reader, &["src/a.rs", "src/b.rs"]).await;
    let crew = &board.fixture.crew;

    let told = crew.without_told(crew.plan_merged(&first).await).await;
    assert_eq!(crew.post_notices(told).await.len(), 1);
    let again = crew.without_told(crew.plan_merged(&second).await).await;
    assert_eq!(again.len(), 1, "{again:#?}");
    assert_eq!(
        again[0].paths,
        ["src/b.rs"],
        "src/a.rs waits in the first one"
    );
    assert!(
        again[0].text.contains("changing `src/b.rs`, which you"),
        "{}",
        again[0].text
    );
    assert!(again[0].for_lead.is_some());
    assert_eq!(crew.post_notices(again).await.len(), 1);

    // A third merge of the same files tells it nothing new; the merge's own key is said once.
    let third = board.task(json!({"title": "Three"})).await;
    board.changed(&third, &["src/b.rs"]).await;
    assert!(
        crew.without_told(crew.plan_merged(&third).await)
            .await
            .is_empty()
    );
    assert!(
        crew.post_notices(posts(crew.plan_merged(&first).await))
            .await
            .is_empty()
    );
}

#[tokio::test(start_paused = true)]
async fn other_ways_of_the_merged_work_are_not_told_to_take_it_in() {
    let board = board().await;
    let merged = board.task(json!({"title": "Pick"})).await;
    let variant = board.task(json!({"title": "Pick"})).await;
    let fork = board.task(json!({"title": "Pick again"})).await;
    let other = board.task(json!({"title": "Other"})).await;
    let group = |index| {
        Some(CrewVariant {
            group: "vaaaaa".into(),
            index,
            of: 2,
        })
    };
    board.edit(&merged, |task| task.variant = group(1));
    board.edit(&variant, |task| task.variant = group(2));
    let origin = merged.clone();
    board.edit(&fork, |task| task.forked_from = Some(origin));
    for id in [&variant, &fork, &other] {
        board.started(id);
        board.changed(id, &["src/pick.rs"]).await;
    }
    board.changed(&merged, &["src/pick.rs"]).await;

    let posts = posts(board.fixture.crew.plan_merged(&merged).await);
    let told: Vec<&Vec<String>> = posts.iter().map(|post| &post.to).collect();
    assert_eq!(told, [&vec![other]], "{posts:#?}");
}

#[tokio::test(start_paused = true)]
async fn tasks_of_monitored_accounts_are_never_told_by_themselves() {
    let board = board().await;
    let merged = board.task(json!({"title": "Login"})).await;
    let watched = board
        .task_of(&board.fixture.goal, "Front", json!({"title": "Watched"}))
        .await;
    let free = board.task(json!({"title": "Free"})).await;
    let in_goal = board
        .task_of(
            &board.fixture.goal,
            "Front",
            json!({"title": "Research", "workspace": "goal"}),
        )
        .await;
    board.started(&watched);
    board.started(&free);
    board.started_in_goal(&in_goal);
    for id in [&merged, &watched, &free] {
        board.changed(id, &["src/a.rs"]).await;
    }
    let lucky = board.fixture.other;
    board.fixture.linux.monitored.lock().unwrap().push(lucky);
    let crew = &board.fixture.crew;

    let merges = posts(crew.plan_merged(&merged).await);
    let told: Vec<&Vec<String>> = merges.iter().map(|post| &post.to).collect();
    assert_eq!(told, [&vec![free.clone()]], "{merges:#?}");
    assert!(!merges[0].for_lead.as_deref().unwrap().contains(&watched));

    // An overlap reaches the other side, and the pilot hears of both.
    let pairs = crew.plan_overlaps(&watched).await;
    let to_free = pairs
        .iter()
        .find(|post| post.paths == ["src/a.rs"] && post.text.contains(&free))
        .expect("the pair with the free task");
    assert!(!to_free.to.contains(&watched), "{to_free:#?}");
    assert!(to_free.to.contains(&free));
    assert!(to_free.for_lead.as_deref().unwrap().contains(&watched));

    // A predecessor's link waits for its first message only.
    let dependency = merged.clone();
    board.edit(&merged, |task| task.state = CrewTaskState::Done);
    board.edit(&watched, |task| {
        task.depends_on = vec![dependency];
        task.session = None;
    });
    assert!(crew.plan_handoffs(&watched).await.is_empty());
}
