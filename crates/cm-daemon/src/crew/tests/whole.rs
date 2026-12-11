//! Restarts, pauses, stopping a goal, news, and lists of hundreds.

use std::time::Duration;

use cm_proto::{
    CrewCounts, CrewSpeaker, CrewStopReason, CrewTaskState, CrewTasksQuery, CrewWaitReason, Event,
    UpdateCrewGoal,
};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::fixture;
use crate::crew::engine::{End, Input, Output, Start};
use crate::crew::lead_port::{CrewForLead, LeadUpdate};

#[tokio::test(start_paused = true)]
async fn after_a_restart_what_worked_goes_on_in_its_conversation() {
    let mut fixture = fixture().await;
    let (working, run) = fixture.playing("Front").await;
    let (asking, asked) = fixture.playing("Codex").await;
    fixture
        .member(&asking, "ask", json!({"question": "?"}))
        .await
        .unwrap();
    asked.turn_ended("asked").await;
    fixture.until(&asking, CrewTaskState::Asking).await;
    let waiting = fixture.start("Front").await;
    fixture
        .crew
        .send(&waiting, CrewSpeaker::You, "with this", &[], false)
        .await
        .unwrap();

    let crew = std::sync::Arc::clone(&fixture.crew);
    let closing = tokio::spawn(async move { crew.shutdown().await });
    let mut run = run;
    assert!(matches!(run.heard().await, Input::Stop));
    run.end(End::Stopped);
    asked.end(End::Stopped);
    closing.await.unwrap();

    fixture.restart().await;
    let resumed = fixture.engines.next().await;
    assert_eq!(resumed.spec.task, working);
    match &resumed.spec.start {
        Start::Resume { session, message } => {
            assert_eq!(session, "s-1");
            assert_eq!(
                message.as_ref().unwrap().text,
                "Continue where you left off."
            );
        }
        other @ Start::Fresh { .. } => panic!("{other:?}"),
    }
    assert!(fixture.engines.is_idle().await);
    assert_eq!(fixture.view(&asking).await.state, CrewTaskState::Asking);
    let view = fixture.view(&waiting).await;
    assert_eq!((view.state, view.unread), (CrewTaskState::Waiting, 1));
    let goal = fixture.crew.goal_view(&fixture.goal).unwrap();
    assert_eq!(
        goal.counts,
        CrewCounts {
            needs_you: 0,
            working: 1,
            waiting: 1,
            for_lead: 1,
            closed: 0,
            ..CrewCounts::default()
        }
    );
    assert!(
        fixture.news().contains("asks about"),
        "news nobody read is still there"
    );
}

#[tokio::test(start_paused = true)]
async fn a_pause_lets_the_tool_end_and_a_restart_does_not_resume() {
    let mut fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    let waiting = fixture.start("Codex").await;
    let _second = fixture.engines.next().await;
    let state = fixture.crew.pause_all().await.unwrap();
    assert!(state.paused && state.since.is_some());
    assert_eq!(state.held, 2, "both worked");
    match run.heard().await {
        Input::PauseSoon { deadline } => {
            let left = deadline.duration_since(tokio::time::Instant::now());
            assert!(left <= Duration::from_secs(600) && left > Duration::from_secs(590));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        fixture.view(&task).await.state,
        CrewTaskState::Working,
        "its tool runs"
    );
    run.end(End::Paused);
    let view = fixture.until_that(&task, |view| view.wait.is_some()).await;
    assert_eq!(view.wait.unwrap().reason, CrewWaitReason::Paused);
    let new = fixture.start("Front").await;
    let refused = fixture
        .lead("merge", json!({"tasks": [task]}))
        .await
        .unwrap();
    assert!(
        refused["results"][0]["reason"]
            .as_str()
            .unwrap()
            .contains("paused")
    );
    assert!(fixture.lead("land", json!({})).await.is_err());

    fixture.restart().await;
    assert!(fixture.engines.is_idle().await, "it stays paused");
    assert!(fixture.crew.pause_state().paused);
    let state = fixture.crew.resume_all().await.unwrap();
    assert!(!state.paused);
    let mut first = fixture.engines.next().await;
    let mut second = fixture.engines.next().await;
    // Both are made ready at once: either may reach its engine first.
    if first.spec.task != task {
        std::mem::swap(&mut first, &mut second);
    }
    assert_eq!([&first.spec.task, &second.spec.task], [&task, &waiting]);
    assert!(matches!(&first.spec.start, Start::Resume { session, .. } if session == "s-1"));
    assert_eq!(
        fixture.view(&new).await.wait.unwrap().reason,
        CrewWaitReason::Seat
    );
    let news = fixture.news();
    assert!(news.contains("resumed all work"));
    assert!(
        !news.contains("paused all work"),
        "over before anyone heard"
    );
    assert!(
        fixture.leads.woken.lock().unwrap().is_empty(),
        "nobody is woken for it"
    );
}

#[tokio::test(start_paused = true)]
async fn a_pause_between_tries_keeps_the_task_from_trying_again() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Front").await;
    run.end(End::Transient { detail: "x".into() });
    fixture
        .until_that(&task, |view| {
            view.activity
                .as_ref()
                .is_some_and(|doing| doing.kind == cm_proto::CrewActivityKind::Retrying)
        })
        .await;
    fixture.crew.pause_all().await.unwrap();
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Waiting);
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert!(fixture.engines.is_idle().await);
}

#[tokio::test(start_paused = true)]
async fn stopping_a_goal_stops_its_lead_and_everything_of_it() {
    let fixture = fixture().await;
    let (working, mut run) = fixture.playing("Front").await;
    let waiting = fixture.start("Front").await;
    fixture.crew.stop_goal(&fixture.goal).await.unwrap();
    assert!(matches!(run.heard().await, Input::Stop));
    for task in [&working, &waiting] {
        let view = fixture.view(task).await;
        assert_eq!(view.state, CrewTaskState::Stopped);
        assert_eq!(view.stop.unwrap().reason, CrewStopReason::ByYou);
    }
    assert!(
        fixture
            .leads
            .asked
            .lock()
            .unwrap()
            .contains(&format!("interrupt {}", fixture.goal))
    );
    tokio::time::sleep(Duration::from_secs(10)).await;
    assert!(fixture.leads.woken.lock().unwrap().is_empty());
    assert!(
        fixture.news().contains("the person stopped it"),
        "it hears of it next time"
    );
}

#[tokio::test(start_paused = true)]
async fn news_within_three_seconds_come_as_one() {
    let fixture = fixture().await;
    let (first, one) = fixture.playing("Codex").await;
    let (second, two) = fixture.playing("Codex").await;
    one.end(End::Refused { detail: "x".into() });
    two.end(End::Refused { detail: "y".into() });
    fixture.until(&first, CrewTaskState::Stopped).await;
    fixture.until(&second, CrewTaskState::Stopped).await;
    assert!(fixture.leads.woken.lock().unwrap().is_empty(), "soon");
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(
        *fixture.leads.woken.lock().unwrap(),
        std::slice::from_ref(&fixture.goal)
    );
    let news = CrewForLead::news(fixture.crew.as_ref(), &fixture.goal).unwrap();
    assert!(news.text.contains(&first) && news.text.contains(&second));
    let again = CrewForLead::news(fixture.crew.as_ref(), &fixture.goal).unwrap();
    assert_eq!(news.ids, again.ids, "the same until they are told");
    fixture.crew.told(&fixture.goal, news.ids).await;
    assert!(CrewForLead::news(fixture.crew.as_ref(), &fixture.goal).is_none());
    // Archived, its lead is left alone.
    fixture
        .crew
        .update_goal(UpdateCrewGoal {
            goal: fixture.goal.clone(),
            title: None,
            is_archived: Some(true),
            base: None,
        })
        .await
        .unwrap();
    let task = fixture.start("Front").await;
    fixture
        .engines
        .next()
        .await
        .end(End::Refused { detail: "z".into() });
    fixture.until(&task, CrewTaskState::Stopped).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(fixture.leads.woken.lock().unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn the_lead_step_keeps_what_a_goal_shows() {
    let fixture = fixture().await;
    assert_eq!(
        *fixture.leads.asked.lock().unwrap(),
        [format!("start {}", fixture.goal)]
    );
    let goal = fixture
        .crew
        .update(
            &fixture.goal,
            LeadUpdate {
                state: Some(cm_proto::CrewGoalState::Running),
                session: Some("s-9".into()),
                lead: Some(fixture.account),
                host: Some(Some("h".into())),
                ..LeadUpdate::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(goal.session.as_deref(), Some("s-9"));
    assert_eq!(goal.lead.unwrap().name, "Boss");
    let known = CrewForLead::goal(fixture.crew.as_ref(), &fixture.goal).unwrap();
    assert_eq!(known.lead, Some(fixture.account));
    assert_eq!(fixture.crew.resting(fixture.account, None), None);
    fixture.crew.observed(fixture.account, None, None, None);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(fixture.crew.resting(fixture.account, None), Some(None));
    fixture
        .crew
        .end_rest(cm_proto::EndTeamRest {
            helper: Some(fixture.account),
            agent: None,
        })
        .await
        .unwrap();
    assert_eq!(fixture.crew.resting(fixture.account, None), None);
    let leads = fixture.crew.leads(&fixture.project);
    assert_eq!(leads.len(), 1);
    let brief = fixture.crew.brief(&fixture.goal);
    assert!(brief.contains("- Front: Lucky, 1 at once"), "{brief}");
}

#[tokio::test(start_paused = true)]
async fn lists_page_hundreds_without_reading_their_texts() {
    let fixture = fixture().await;
    let mut tasks = Vec::new();
    for _ in 0..60 {
        tasks.push(fixture.start("Codex").await);
    }
    // Most of them closed.
    let runs = [fixture.engines.next().await, fixture.engines.next().await];
    for run in runs {
        run.end(End::Exited { detail: "x".into() });
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    let query = |closed, after: Option<String>| CrewTasksQuery {
        goal: Some(fixture.goal.clone()),
        closed,
        after,
        limit: Some(25),
        ..CrewTasksQuery::default()
    };
    let first = fixture.crew.tasks(query(false, None)).await.unwrap();
    assert_eq!((first.tasks.len(), first.total), (25, 60));
    assert_eq!(first.tasks[0].id, tasks[59], "newest first");
    let second = fixture.crew.tasks(query(false, first.next)).await.unwrap();
    assert_eq!(second.tasks[0].id, tasks[34]);
    assert_eq!(
        fixture.crew.tasks(query(true, None)).await.unwrap().total,
        0
    );
    assert!(
        fixture
            .crew
            .tasks(query(false, Some("x".into())))
            .await
            .is_err()
    );
    assert!(fixture.crew.tasks(CrewTasksQuery::default()).await.is_err());
}

#[tokio::test(start_paused = true)]
async fn activity_is_told_at_most_four_times_a_second() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Front").await;
    let mut events = fixture.events.subscribe();
    for index in 0..200 {
        run.say(Output::Activity {
            kind: cm_proto::CrewActivityKind::Command,
            text: Some(format!("step {index}")),
        })
        .await;
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    let mut told = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let Event::CrewTask(view) = event
            && view.id == task
        {
            told.push(view);
        }
    }
    assert!((3..=7).contains(&told.len()), "{} in a second", told.len());
    let last = told.last().unwrap().activity.clone().unwrap();
    assert_eq!(last.text.as_deref(), Some("step 199"), "the latest is told");
}

#[tokio::test(start_paused = true)]
async fn what_is_erased_leaves_no_files() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Codex").await;
    run.say(Output::Items(vec![cm_proto::TeamJobItem::Text {
        text: "looking around".into(),
        group: None,
        parent: None,
    }]))
    .await;
    let folder = fixture
        .root
        .join("teams")
        .join(&fixture.project)
        .join("tasks");
    for _ in 0..500 {
        if folder.is_dir() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(folder.is_dir());
    fixture.crew.erased().await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(!folder.exists());
    assert!(
        fixture
            .leads
            .asked
            .lock()
            .unwrap()
            .contains(&format!("end {}", fixture.goal)),
        "and its conversation keeps nothing"
    );
    assert!(fixture.crew.task_view(&task).await.is_err() || fixture.crew.projects().is_empty());
}
