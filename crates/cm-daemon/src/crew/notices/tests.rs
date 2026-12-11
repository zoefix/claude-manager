//! What each notice would post, with the crew, its engines and git the test plays. The tasks of
//! a goal wait for one that works; each test sets them as it needs.

use cm_proto::{
    CrewBoardFact, CrewBoardMode, CrewClosed, CrewClosedHow, CrewReview, CrewReviewComment,
    CrewTaskState, CrewVariant, CrewVerdict, CrewWorkspace, StartCrewGoal, TeamActor,
    TeamChangedFile,
};
use cm_store::CrewPathKind;
use jiff::Timestamp;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::merged::Telling;
use super::{ReviewStep, Turned, words};
use crate::crew::board::Task;
use crate::crew::tests::play::Played;
use crate::crew::tests::{Fixture, fixture};
use crate::crew::threads::SystemPost;

struct Board {
    fixture: Fixture,
    blocker: String,
    /// The blocker's run, which goes on.
    _run: Played,
}

async fn board() -> Board {
    let fixture = fixture().await;
    let blocker = fixture.start("Codex").await;
    let run = fixture.engines.next().await;
    run.started("s-0").await;
    fixture.until(&blocker, CrewTaskState::Working).await;
    fixture.until_branch().await;
    Board {
        fixture,
        blocker,
        _run: run,
    }
}

impl Board {
    /// A task of the goal's that waits for the blocker, as `more` says.
    async fn task(&self, more: Value) -> String {
        self.task_of(&self.fixture.goal, "Codex", more).await
    }

    async fn task_of(&self, goal: &str, member: &str, mut more: Value) -> String {
        let mut item = json!({"title": "Do it", "spec": "All of it.", "member": member});
        if goal == self.fixture.goal {
            more["depends_on"] = json!([self.blocker]);
        }
        for (name, value) in more.as_object().unwrap() {
            item[name] = value.clone();
        }
        let answer = self
            .fixture
            .crew
            .call_lead_tool(goal, "start", json!({"tasks": [item]}))
            .await
            .unwrap();
        answer["tasks"][0]["id"]
            .as_str()
            .unwrap_or_else(|| panic!("{answer}"))
            .to_owned()
    }

    fn edit(&self, id: &str, change: impl FnOnce(&mut Task)) {
        let mut state = self.fixture.crew.state();
        change(state.tasks.get_mut(id).unwrap());
    }

    /// It started, and works on in a worktree of its own.
    fn started(&self, id: &str) {
        self.edit(id, |task| {
            task.started_at = Some(Timestamp::UNIX_EPOCH);
            task.branch = Some(format!("cm/{}", task.id));
            task.base = Some("a".repeat(40));
            task.worktree = Some(format!("/work/{}", task.id));
        });
    }

    /// It started, in the goal's worktree.
    fn started_in_goal(&self, id: &str) {
        self.edit(id, |task| {
            task.started_at = Some(Timestamp::UNIX_EPOCH);
            task.workspace = CrewWorkspace::Goal;
        });
    }

    /// What the store recorded it changed, and what git says it changed now.
    async fn changed(&self, id: &str, paths: &[&str]) {
        let paths: Vec<String> = paths.iter().map(|path| (*path).to_owned()).collect();
        let files = paths
            .iter()
            .map(|path| TeamChangedFile {
                path: path.clone(),
                added: Some(1),
                removed: Some(0),
            })
            .collect();
        self.fixture
            .places
            .changed_by
            .lock()
            .unwrap()
            .insert(id.to_owned(), files);
        let wanted = id.to_owned();
        self.fixture
            .store
            .call(move |store| store.set_crew_task_paths(&wanted, &paths))
            .await
            .unwrap();
    }

    fn set_project(&self, change: impl FnOnce(&mut cm_proto::CrewProject)) {
        let mut state = self.fixture.crew.state();
        let project = state
            .projects
            .iter_mut()
            .find(|project| project.view.id == self.fixture.project)
            .unwrap();
        change(&mut project.view);
    }

    fn goal_title(&self, goal: &str) -> String {
        self.fixture.crew.goal_view(goal).unwrap().title
    }
}

fn posts(tellings: Vec<Telling>) -> Vec<SystemPost> {
    tellings.into_iter().map(|telling| telling.post).collect()
}

fn kind(post: &SystemPost) -> Option<CrewBoardFact> {
    post.fact.as_ref().map(|fact| fact.kind)
}

fn about(post: &SystemPost) -> Option<&str> {
    post.fact.as_ref().and_then(|fact| fact.task.as_deref())
}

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
    // The first turn is where it starts from; three more get nowhere.
    for _ in 0..3 {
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
    assert_eq!(fixture.crew.idle_turns(&task), None);
    fixture.crew.state().paused = None;
    for turned in [Some(Turned::Went), Some(Turned::Went), None] {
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
