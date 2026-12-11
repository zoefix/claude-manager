//! Watches of the pilot's that go on, send its words, are asked twice or are many.

#![allow(clippy::unwrap_used)]

use std::fs;
use std::io::Write;
use std::path::Path;

use cm_proto::{
    ApiError, CrewProject, CrewTaskState, CrewWatchState, DEFAULT_CREW_WATCHES, MAX_CREW_WATCHES,
    MIN_CREW_WATCHES, UpdateCrewProject,
};
use jiff::{SignedDuration, Timestamp};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::tests::{id_of, led_by_boss, shared, worktree};
use crate::crew::engine::{End, Start};
use crate::crew::tests::Fixture;

fn after(start: Timestamp, minutes: i64) -> Timestamp {
    start + SignedDuration::from_mins(minutes)
}

fn append(path: &Path, text: &str) {
    let mut log = fs::OpenOptions::new().append(true).open(path).unwrap();
    log.write_all(text.as_bytes()).unwrap();
}

/// The goal's rows of `watch list`.
async fn listed(fixture: &Fixture) -> Vec<Value> {
    let listed = fixture.lead("watch", json!({"op": "list"})).await.unwrap();
    listed["watches"].as_array().unwrap().clone()
}

fn row<'a>(rows: &'a [Value], id: &str) -> &'a Value {
    rows.iter()
        .find(|row| row["id"] == id)
        .unwrap_or_else(|| panic!("{rows:?}"))
}

async fn refused(fixture: &Fixture, arguments: Value) -> String {
    fixture.lead("watch", arguments).await.unwrap_err()
}

async fn most_watches(fixture: &Fixture, most: u32) -> Result<CrewProject, ApiError> {
    fixture
        .crew
        .update_project(UpdateCrewProject {
            project: fixture.project.clone(),
            max_watches: Some(most),
            ..UpdateCrewProject::default()
        })
        .await
}

/// 09JFB2J1, SRPTGR5E: a watch that goes on is told of each change once, at most every so
/// often, without hurrying the pilot's turn; its count and last time stay in its row.
#[tokio::test]
async fn a_watch_that_goes_on_tells_each_change_once_and_rests_between() {
    let fixture = shared().await;
    led_by_boss(&fixture).await;
    let status = fixture.repo.join("status.txt");
    fs::write(&status, "1").unwrap();
    let answer = fixture
        .lead(
            "watch",
            json!({"file": "status.txt", "repeat": true, "every_minutes": 10}),
        )
        .await
        .unwrap();
    let id = id_of(&answer);
    assert!(
        answer["next"]
            .as_str()
            .unwrap()
            .contains("10 minutes apart"),
        "{answer}"
    );
    let start = Timestamp::now();
    fixture.crew.check_waits_at(start).await;
    assert!(
        !fixture.news().contains("What you watch"),
        "nothing changed"
    );

    fs::write(&status, "22").unwrap();
    fixture.crew.check_waits_at(start).await;
    let urgent = fixture.crew.news_now(&fixture.goal, true);
    assert!(
        urgent.is_none_or(|news| !news.text.contains("What you watch")),
        "it waits for the turn's end"
    );
    let news = fixture.read_news().await;
    assert!(
        news.contains(&format!(
            "What you watch ({id}) happened, 1 time so far; it goes on."
        )) && news.contains("the file changed"),
        "{news}"
    );

    // Changed again within ten minutes: told once they passed.
    fs::write(&status, "333").unwrap();
    fixture.crew.check_waits_at(after(start, 5)).await;
    assert!(!fixture.news().contains("What you watch"), "it rests");
    fixture.crew.check_waits_at(after(start, 10)).await;
    let news = fixture.read_news().await;
    assert!(
        news.contains(&format!("({id}) happened, 2 times so far")),
        "{news}"
    );
    fixture.crew.check_waits_at(after(start, 30)).await;
    assert!(!fixture.news().contains("What you watch"), "told once");
    let rows = listed(&fixture).await;
    let going = row(&rows, &id);
    assert_eq!(going["state"], "pending");
    assert_eq!(
        going["repeats"],
        json!({"every_minutes": 10, "times": 2, "last": after(start, 10)})
    );

    // Its time runs out: the pilot hears how often it held.
    fixture.crew.check_waits_at(after(start, 25 * 60)).await;
    let news = fixture.read_news().await;
    assert!(
        news.contains(&format!(
            "What you watch ({id}) ended as its time ran out; it happened 2 times."
        )),
        "{news}"
    );
    let rows = listed(&fixture).await;
    let ended = row(&rows, &id);
    assert_eq!(ended["state"], "expired");
    assert_eq!(ended["seen"], "the file changed");
}

/// SRPTGR5E: a log watch that goes on hears only lines written after it was asked, and after
/// a restart not those it heard of.
#[tokio::test]
async fn a_log_watch_that_goes_on_hears_new_lines_only_across_a_restart() {
    let mut fixture = shared().await;
    led_by_boss(&fixture).await;
    let log = fixture.repo.join("ci.log");
    fs::write(&log, "run 1: DONE\n").unwrap();
    let answer = fixture
        .lead(
            "watch",
            json!({"log": "ci.log", "contains": "DONE", "repeat": true, "every_minutes": 1}),
        )
        .await
        .unwrap();
    assert!(answer.get("met").is_none(), "{answer}");
    let id = id_of(&answer);
    let start = Timestamp::now();
    fixture.crew.check_waits_at(start).await;
    assert!(!fixture.news().contains("What you watch"), "an old line");

    append(&log, "run 2: DONE\n");
    fixture.crew.check_waits_at(start).await;
    let news = fixture.read_news().await;
    assert!(
        news.contains(&format!("({id}) happened, 1 time so far")),
        "{news}"
    );

    fixture.restart().await;
    fixture.crew.check_waits_at(after(start, 2)).await;
    assert!(!fixture.news().contains("What you watch"), "heard already");
    append(&log, "run 3: DONE\n");
    fixture.crew.check_waits_at(after(start, 4)).await;
    let news = fixture.read_news().await;
    assert!(
        news.contains(&format!("({id}) happened, 2 times so far")),
        "{news}"
    );
}

/// SRPTGR5E: what holds gives the pilot's words to a task of the goal as its `send` would,
/// one that stopped going on with them; the pilot hears where they went.
#[tokio::test(start_paused = true)]
async fn a_watch_sends_the_pilots_words_as_it_holds() {
    let fixture = shared().await;
    led_by_boss(&fixture).await;
    let (task, mut run) = fixture.playing("Front").await;
    worktree(&fixture, &task);
    let send = json!({"task": task, "text": "The deploy is done: test it."});
    let answer = fixture
        .lead("watch", json!({"file": "deploy.done", "then_send": send}))
        .await
        .unwrap();
    let id = id_of(&answer);
    fs::write(fixture.repo.join("deploy.done"), "ok").unwrap();
    fixture.crew.check_waits().await;
    let (_, text, _) = run.message().await;
    assert!(text.contains("The deploy is done: test it."), "{text}");
    let news = fixture.read_news().await;
    assert!(
        news.contains(&format!(
            "What you watch ({id}) happened.\nYour message went to “Do it” ({task})."
        )),
        "{news}"
    );

    // One that stopped goes on with them, as `send` has it.
    let (stopped, other) = fixture.playing("Codex").await;
    fixture
        .lead("stop", json!({"task": stopped}))
        .await
        .unwrap();
    other.end(End::Stopped);
    fixture.until(&stopped, CrewTaskState::Stopped).await;
    let send = json!({"task": stopped, "text": "Once more, please."});
    fixture
        .lead("watch", json!({"file": "deploy.again", "then_send": send}))
        .await
        .unwrap();
    fs::write(fixture.repo.join("deploy.again"), "ok").unwrap();
    fixture.crew.check_waits().await;
    let next = fixture.engines.next().await;
    assert_eq!(next.spec.task, stopped);
    let text = match &next.spec.start {
        Start::Resume { message, .. } => message.as_ref().map(|message| message.text.as_str()),
        Start::Fresh { prompt } => Some(prompt.as_str()),
    };
    assert!(
        text.is_some_and(|text| text.contains("Once more, please.")),
        "{:?}",
        next.spec.start
    );
}

/// SRPTGR5E: a task that left the goal is sent nothing; the pilot hears why.
#[tokio::test]
async fn a_watch_sends_nothing_to_a_task_that_left_the_goal() {
    let fixture = shared().await;
    led_by_boss(&fixture).await;
    let (_, _busy) = fixture.playing("Front").await;
    let task = fixture.start("Front").await;
    fixture.until(&task, CrewTaskState::Waiting).await;
    let send = json!({"task": task, "text": "Start now."});
    let answer = fixture
        .lead("watch", json!({"file": "ready", "then_send": send}))
        .await
        .unwrap();
    let id = id_of(&answer);
    let brief = json!({"title": "Login form", "brief": "Do it.\nWith tests."});
    let opened = fixture.lead("goals", brief).await.unwrap();
    let to = opened["goal"]["id"].as_str().unwrap().to_owned();
    fixture
        .lead("move", json!({"task": task, "goal": to}))
        .await
        .unwrap();

    fs::write(fixture.repo.join("ready"), "ok").unwrap();
    fixture.crew.check_waits().await;
    let news = fixture.read_news().await;
    assert!(
        news.contains(&format!(
            "What you watch ({id}) happened.\nYour message to {task} was not sent: {task} is a \
             task of another goal."
        )),
        "{news}"
    );
    let send = json!({"task": task, "text": "Go."});
    let error = refused(&fixture, json!({"file": "later", "then_send": send})).await;
    assert!(error.contains("another goal"), "{error}");
}

/// SRPTGR5E: what a watch that goes on, or sends, is refused.
#[tokio::test]
async fn what_a_watch_that_goes_on_or_sends_refuses() {
    let fixture = shared().await;
    led_by_boss(&fixture).await;
    let task = fixture.start("Codex").await;
    let cases = [
        (
            json!({"after_minutes": 5, "repeat": true}),
            "repeat goes with file, files or log",
        ),
        (
            json!({"pid": 1, "repeat": true}),
            "repeat goes with file, files or log",
        ),
        (
            json!({"file": "a", "every_minutes": 5}),
            "every_minutes goes with repeat",
        ),
        (
            json!({"file": "a", "repeat": true, "every_minutes": 0}),
            "every_minutes is 1 to",
        ),
        (
            json!({"file": "a", "then_send": {"task": "tnone1", "text": "Go."}}),
            "the goal has no task",
        ),
        (
            json!({"file": "a", "then_send": {"task": task, "text": "  "}}),
            "then_send's text is empty",
        ),
    ];
    for (arguments, expected) in cases {
        let error = refused(&fixture, arguments.clone()).await;
        assert!(error.contains(expected), "{arguments}: {error}");
    }
    assert!(listed(&fixture).await.is_empty());
}

/// 09JFB2J1: the same watch asked again takes no more room; the one there stays as it was.
#[tokio::test]
async fn the_same_watch_asked_again_is_the_one_there() {
    let fixture = shared().await;
    led_by_boss(&fixture).await;
    let asked = json!({"file": "a.txt", "label": "then merge"});
    let id = id_of(&fixture.lead("watch", asked.clone()).await.unwrap());
    let again = fixture.lead("watch", asked).await.unwrap();
    assert_eq!(id_of(&again), id);
    assert_eq!(again["already"], true);
    assert!(
        again["next"]
            .as_str()
            .unwrap()
            .contains("nothing was added or changed"),
        "{again}"
    );
    let other = fixture
        .lead("watch", json!({"file": "./a.txt", "repeat": true}))
        .await
        .unwrap();
    assert_eq!(id_of(&other), id);
    assert!(
        other["next"].as_str().unwrap().contains("was not changed"),
        "{other}"
    );
    let rows = listed(&fixture).await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(rows[0].get("repeats").is_none(), "{rows:?}");
    assert_eq!(rows[0]["note"], "then merge");

    let b = fixture
        .lead("watch", json!({"file": "b.txt"}))
        .await
        .unwrap();
    assert_ne!(id_of(&b), id);
}

/// SRPTGR5E: cancel ends several at once, each on its own.
#[tokio::test]
async fn cancel_ends_several_at_once() {
    let fixture = shared().await;
    led_by_boss(&fixture).await;
    let mut ids = Vec::new();
    for file in ["a", "b", "c"] {
        let answer = fixture.lead("watch", json!({"file": file})).await.unwrap();
        ids.push(id_of(&answer));
    }
    let cancel = json!({"op": "cancel", "ids": [ids[0], ids[1], ids[0], "wnone1"]});
    let answer = fixture.lead("watch", cancel).await.unwrap();
    assert_eq!(answer["cancelled"], json!([ids[0], ids[1]]));
    let failed = answer["failed"].as_array().unwrap();
    assert_eq!(failed.len(), 1, "{answer}");
    assert_eq!(failed[0]["id"], "wnone1");
    assert!(
        failed[0]["error"]
            .as_str()
            .unwrap()
            .contains("no such watch"),
        "{answer}"
    );
    let project = fixture.crew.watches(&fixture.project).await.unwrap();
    let pending: Vec<&str> = project
        .iter()
        .filter(|watch| watch.state == CrewWatchState::Pending)
        .map(|watch| watch.id.as_str())
        .collect();
    assert_eq!(pending, [ids[2].as_str()]);

    let many: Vec<String> = (0..33).map(|number| format!("w{number:05}")).collect();
    let error = refused(&fixture, json!({"op": "cancel", "ids": many})).await;
    assert!(error.contains("at most 32"), "{error}");
}

/// 09JFB2J1: how many watches a pilot keeps at once is the person's setting of the project,
/// 8 to 128; a member's wait takes none of it.
#[tokio::test(start_paused = true)]
async fn the_project_sets_how_many_watches_its_pilot_keeps() {
    let fixture = shared().await;
    led_by_boss(&fixture).await;
    let project = fixture.crew.project(&fixture.project).unwrap();
    assert_eq!(project.view.max_watches, DEFAULT_CREW_WATCHES);
    for wrong in [MIN_CREW_WATCHES - 1, MAX_CREW_WATCHES + 1] {
        let error = most_watches(&fixture, wrong).await.unwrap_err();
        assert!(error.message.contains("8 to 128"), "{error:?}");
    }
    let most = most_watches(&fixture, MAX_CREW_WATCHES).await.unwrap();
    assert_eq!(most.max_watches, MAX_CREW_WATCHES);
    let least = most_watches(&fixture, MIN_CREW_WATCHES).await.unwrap();
    assert_eq!(least.max_watches, MIN_CREW_WATCHES);

    for minutes in 0..MIN_CREW_WATCHES {
        fixture
            .lead("watch", json!({"after_minutes": 30 + minutes}))
            .await
            .unwrap();
    }
    let error = refused(&fixture, json!({"after_minutes": 60})).await;
    assert!(
        error.contains("8 watches pending")
            && error.contains("the person's setting")
            && error.contains("op list"),
        "{error}"
    );
    let (task, run) = fixture.playing("Front").await;
    worktree(&fixture, &task);
    fixture
        .member(&task, "wait", json!({"after_minutes": 60}))
        .await
        .unwrap();
    run.turn_ended("Waiting.").await;

    most_watches(&fixture, MIN_CREW_WATCHES + 1).await.unwrap();
    fixture
        .lead("watch", json!({"after_minutes": 60}))
        .await
        .unwrap();
}
