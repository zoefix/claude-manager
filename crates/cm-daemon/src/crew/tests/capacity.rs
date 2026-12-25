//! What holds new starts besides the workers' own state (`docs/crew.md`): quota nearly used up,
//! and every conversation the crew may keep in use.

use std::sync::atomic::Ordering;
use std::time::Duration;

use cm_proto::{
    CrewTaskState, CrewWaitReason, CrewWorker, Event, NoticeCode, TeamMemberRef, TeamQuotaReading,
    TeamQuotaSource, TeamQuotaWindow,
};
use jiff::{SignedDuration, Timestamp};
use pretty_assertions::assert_eq;

use super::{Fixture, fixture};
use crate::crew::engine::{End, Start};

#[tokio::test(start_paused = true)]
async fn a_task_that_finds_every_chat_in_use_waits_and_the_lead_hears_once_if_it_lasts() {
    let fixture = fixture().await;
    let task = fixture.start("Front").await;
    let run = fixture.engines.next().await;
    fixture.engines.room.store(0, Ordering::SeqCst);
    run.end(End::ChatsFull);
    let view = fixture.until_that(&task, |view| view.wait.is_some()).await;
    assert_eq!(view.state, CrewTaskState::Waiting);
    assert_eq!(view.wait.unwrap().reason, CrewWaitReason::Chats);
    fixture.crew.check_chats().await;
    assert!(fixture.engines.is_idle().await);
    assert_eq!(fixture.news(), "", "it neither stopped nor lasted");

    tokio::time::sleep(Duration::from_secs(5 * 60)).await;
    fixture.crew.check_chats().await;
    let news = fixture.read_news().await;
    assert!(
        news.contains("so these wait") && news.contains(&task),
        "{news}"
    );
    fixture.crew.check_chats().await;
    assert_eq!(fixture.news(), "", "once");

    // One frees: it starts again, as new.
    fixture.engines.room.store(1, Ordering::SeqCst);
    fixture.crew.check_chats().await;
    let run = fixture.engines.next().await;
    assert_eq!(run.spec.task, task);
    assert!(matches!(run.spec.start, Start::Fresh { .. }));
}

async fn front(fixture: &Fixture) -> CrewWorker {
    let worker = TeamMemberRef::Account(fixture.other);
    let workers = fixture.crew.workers().await.unwrap();
    workers
        .into_iter()
        .find(|shown| shown.worker == worker)
        .unwrap()
}

#[tokio::test(start_paused = true)]
async fn a_nearly_full_window_holds_new_starts_and_warns_once_until_told_to_start_anyway() {
    let fixture = fixture().await;
    let worker = TeamMemberRef::Account(fixture.other);
    let resets_at = Timestamp::now() + SignedDuration::from_hours(2);
    let reading = |window, percent| TeamQuotaReading {
        window,
        minutes: None,
        name: None,
        source: Some(TeamQuotaSource::ClaudeCode),
        used_percent: Some(percent),
        resets_at: Some(resets_at),
        is_limited: false,
        is_stale: false,
        observed_at: Timestamp::now(),
        runs_out_at: None,
    };
    let five_hour = |percent| vec![reading(TeamQuotaWindow::FiveHour, percent)];
    // 駕駛員 hears of it where the goal has work.
    let (_, _other) = fixture.playing("Codex").await;
    let mut events = fixture.events.subscribe();
    fixture.team.observe_readings(&worker, five_hour(92)).await;
    fixture.crew.watch_quota().await;
    let news = fixture.read_news().await;
    assert!(news.contains("has used 92% of its 5-hour limit"), "{news}");
    assert!(
        news.contains("New tasks on it wait for the reset."),
        "{news}"
    );
    let notice = std::iter::from_fn(|| events.try_recv().ok())
        .find_map(|event| match event {
            Event::Notice(notice) if notice.code == NoticeCode::CrewQuotaNearlyFull => Some(notice),
            _ => None,
        })
        .expect("the person is told too");
    assert_eq!(notice.instance, Some(fixture.other));
    let said = |key: &str| notice.params.get(key).map(String::as_str);
    assert_eq!(
        (said("name"), said("window"), said("percent"), said("level")),
        (Some("Lucky"), Some("five_hour"), Some("92"), Some("90"))
    );
    assert_eq!(said("resetsAt"), Some(resets_at.to_string().as_str()));
    assert_eq!(said("holds"), Some("true"));

    assert!(front(&fixture).await.holds_new_starts);
    let task = fixture.start("Front").await;
    let wait = fixture
        .until_that(&task, |view| view.wait.is_some())
        .await
        .wait
        .unwrap();
    assert_eq!(
        (wait.reason, wait.until),
        (CrewWaitReason::Quota, Some(resets_at))
    );
    fixture.crew.watch_quota().await;
    assert_eq!(fixture.news(), "", "once for this reset");

    fixture
        .crew
        .end_rest(TeamMemberRef::Account(fixture.other).into())
        .await
        .unwrap();
    assert_eq!(fixture.engines.next().await.spec.task, task);
    assert!(!front(&fixture).await.holds_new_starts);

    // The higher level is warned of too, and holds nothing until the window resets.
    fixture.team.observe_readings(&worker, five_hour(96)).await;
    fixture.crew.watch_quota().await;
    let news = fixture.read_news().await;
    assert!(news.contains("has used 96%"), "{news}");
    assert!(news.contains("New tasks still start on it."), "{news}");
    assert!(!front(&fixture).await.holds_new_starts);
    // A week is warned of at 90% and holds only from 95%.
    let weekly = vec![reading(TeamQuotaWindow::Weekly, 92)];
    fixture.team.observe_readings(&worker, weekly).await;
    let mut events = fixture.events.subscribe();
    fixture.crew.watch_quota().await;
    let news = fixture.read_news().await;
    assert!(news.contains("has used 92% of its week limit"), "{news}");
    assert!(news.contains("New tasks still start on it."), "{news}");
    let holds = std::iter::from_fn(|| events.try_recv().ok()).find_map(|event| match event {
        Event::Notice(notice) if notice.code == NoticeCode::CrewQuotaNearlyFull => {
            notice.params.get("holds").cloned()
        }
        _ => None,
    });
    assert_eq!(holds.as_deref(), Some("false"));
    assert!(!front(&fixture).await.holds_new_starts);
}
