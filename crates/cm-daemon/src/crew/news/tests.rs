//! The pace of 駕駛員's news on a project (`docs/crew.md`〈規則〉 7): what cannot wait at once,
//! questions together every two minutes at most, the rest every five.
// The fixture runs git and Mac paths.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::time::Duration;

use cm_proto::UpdateCrewProject;
use pretty_assertions::assert_eq;
use serde_json::json;

use super::News;
use crate::crew::tests::{Fixture, fixture};

const MINUTE: Duration = Duration::from_secs(60);
/// Past the three seconds that news which comes together waits.
const TOGETHER: Duration = Duration::from_secs(4);

fn done(task: &str) -> News {
    News::Done {
        task: task.into(),
        title: "Page".into(),
        member: "Front".into(),
        failed: false,
        report: "Done.".into(),
        standing: None,
        conclusion: None,
        for_lead: None,
        for_boss: None,
        variant: None,
        next: None,
        verdict: None,
        comments: 0,
    }
}

fn asked(task: &str, command: &str) -> News {
    News::Question {
        task: task.into(),
        title: "Release".into(),
        member: "Codex".into(),
        question: format!("To ship {task}."),
        options: Vec::new(),
        command: Some(command.into()),
        asked: Some(format!("q-{task}")),
        summary: None,
        held: None,
        script: None,
    }
}

fn stopped(task: &str) -> News {
    News::Stopped {
        task: task.into(),
        title: "API".into(),
        member: "Front".into(),
        reason: "error".into(),
        detail: None,
    }
}

fn watched(watch: &str) -> News {
    News::Watch {
        watch: watch.into(),
        what: "file build/done".into(),
        met: true,
        is_cancelled: false,
        detail: None,
        note: None,
        times: None,
        sent: None,
    }
}

async fn tell(fixture: &Fixture, news: News) {
    fixture.crew.tell(&fixture.goal, news, true).await;
}

/// What goes in now, in the middle of a turn or between turns; empty for nothing.
fn now(fixture: &Fixture, is_turn_on: bool) -> String {
    fixture
        .crew
        .news_now(&fixture.goal, is_turn_on)
        .map(|news| news.text)
        .unwrap_or_default()
}

/// Claude Code takes what goes in between turns, as one message.
async fn take(fixture: &Fixture) -> String {
    let news = fixture.crew.news_now(&fixture.goal, false).unwrap();
    fixture.crew.news_told(&fixture.goal, news.ids).await;
    news.text
}

fn woken(fixture: &Fixture) -> usize {
    let woken = fixture.leads.woken.lock().unwrap();
    woken.iter().filter(|goal| **goal == fixture.goal).count()
}

async fn pace(fixture: &Fixture, minutes: u32) {
    fixture
        .crew
        .update_project(UpdateCrewProject {
            project: fixture.project.clone(),
            news_minutes: Some(minutes),
            ..UpdateCrewProject::default()
        })
        .await
        .unwrap();
}

fn names(text: &str, ids: &[&str]) -> bool {
    ids.iter().all(|id| text.contains(&format!("({id})")))
}

/// 09JFB2J1, SRPTGR5E.
#[tokio::test(start_paused = true)]
async fn in_the_middle_of_a_turn_only_what_cannot_wait_goes_in_at_once() {
    let fixture = fixture().await;
    assert_eq!(fixture.news(), "");
    tell(&fixture, watched("w1")).await;
    tell(&fixture, done("t00001")).await;
    tell(&fixture, asked("t00002", "git push")).await;
    tell(&fixture, stopped("t00003")).await;

    let at_once = now(&fixture, true);
    assert!(names(&at_once, &["t00003"]), "{at_once}");
    assert!(!at_once.contains("(t00002)") && !at_once.contains("(t00001)"));
    assert!(!at_once.contains("(w1)"), "{at_once}");

    tokio::time::sleep(2 * MINUTE).await;
    let asks = now(&fixture, true);
    assert!(names(&asks, &["t00003", "t00002"]), "{asks}");
    assert!(
        !asks.contains("(t00001)") && !asks.contains("(w1)"),
        "{asks}"
    );
    assert!(asks.find("(t00003)") < asks.find("(t00002)"), "{asks}");

    tokio::time::sleep(3 * MINUTE).await;
    let all = now(&fixture, true);
    assert!(names(&all, &["t00003", "t00002", "t00001", "w1"]), "{all}");
}

/// 09JFB2J1, SRPTGR5E.
#[tokio::test(start_paused = true)]
async fn questions_that_come_within_two_minutes_go_in_as_one_with_each_command_once() {
    let fixture = fixture().await;
    tell(&fixture, asked("t00001", "git push")).await;
    tokio::time::sleep(TOGETHER).await;
    assert_eq!(woken(&fixture), 1, "the first after a quiet gap at once");
    assert!(names(&take(&fixture).await, &["t00001"]));

    tokio::time::sleep(Duration::from_secs(30)).await;
    tell(&fixture, asked("t00002", "git push origin main")).await;
    tell(&fixture, asked("t00004", "npm publish")).await;
    tell(&fixture, asked("t00003", "git push origin main")).await;
    tokio::time::sleep(TOGETHER).await;
    assert_eq!(now(&fixture, false), "");
    assert_eq!(woken(&fixture), 1);

    // Two minutes after the last went in.
    tokio::time::sleep(MINUTE + Duration::from_secs(22)).await;
    assert_eq!(woken(&fixture), 1);
    tokio::time::sleep(Duration::from_secs(10)).await;
    assert_eq!(woken(&fixture), 2);
    let together = take(&fixture).await;
    assert_eq!(together.matches("[Crew update]").count(), 1);
    let at = |text: &str| together.find(text).unwrap();
    assert!(at("(t00002)") < at("(t00003)") && at("(t00003)") < at("(t00004)"));
    assert!(together.contains("Codex asks to run the same command for “Release” (t00003)."));
    assert_eq!(
        together.matches("git push origin main").count(),
        1,
        "{together}"
    );
}

/// 09JFB2J1, SRPTGR5E.
#[tokio::test(start_paused = true)]
async fn reports_and_what_is_watched_come_together_every_five_minutes() {
    let fixture = fixture().await;
    tell(&fixture, done("t00001")).await;
    tokio::time::sleep(TOGETHER).await;
    assert_eq!(woken(&fixture), 1, "the first after a quiet gap at once");
    take(&fixture).await;

    tokio::time::sleep(MINUTE).await;
    tell(&fixture, watched("w1")).await;
    tokio::time::sleep(MINUTE).await;
    tell(&fixture, done("t00002")).await;
    tokio::time::sleep(2 * MINUTE + Duration::from_secs(50)).await;
    assert_eq!(now(&fixture, false), "");
    assert_eq!(woken(&fixture), 1);

    tokio::time::sleep(Duration::from_secs(20)).await;
    assert_eq!(woken(&fixture), 2);
    let together = take(&fixture).await;
    assert!(names(&together, &["w1", "t00002"]), "{together}");
    assert_eq!(together.matches("[Crew update]").count(), 1);

    // A quiet gap later, the next goes in at once again.
    tokio::time::sleep(6 * MINUTE).await;
    tell(&fixture, done("t00003")).await;
    tokio::time::sleep(TOGETHER).await;
    assert_eq!(woken(&fixture), 3);
    assert!(names(&now(&fixture, false), &["t00003"]));
}

/// 09JFB2J1, SRPTGR5E.
#[tokio::test(start_paused = true)]
async fn what_wakes_the_lead_takes_what_waits_along() {
    let fixture = fixture().await;
    tell(&fixture, done("t00001")).await;
    take(&fixture).await;
    tell(&fixture, done("t00002")).await;
    assert_eq!(now(&fixture, false), "");
    tell(&fixture, stopped("t00003")).await;
    let along = now(&fixture, false);
    assert!(names(&along, &["t00003", "t00002"]), "{along}");
    assert!(along.find("(t00003)") < along.find("(t00002)"));
    assert!(!now(&fixture, true).contains("(t00002)"));
}

/// 09JFB2J1, SRPTGR5E.
#[tokio::test(start_paused = true)]
async fn at_zero_minutes_news_comes_as_it_always_did() {
    let fixture = fixture().await;
    pace(&fixture, 0).await;
    tell(&fixture, done("t00001")).await;
    tokio::time::sleep(TOGETHER).await;
    assert_eq!(woken(&fixture), 1);
    take(&fixture).await;

    tell(&fixture, done("t00002")).await;
    tell(&fixture, asked("t00003", "git push")).await;
    tell(&fixture, asked("t00004", "git push")).await;
    tell(&fixture, watched("w1")).await;
    tokio::time::sleep(TOGETHER).await;
    assert_eq!(woken(&fixture), 2, "no gap");
    let in_turn = now(&fixture, true);
    assert!(names(&in_turn, &["t00003", "t00004", "w1"]), "{in_turn}");
    assert!(!in_turn.contains("(t00002)"), "{in_turn}");
    let all = now(&fixture, false);
    let at = |id: &str| all.find(&format!("({id})")).unwrap();
    assert!(
        at("t00002") < at("t00003") && at("t00004") < at("w1"),
        "as they came"
    );
    assert!(!all.contains("same command"), "{all}");
}

/// 09JFB2J1, SRPTGR5E.
#[tokio::test(start_paused = true)]
async fn what_waits_outlives_a_restart_and_goes_in_then() {
    let mut fixture = fixture().await;
    tell(&fixture, done("t00001")).await;
    take(&fixture).await;
    tell(&fixture, done("t00002")).await;
    tell(&fixture, watched("w1")).await;
    assert_eq!(now(&fixture, false), "");
    let before = woken(&fixture);

    fixture.restart().await;
    assert_eq!(woken(&fixture), before + 1);
    let kept = now(&fixture, false);
    assert!(names(&kept, &["t00002", "w1"]), "{kept}");
}

/// 09JFB2J1, SRPTGR5E.
#[tokio::test(start_paused = true)]
async fn the_lead_takes_what_waits_when_it_asks_and_the_pace_goes_on() {
    let fixture = fixture().await;
    tell(&fixture, done("t00001")).await;
    take(&fixture).await;
    tell(&fixture, done("t00002")).await;
    tell(&fixture, asked("t00003", "git push")).await;
    tell(&fixture, stopped("t00004")).await;

    let pulled = fixture.lead("tasks", json!({"news": true})).await.unwrap();
    let text = pulled["news"].as_str().unwrap();
    assert!(names(text, &["t00002", "t00003", "t00004"]), "{text}");
    assert!(text.find("(t00004)") < text.find("(t00003)"), "{text}");
    assert_eq!(fixture.news(), "");
    let again = fixture.lead("tasks", json!({"news": true})).await.unwrap();
    assert!(again["news"].is_null(), "{again}");

    tell(&fixture, done("t00005")).await;
    assert_eq!(now(&fixture, false), "", "it waits the rest of the gap");
}

/// 09JFB2J1, SRPTGR5E.
#[tokio::test]
async fn the_person_sets_the_pace_and_it_is_kept() {
    let mut fixture = fixture().await;
    let minutes = |fixture: &Fixture| {
        let project = fixture.crew.project(&fixture.project).unwrap();
        project.view.news_minutes
    };
    assert_eq!(minutes(&fixture), 5);
    let refused = fixture
        .crew
        .update_project(UpdateCrewProject {
            project: fixture.project.clone(),
            news_minutes: Some(61),
            ..UpdateCrewProject::default()
        })
        .await
        .unwrap_err();
    assert_eq!(refused.param("reason"), Some("range"));
    assert_eq!(refused.param("limit"), Some("60"));
    pace(&fixture, 0).await;
    fixture.restart().await;
    assert_eq!(minutes(&fixture), 0);
    pace(&fixture, 60).await;
    fixture.restart().await;
    assert_eq!(minutes(&fixture), 60);
}
