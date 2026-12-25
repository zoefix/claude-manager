#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use cm_platform::ProcessIdentity;

use super::*;
use crate::ledger::{Ledger, Record};
use crate::shell::command::Priority;
use crate::shell::{JobError, JobSignal, JobState, Jobs, RunRequest, StartRequest, run};

/// How long a busy computer may take over what is sure to come.
const LIMIT: Duration = Duration::from_secs(60);
/// Runs past [`LIMIT`], so it is only over once it was stopped.
const LONG: &str = "sleep 300";

fn recording(folder: &Path) -> Processes {
    let processes = Processes::default();
    processes.record_into(Arc::new(Ledger::new(folder.to_owned())));
    processes
}

fn start(script: &str) -> StartRequest {
    StartRequest {
        script: script.to_owned(),
        cwd: std::env::temp_dir(),
        env: Vec::new(),
        is_detached: false,
        priority: Priority::Normal,
        slot: None,
    }
}

fn record(folder: &Path, name: &str) -> Option<Record> {
    let bytes = std::fs::read(folder.join(format!("{name}.json"))).ok()?;
    Some(serde_json::from_slice(&bytes).unwrap())
}

async fn until<T>(mut check: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + LIMIT;
    loop {
        if let Some(found) = check() {
            return found;
        }
        assert!(Instant::now() < deadline, "timed out");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn is_gone(pid: u32) -> bool {
    ProcessIdentity::of(pid).unwrap().is_none()
}

fn pid_in(path: PathBuf) -> Option<u32> {
    let text = std::fs::read_to_string(path).ok()?;
    text.ends_with('\n').then(|| text.trim().parse().ok())?
}

#[tokio::test]
async fn records_a_job_from_start_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("c1");
    let processes = recording(&folder);
    let jobs = Jobs::new(processes.clone(), None);
    let go = dir.path().join("go");
    let job = jobs
        .start(start(&format!(
            "echo first; until [ -e '{}' ]; do sleep 0.05; done; echo last; exit 3",
            go.display()
        )))
        .await
        .unwrap();
    let running = record(&folder, "j1").unwrap();
    assert_eq!(running.kind, Kind::Job);
    assert_eq!((running.id.as_str(), running.pid), ("j1", job.pid));
    assert!(running.start_us.is_some() && running.end.is_none());
    assert!(running.command.starts_with("echo first"));
    until(|| {
        processes.observe();
        record(&folder, "j1").filter(|record| record.output.contains("first"))
    })
    .await;
    std::fs::write(&go, "").unwrap();
    let ended = until(|| record(&folder, "j1").filter(|record| record.end.is_some())).await;
    until(|| {
        processes.observe();
        record(&folder, "j1").filter(|record| record.group_gone)
    })
    .await;
    let end = ended.end.unwrap();
    assert_eq!(
        (end.code, end.signal, end.by_connection),
        (Some(3), None, false)
    );
    assert!(ended.output.ends_with("first\nlast\n"), "{}", ended.output);
    assert!(matches!(
        jobs.signal("j1", JobSignal::Kill),
        Err(JobError::NotRunning(_))
    ));
}

/// The daemon notes it beside the record, then ends what runs itself.
#[tokio::test]
async fn a_job_the_daemon_stopped_is_told_as_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("c1");
    let jobs = Jobs::new(recording(&folder), None);
    let caught = "trap 'exit 1' TERM; echo ready; while :; do sleep 0.05; done";
    let failed = JobState::Exited(Exit::Code(1));
    let (now, long_ago) = (Duration::ZERO, Duration::from_secs(600));
    for (id, noted, expected) in [
        ("j1", Some(now), JobState::Stopped(1)),
        ("j2", None, failed.clone()),
        // It could not be stopped then, and went on.
        ("j3", Some(long_ago), failed),
    ] {
        let job = jobs.start(start(caught)).await.unwrap();
        assert_eq!(job.id, id);
        let ready = jobs.read(id, None, 1024, LIMIT).await.unwrap();
        assert_eq!(ready.chunk.text, "ready\n");
        if let Some(ago) = noted {
            let note = std::fs::File::create(folder.join(format!("{id}.stopped"))).unwrap();
            note.set_modified(SystemTime::now() - ago).unwrap();
        }
        assert_eq!(jobs.list().last().unwrap().state, JobState::Running);
        kill_tree(job.pid, false);
        let state = loop {
            let read = jobs.read(id, None, 1024, LIMIT).await.unwrap();
            if read.state != JobState::Running {
                break read.state;
            }
        };
        assert_eq!(state, expected);
        assert_eq!(jobs.list().last().unwrap().state, expected);
    }
}

#[tokio::test]
async fn a_job_that_failed_did_so_though_the_daemon_stopped_what_it_left_running() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("c1");
    let processes = recording(&folder);
    let jobs = Jobs::new(processes.clone(), None);
    let job = jobs
        .start(start(&format!("{LONG} > /dev/null 2>&1 & exit 1")))
        .await
        .unwrap();
    until(|| record(&folder, "j1").filter(|record| record.end.is_some())).await;
    assert!(processes.holds(job.pid));
    tokio::time::sleep(Duration::from_millis(5)).await;
    std::fs::write(folder.join("j1.stopped"), "").unwrap();
    kill_tree(job.pid, true);
    let failed = JobState::Exited(Exit::Code(1));
    let read = jobs.read("j1", None, 1024, Duration::ZERO).await.unwrap();
    assert_eq!(read.state, failed);
    assert_eq!(jobs.list()[0].state, failed);
}

#[tokio::test]
async fn a_run_leaves_no_record_unless_something_keeps_running() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("c1");
    let processes = recording(&folder);
    let request = |script: &str| RunRequest {
        script: script.to_owned(),
        cwd: dir.path().to_owned(),
        env: Vec::new(),
        stdin: None,
        timeout: LIMIT,
        priority: Priority::Normal,
    };
    run(request("true"), &processes).await.unwrap();
    assert!(record(&folder, "r1").is_none());
    run(
        request(&format!("{LONG} >/dev/null 2>&1 & echo $! > left")),
        &processes,
    )
    .await
    .unwrap();
    let left = until(|| pid_in(dir.path().join("left"))).await;
    let kept = record(&folder, "r2").unwrap();
    assert_eq!(kept.kind, Kind::Run);
    assert!(kept.command.is_empty() && kept.end.is_some());
    assert!(!kept.group_gone, "its group still has the sleep");
    processes.shutdown(Duration::from_secs(3)).await;
    until(|| is_gone(left).then_some(())).await;
    assert!(record(&folder, "r2").is_none());
}

#[tokio::test]
async fn ending_the_connection_asks_politely_first() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("c1");
    let processes = recording(&folder);
    let jobs = Jobs::new(processes.clone(), None);
    let marker = dir.path().join("asked");
    let ready = dir.path().join("ready");
    // Asked while it is still being started, the child would miss it.
    let job = jobs
        .start(start(&format!(
            "trap 'echo asked > {marker}; exit 0' TERM; sh -c 'echo > {ready}; exec {LONG}' & wait",
            marker = marker.display(),
            ready = ready.display()
        )))
        .await
        .unwrap();
    until(|| ready.exists().then_some(())).await;
    let started = Instant::now();
    processes.shutdown(LIMIT).await;
    assert!(started.elapsed() < LIMIT, "no force needed");
    assert!(marker.exists(), "it was asked before being forced");
    until(|| is_gone(job.pid).then_some(())).await;
    let end = record(&folder, "j1").unwrap().end.unwrap();
    assert!(end.by_connection);
    assert_eq!(end.code, Some(0));
}

#[tokio::test]
async fn ending_the_connection_ends_what_ignores_it_and_left_the_group() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("c1");
    let processes = recording(&folder);
    let jobs = Jobs::new(processes.clone(), None);
    let grandchild = dir.path().join("grandchild");
    let job = jobs
        .start(start(&format!(
            "trap '' TERM; perl -e 'use POSIX; POSIX::setsid(); sleep 300' & echo $! > {}; \
             {LONG}",
            grandchild.display()
        )))
        .await
        .unwrap();
    let grandchild = until(|| pid_in(grandchild.clone())).await;
    until(|| {
        processes.observe();
        record(&folder, "j1")
            .filter(|record| record.descendants.iter().any(|mark| mark.pid == grandchild))
    })
    .await;
    processes.shutdown(Duration::from_millis(500)).await;
    until(|| is_gone(job.pid).then_some(())).await;
    until(|| is_gone(grandchild).then_some(())).await;
    let end = record(&folder, "j1").unwrap().end.unwrap();
    assert!(end.by_connection);
    assert_eq!(end.signal, Some(9));
}

#[tokio::test]
async fn a_command_started_while_the_connection_ends_is_stopped() {
    let processes = Processes::default();
    processes.shutdown(Duration::from_millis(100)).await;
    let jobs = Jobs::new(processes, None);
    let job = jobs.start(start(LONG)).await.unwrap();
    until(|| is_gone(job.pid).then_some(())).await;
}

#[tokio::test]
async fn detached_commands_are_recorded_and_left_running() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("c1");
    let processes = recording(&folder);
    let jobs = Jobs::new(
        processes.clone(),
        Some(crate::shell::DetachedStore::new(dir.path().join("state"))),
    );
    let job = jobs
        .start(StartRequest {
            is_detached: true,
            ..start(LONG)
        })
        .await
        .unwrap();
    let recorded = record(&folder, &job.id).unwrap();
    assert_eq!(recorded.kind, Kind::Detached);
    assert!(recorded.log.as_ref().is_some_and(|log| log.exists()));
    assert!(recorded.start_us.is_some());
    processes.shutdown(Duration::from_millis(500)).await;
    assert!(!is_gone(job.pid), "a detached job outlives the connection");
    jobs.signal(&job.id, JobSignal::Kill).unwrap();
    until(|| is_gone(job.pid).then_some(())).await;
    processes.forget_detached(job.pid);
    assert!(record(&folder, &job.id).is_none());
}
