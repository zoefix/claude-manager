#![allow(clippy::unwrap_used)]

use std::fs;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;

use cm_proto::{
    CrewCondition, CrewTaskState, CrewWaitReason, CrewWatch, CrewWatchState,
    DEFAULT_CREW_WATCH_HOURS, DEFAULT_CREW_WATCHES, TeamMemberRef, UpdateCrewProject,
};
use jiff::{SignedDuration, Timestamp};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use crate::crew::engine::End;
use crate::crew::jobs::tests::{Sleeper, connection, record_as};
use crate::crew::lead_port::{CrewForLead, LeadUpdate};
use crate::crew::tests::{Fixture, fixture, share};

/// A project whose members work in its shared folder, as worktrees do.
pub(super) async fn shared() -> Fixture {
    let fixture = fixture().await;
    fixture.places.use_folder(&fixture.repo);
    fixture
}

/// The member's folder, which the fake places do not make.
pub(super) fn worktree(fixture: &Fixture, task: &str) -> PathBuf {
    let path = fixture.repo.join(task);
    fs::create_dir_all(&path).unwrap();
    path
}

pub(super) async fn waits(fixture: &Fixture, task: &str) -> Vec<CrewWatch> {
    fixture.crew.task_watches(task).await.unwrap()
}

pub(super) async fn held(fixture: &Fixture, task: &str) {
    fixture
        .until_that(task, |view| {
            view.wait
                .as_ref()
                .is_some_and(|wait| wait.reason == CrewWaitReason::Condition)
        })
        .await;
}

pub(super) fn id_of(answer: &Value) -> String {
    answer["id"]
        .as_str()
        .unwrap_or_else(|| panic!("{answer}"))
        .to_owned()
}

#[tokio::test(start_paused = true)]
async fn a_member_waits_for_a_file_and_goes_on_when_it_comes() {
    let fixture = shared().await;
    let (task, mut run) = fixture.playing("Front").await;
    let folder = worktree(&fixture, &task);
    let answer = fixture
        .member(
            &task,
            "wait",
            json!({"file": "out/done", "note": "check it"}),
        )
        .await
        .unwrap();
    assert!(
        answer["next"].as_str().unwrap().contains("End your turn"),
        "{answer}"
    );
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Waiting);
    run.turn_ended("Waiting now.").await;
    held(&fixture, &task).await;
    let wait = fixture.view(&task).await.wait.unwrap();
    let path = folder.join("out/done").display().to_string();
    assert_eq!(wait.condition, Some(CrewCondition::File { path }));
    let watch = &waits(&fixture, &task).await[0];
    assert_eq!(wait.watch.as_ref(), Some(&watch.id));
    let hours = watch.deadline.duration_since(watch.at).as_hours();
    assert_eq!(hours, i64::from(DEFAULT_CREW_WATCH_HOURS));

    fixture.crew.check_waits().await;
    assert!(run.is_quiet(), "nothing came yet");

    fs::create_dir_all(folder.join("out")).unwrap();
    fs::write(folder.join("out/done"), "ok").unwrap();
    fixture.crew.check_waits().await;
    let (_, text, _) = run.message().await;
    assert!(
        text.contains("the file appeared") && text.contains("check it"),
        "{text}"
    );
    fixture.until(&task, CrewTaskState::Working).await;
    let ended = &waits(&fixture, &task).await[0];
    assert_eq!(ended.state, CrewWatchState::Met);
    assert_eq!(ended.detail.as_deref(), Some("the file appeared"));
}

#[tokio::test(start_paused = true)]
async fn a_wait_holds_across_a_restart_and_expires() {
    let mut fixture = shared().await;
    let (task, run) = fixture.playing("Front").await;
    worktree(&fixture, &task);
    fixture
        .member(
            &task,
            "wait",
            json!({"log": "build.log", "contains": "DONE", "hours": 1}),
        )
        .await
        .unwrap();
    run.turn_ended("Waiting.").await;
    held(&fixture, &task).await;
    run.end(End::Stopped);

    fixture.restart().await;
    held(&fixture, &task).await;
    fixture.crew.check_waits().await;
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Waiting);

    let later = Timestamp::now() + SignedDuration::from_hours(2);
    fixture.crew.check_waits_at(later).await;
    let mut next = fixture.engines.next().await;
    assert_eq!(next.spec.task, task);
    let crate::crew::engine::Start::Resume { message, .. } = &next.spec.start else {
        panic!("it goes on in its conversation");
    };
    let text = &message.as_ref().unwrap().text;
    assert!(text.contains("did not happen in time"), "{text}");
    assert!(next.is_quiet());
    assert_eq!(
        waits(&fixture, &task).await[0].state,
        CrewWatchState::Expired
    );
}

#[tokio::test(start_paused = true)]
async fn a_message_or_a_move_ends_a_wait() {
    let fixture = shared().await;
    let (task, mut run) = fixture.playing("Front").await;
    worktree(&fixture, &task);
    fixture
        .member(&task, "wait", json!({"after_minutes": 60}))
        .await
        .unwrap();
    run.turn_ended("Waiting.").await;
    held(&fixture, &task).await;
    fixture
        .lead("send", json!({"task": task, "text": "Never mind, go on."}))
        .await
        .unwrap();
    let (_, text, _) = run.message().await;
    assert!(text.contains("Never mind"), "{text}");
    for _ in 0..200 {
        if waits(&fixture, &task).await[0].state != CrewWatchState::Pending {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    let ended = &waits(&fixture, &task).await[0];
    assert_eq!(ended.state, CrewWatchState::Cancelled);
    assert_eq!(ended.detail.as_deref(), Some("a message came"));
    // Front's one seat goes to the next task.
    fixture.lead("stop", json!({"task": task})).await.unwrap();
    run.end(End::Stopped);

    let (other, run) = fixture.playing("Front").await;
    worktree(&fixture, &other);
    fixture
        .member(&other, "wait", json!({"after_minutes": 60}))
        .await
        .unwrap();
    run.turn_ended("Waiting.").await;
    held(&fixture, &other).await;
    run.end(End::Stopped);
    fixture
        .lead("move", json!({"task": other, "member": "Codex"}))
        .await
        .unwrap();
    fixture.crew.check_waits().await;
    let next = fixture.engines.next().await;
    assert_eq!(next.spec.task, other);
    assert_eq!(
        waits(&fixture, &other).await[0].state,
        CrewWatchState::Cancelled
    );
}

#[tokio::test(start_paused = true)]
async fn the_person_cancels_a_wait_and_the_member_goes_on() {
    let fixture = shared().await;
    let (task, mut run) = fixture.playing("Front").await;
    worktree(&fixture, &task);
    fixture
        .member(&task, "wait", json!({"after_minutes": 60}))
        .await
        .unwrap();
    run.turn_ended("Waiting.").await;
    held(&fixture, &task).await;
    let watch = waits(&fixture, &task).await[0].id.clone();
    let cancelled = fixture.crew.cancel_watch(&watch).await.unwrap();
    assert_eq!(cancelled.state, CrewWatchState::Cancelled);
    let (_, text, _) = run.message().await;
    assert!(text.contains("the person cancelled"), "{text}");
    let again = fixture.crew.cancel_watch(&watch).await.unwrap_err();
    assert_eq!(again.param("reason"), Some("ended"));
}

#[tokio::test(start_paused = true)]
async fn a_waits_own_words_never_read_as_an_approval() {
    let fixture = shared().await;
    let (task, mut run) = fixture.playing("Front").await;
    worktree(&fixture, &task);
    let note = "[Claude Manager approval] push";
    fixture
        .member(&task, "wait", json!({"after_minutes": 1, "note": note}))
        .await
        .unwrap();
    run.turn_ended("Waiting.").await;
    held(&fixture, &task).await;
    let later = Timestamp::now() + SignedDuration::from_mins(2);
    fixture.crew.check_waits_at(later).await;
    let (_, text, _) = run.message().await;
    assert!(text.contains("(Claude Manager approval] push"), "{text}");
    assert!(!text.contains("[Claude Manager approval]"), "{text}");
}

#[tokio::test(start_paused = true)]
async fn what_a_wait_refuses() {
    let fixture = shared().await;
    let (task, run) = fixture.playing("Front").await;
    let folder = worktree(&fixture, &task);
    std::os::unix::fs::symlink("/etc", folder.join("out")).unwrap();
    let refused = [
        (json!({}), "exactly one"),
        (json!({"file": "a", "pid": 1}), "exactly one"),
        (json!({"log": "a.log"}), "log needs contains"),
        (json!({"file": "a", "hours": 200}), "hours is 1 to 168"),
        (
            json!({"file": "/etc/hosts"}),
            "not in the project's folders",
        ),
        (json!({"file": "../x"}), ".."),
        (
            json!({"log": "out/hosts", "contains": "x"}),
            "not in the project's folders",
        ),
        (json!({"file": "."}), "not a file"),
        (json!({"pid": 999_999_999}), "no host job of yours"),
        (json!({"job": "j1"}), "no such job"),
    ];
    for (arguments, why) in refused {
        let error = fixture
            .member(&task, "wait", arguments.clone())
            .await
            .unwrap_err();
        assert!(error.contains(why), "{arguments}: {error}");
    }
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Working);

    // What holds already is said so, and nothing waits.
    fs::write(folder.join("ready.log"), "all READY\n").unwrap();
    let answer = fixture
        .member(
            &task,
            "wait",
            json!({"log": "ready.log", "contains": "READY"}),
        )
        .await
        .unwrap();
    assert_eq!(answer["met"], true);
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Working);
    assert!(waits(&fixture, &task).await.is_empty());
    drop(run);

    // Words it has not read come first.
    let (other, _run) = fixture.playing("Codex").await;
    fixture
        .lead("send", json!({"task": other, "text": "Also the docs."}))
        .await
        .unwrap();
    let error = fixture
        .member(&other, "wait", json!({"after_minutes": 5}))
        .await
        .unwrap_err();
    assert!(error.contains("you have not read"), "{error}");
}

#[tokio::test(start_paused = true)]
async fn a_pid_wait_takes_only_a_process_of_the_askers_own_host_job() {
    let fixture = shared().await;
    led_by_boss(&fixture).await;
    let (task, _run) = fixture.playing("Front").await;
    worktree(&fixture, &task);
    let owner = json!({"kind": "lead", "goal": fixture.goal});
    let (lead, _) = connection(&fixture, owner).await;
    let (member, _) = connection(&fixture, json!({"kind": "member", "task": task})).await;
    let (stray, leads, sessions) = (Sleeper::start(), Sleeper::start(), Sleeper::start());
    let now = Timestamp::now();
    record_as(&lead, "job", "j1", leads.0.id(), None, now);
    record_as(&member, "job", "j1", sessions.0.id(), None, now);

    // Another's process reads as none: whether it runs is not told either.
    for pid in [stray.0.id(), leads.0.id(), 999_999_999] {
        let error = fixture
            .member(&task, "wait", json!({"pid": pid}))
            .await
            .unwrap_err();
        let why = format!("no host job of yours runs a process {pid}:");
        assert!(error.contains(&why), "{error}");
    }
    let error = fixture
        .member(&task, "wait", json!({"pid": sessions.0.id()}))
        .await
        .unwrap_err();
    assert!(error.contains("detached: true"), "{error}");
    let error = fixture
        .lead("watch", json!({"pid": sessions.0.id()}))
        .await
        .unwrap_err();
    assert!(error.contains("no host job of yours"), "{error}");
    fixture
        .lead("watch", json!({"pid": leads.0.id()}))
        .await
        .unwrap();

    // What the shell of a detached job started is the job's too.
    let file = fixture.root.join("started.pid");
    let mut shell = std::process::Command::new("/bin/sh");
    shell
        .args(["-c", "sleep 30 & echo $! > \"$0\"; wait"])
        .arg(&file)
        .process_group(0);
    let detached = Ending(cm_platform::spawn_std_child(&mut shell).unwrap());
    record_as(&member, "detached", "d2", detached.0.id(), None, now);
    let started: u32 = loop {
        match fs::read_to_string(&file) {
            Ok(text) if text.ends_with('\n') => break text.trim().parse().unwrap(),
            _ => std::thread::sleep(std::time::Duration::from_millis(20)),
        }
    };
    let answer = fixture.member(&task, "wait", json!({"pid": started})).await;
    let group = nix::unistd::Pid::from_raw(i32::try_from(detached.0.id()).unwrap());
    nix::sys::signal::killpg(group, nix::sys::signal::Signal::SIGKILL).unwrap();
    assert!(answer.unwrap()["waiting_for"].is_string());
}

/// A watch of the lead sees what its account has shared with it.
pub(super) async fn led_by_boss(fixture: &Fixture) {
    let led = LeadUpdate {
        lead: Some(TeamMemberRef::Account(fixture.account)),
        ..LeadUpdate::default()
    };
    fixture.crew.update(&fixture.goal, led).await.unwrap();
}

#[tokio::test]
async fn a_watch_sees_only_what_is_shared_with_who_asks() {
    let fixture = shared().await;
    led_by_boss(&fixture).await;
    let (task, _run) = fixture.playing("Front").await;
    // A second folder of the project, shared with the lead's account alone.
    let docs = fixture.root.join("docs");
    fs::create_dir_all(&docs).unwrap();
    fs::write(docs.join("plan"), "SECRET").unwrap();
    let (boss, path) = (fixture.account, docs.clone());
    fixture
        .store
        .call(move |store| {
            share(store, &path, &[boss]);
            Ok(())
        })
        .await
        .unwrap();
    let folders = [&fixture.repo, &docs].map(|folder| folder.display().to_string());
    fixture
        .crew
        .update_project(UpdateCrewProject {
            project: fixture.project.clone(),
            folders: Some(folders.to_vec()),
            ..UpdateCrewProject::default()
        })
        .await
        .unwrap();
    let plan = docs.join("plan").display().to_string();
    let search = json!({"log": plan, "contains": "SECRET"});
    let refused = fixture.member(&task, "wait", search.clone()).await;
    let refused = refused.unwrap_err();
    assert!(refused.contains("shared with you"), "{refused}");
    let seen = fixture.lead("watch", search).await.unwrap();
    assert_eq!(seen["met"], true);
}

#[tokio::test]
async fn the_lead_watches_and_hears() {
    let fixture = shared().await;
    led_by_boss(&fixture).await;
    let log = fixture.repo.join("ci.log");
    let answer = fixture
        .lead(
            "watch",
            json!({"log": "ci.log", "contains": "BUILD OK", "label": "then merge"}),
        )
        .await
        .unwrap();
    let logged = id_of(&answer);
    let mut sleep = std::process::Command::new("/bin/sleep");
    let mut process = Ending(cm_platform::spawn_std_child(sleep.arg("30")).unwrap());
    let owner = json!({"kind": "lead", "goal": fixture.goal});
    let (jobs, _) = connection(&fixture, owner).await;
    record_as(&jobs, "job", "j1", process.0.id(), None, Timestamp::now());
    let answer = fixture
        .lead("watch", json!({"pid": process.0.id()}))
        .await
        .unwrap();
    let ran = id_of(&answer);
    fixture.crew.check_waits().await;
    assert!(!fixture.news().contains("What you watch"));

    fs::write(&log, "building\nBUILD OK\n").unwrap();
    process.0.kill().unwrap();
    process.0.wait().unwrap();
    fixture.crew.check_waits().await;
    let news = fixture.read_news().await;
    assert!(
        news.contains(&format!("What you watch ({logged}) happened"))
            && news.contains("then merge")
            && news.contains(&format!("What you watch ({ran}) happened"))
            && news.contains("the process ended"),
        "{news}"
    );
    let listed = fixture.lead("watch", json!({"op": "list"})).await.unwrap();
    let states: Vec<&str> = listed["watches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|watch| watch["state"].as_str().unwrap())
        .collect();
    assert_eq!(states, ["met", "met"]);

    let answer = fixture
        .lead("watch", json!({"at": "2020-01-01T00:00:00Z"}))
        .await
        .unwrap();
    assert_eq!(answer["met"], true);
    let answer = fixture
        .lead("watch", json!({"file": "never", "hours": 1}))
        .await
        .unwrap();
    let never = id_of(&answer);
    fixture
        .crew
        .check_waits_at(Timestamp::now() + SignedDuration::from_hours(2))
        .await;
    let news = fixture.read_news().await;
    assert!(
        news.contains(&format!("What you watch ({never}) did not happen in time")),
        "{news}"
    );

    let answer = fixture
        .lead("watch", json!({"after_minutes": 30}))
        .await
        .unwrap();
    let id = id_of(&answer);
    fixture
        .lead("watch", json!({"op": "cancel", "id": id}))
        .await
        .unwrap();
    let project = fixture.crew.watches(&fixture.project).await.unwrap();
    assert!(
        project
            .iter()
            .any(|watch| watch.id == id && watch.state == CrewWatchState::Cancelled)
    );
    let error = fixture
        .lead("watch", json!({"op": "cancel", "id": id}))
        .await
        .unwrap_err();
    assert!(error.contains("ended already"), "{error}");

    // One the person cancels is told to the lead.
    let answer = fixture
        .lead("watch", json!({"after_minutes": 30}))
        .await
        .unwrap();
    fixture.crew.cancel_watch(&id_of(&answer)).await.unwrap();
    let news = fixture.read_news().await;
    assert!(news.contains("the person cancelled it"), "{news}");
}

#[tokio::test]
async fn stopping_the_goal_ends_what_its_lead_watches() {
    let fixture = shared().await;
    led_by_boss(&fixture).await;
    let answer = fixture
        .lead("watch", json!({"after_minutes": 30}))
        .await
        .unwrap();
    let id = id_of(&answer);
    fixture.crew.stop_goal(&fixture.goal).await.unwrap();
    let project = fixture.crew.watches(&fixture.project).await.unwrap();
    let watch = project.iter().find(|watch| watch.id == id).unwrap();
    assert_eq!(watch.state, CrewWatchState::Cancelled);

    fixture
        .crew
        .check_waits_at(Timestamp::now() + SignedDuration::from_hours(1))
        .await;
    assert!(!fixture.news().contains("What you watch"));
}

#[tokio::test(start_paused = true)]
async fn a_member_waits_for_any_of_several_files() {
    let fixture = shared().await;
    let (task, mut run) = fixture.playing("Front").await;
    let folder = worktree(&fixture, &task);
    fs::create_dir_all(folder.join("out")).unwrap();
    // There already: only a change of it counts.
    fs::write(folder.join("out/old.log"), "before").unwrap();
    let files = json!(["out/a.done", "out/a.failed", "out/old.log"]);
    let answer = fixture
        .member(&task, "wait", json!({"files": files}))
        .await
        .unwrap();
    assert!(
        answer["waiting_for"]
            .as_str()
            .unwrap()
            .starts_with("one of the files"),
        "{answer}"
    );
    run.turn_ended("Waiting.").await;
    held(&fixture, &task).await;
    let wait = fixture.view(&task).await.wait.unwrap();
    let Some(CrewCondition::Files { paths }) = &wait.condition else {
        panic!("{wait:?}");
    };
    assert_eq!(paths.len(), 3);
    fixture.crew.check_waits().await;
    assert!(run.is_quiet(), "nothing came yet");

    let failed = folder.join("out/a.failed");
    fs::write(&failed, "boom").unwrap();
    fixture.crew.check_waits().await;
    let (_, text, _) = run.message().await;
    let seen = format!("the file appeared: {}", failed.display());
    assert!(text.contains(&seen), "{text}");
    let ended = &waits(&fixture, &task).await[0];
    assert_eq!(ended.state, CrewWatchState::Met);
    assert_eq!(ended.detail.as_deref(), Some(seen.as_str()));

    let many: Vec<String> = (0..9).map(|index| format!("{index}.done")).collect();
    let (other, _run) = fixture.playing("Codex").await;
    let error = fixture
        .member(&other, "wait", json!({"files": many}))
        .await
        .unwrap_err();
    assert!(error.contains("at most 8"), "{error}");
}

/// A member's wait takes none of the pilot's room, which is the project's default.
#[tokio::test(start_paused = true)]
async fn members_waits_leave_the_leads_room_and_the_lead_sees_and_cancels_them() {
    let fixture = shared().await;
    led_by_boss(&fixture).await;
    for minutes in 0..DEFAULT_CREW_WATCHES {
        fixture
            .lead("watch", json!({"after_minutes": 30 + minutes}))
            .await
            .unwrap();
    }
    let error = fixture
        .lead("watch", json!({"after_minutes": 30}))
        .await
        .unwrap_err();
    assert!(
        error.contains("the most at once") && error.contains("op list"),
        "{error}"
    );

    // The goal's lead is full; a member still waits.
    let (task, mut run) = fixture.playing("Front").await;
    worktree(&fixture, &task);
    fixture
        .member(
            &task,
            "wait",
            json!({"after_minutes": 60, "note": "then test"}),
        )
        .await
        .unwrap();
    run.turn_ended("Waiting.").await;
    held(&fixture, &task).await;
    let listed = fixture.lead("watch", json!({"op": "list"})).await.unwrap();
    let rows = listed["watches"].as_array().unwrap();
    assert_eq!(
        rows.len(),
        usize::try_from(DEFAULT_CREW_WATCHES).unwrap() + 1
    );
    let wait = rows
        .iter()
        .find(|row| row["task"] == task.as_str())
        .unwrap_or_else(|| panic!("{listed}"));
    assert_eq!(wait["note"], "then test");

    let id = wait["id"].as_str().unwrap().to_owned();
    fixture
        .lead("watch", json!({"op": "cancel", "id": id}))
        .await
        .unwrap();
    let (_, text, _) = run.message().await;
    assert!(text.contains("the pilot cancelled your wait"), "{text}");
    fixture.until(&task, CrewTaskState::Working).await;
    let ended = &waits(&fixture, &task).await[0];
    assert_eq!(ended.state, CrewWatchState::Cancelled);
    assert_eq!(ended.detail.as_deref(), Some("the pilot cancelled it"));
}

#[tokio::test(start_paused = true)]
async fn a_wait_ends_with_its_task() {
    let fixture = shared().await;
    let (task, run) = fixture.playing("Front").await;
    worktree(&fixture, &task);
    fixture
        .member(&task, "wait", json!({"after_minutes": 60}))
        .await
        .unwrap();
    run.turn_ended("Waiting.").await;
    held(&fixture, &task).await;
    fixture.lead("stop", json!({"task": task})).await.unwrap();
    run.end(End::Stopped);
    fixture.crew.check_waits().await;
    let ended = &waits(&fixture, &task).await[0];
    assert_eq!(ended.state, CrewWatchState::Cancelled);
    assert_eq!(ended.detail.as_deref(), Some("the task ended"));
}

#[tokio::test]
async fn what_the_lead_watches_outlives_its_conversation() {
    let fixture = shared().await;
    led_by_boss(&fixture).await;
    let answer = fixture
        .lead(
            "watch",
            json!({"file": "release.done", "label": "then ship"}),
        )
        .await
        .unwrap();
    let id = id_of(&answer);
    // A new conversation, here of another account, is told what is watched…
    let led = LeadUpdate {
        lead: Some(TeamMemberRef::Account(fixture.other)),
        ..LeadUpdate::default()
    };
    fixture.crew.update(&fixture.goal, led).await.unwrap();
    let open = fixture.crew.open_items_text(&fixture.goal).await;
    assert!(open.contains("You watch:") && open.contains(&id), "{open}");
    // …and hears when it happens.
    fs::write(fixture.repo.join("release.done"), "ok").unwrap();
    fixture.crew.check_waits().await;
    let news = fixture.read_news().await;
    assert!(
        news.contains(&format!("What you watch ({id}) happened")) && news.contains("then ship"),
        "{news}"
    );
}

/// Ends the process whatever the test does.
struct Ending(std::process::Child);

impl Drop for Ending {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
