#![allow(clippy::unwrap_used)]

use std::fs::OpenOptions;
use std::os::unix::process::CommandExt;
use std::process::Command;

use cm_platform::ProcessIdentity;

use super::alive::ByGroup;
use super::connection::JobsConnection;
use super::record::{End, Record, RecordKind, write_json};
use super::*;
use crate::mcp::protocol::HubCaller;

fn registry(dir: &Path) -> Arc<HostJobs> {
    HostJobs::new(Some(dir.join("instances")), Some(dir.join("builds")))
}

fn caller() -> HubCaller {
    HubCaller {
        pid: 4000,
        session: Some("01920000-0000-7000-8000-00000000beef".to_owned()),
        conversation: None,
    }
}

fn start_of(pid: u32) -> Option<u64> {
    ProcessIdentity::of(pid)
        .unwrap()
        .map(|identity| identity.start_time_us)
}

fn record(kind: RecordKind, id: &str, pid: u32) -> Record {
    Record {
        kind,
        id: id.to_owned(),
        pid,
        start_us: start_of(pid),
        command: "make test".to_owned(),
        cwd: "/Users/someone/project".to_owned(),
        started_ms: now_ms(),
        log: None,
        descendants: Vec::new(),
        output: "compiling\n".to_owned(),
        end: None,
        group_gone: false,
    }
}

fn write(folder: &Path, name: &str, record: &Record) {
    fs::create_dir_all(folder).unwrap();
    write_json(&record_path(folder, name), record).unwrap();
}

/// A shell leading its own group, as cm-hostctl starts them; reaped when it ends.
fn shell(script: &str) -> u32 {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", script]).process_group(0);
    let mut child = cm_platform::spawn_std_child(&mut command).unwrap();
    let pid = child.id();
    std::thread::spawn(move || child.wait());
    pid
}

/// Holds a lock file of the build slots as a build or a waiter does.
fn hold(path: &Path) -> fs::File {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .unwrap();
    file.try_lock().unwrap();
    file
}

fn is_gone(pid: u32) -> bool {
    ProcessIdentity::of(pid).unwrap().is_none()
}

/// The pid a script wrote to `path`.
async fn pid_in(path: &Path) -> u32 {
    until(|| {
        let text = fs::read_to_string(path).ok()?;
        text.ends_with('\n').then(|| text.trim().parse().ok())?
    })
    .await
}

async fn until<T>(mut check: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(found) = check() {
            return found;
        }
        assert!(Instant::now() < deadline, "timed out");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A shell that ended, and what it left running in its group.
async fn ended_shell(dir: &Path) -> (u32, u32) {
    let marker = dir.join("member");
    let leader = shell(&format!("sleep 30 & echo $! > '{}'", marker.display()));
    let member = pid_in(&marker).await;
    until(|| is_gone(leader).then_some(())).await;
    (leader, member)
}

fn folder_of(connection: &JobsConnection) -> PathBuf {
    PathBuf::from(&connection.arguments()[1])
}

fn closed_folder(dir: &Path) -> PathBuf {
    dir.join("instances")
        .join(InstanceId::generate().to_string())
        .join("hostctl")
        .join("jobs")
        .join(uuid::Uuid::now_v7().to_string())
}

fn key_of(folder: &Path, name: &str) -> HostJobKey {
    HostJobKey {
        connection: folder.file_name().unwrap().to_str().unwrap().to_owned(),
        name: name.to_owned(),
    }
}

/// How a command ended: with a code, else by a signal.
type How = (Option<i32>, Option<i32>);

const DONE: How = (Some(0), None);
const FAILED: How = (Some(1), None);
const KILLED: How = (None, Some(9));

/// What a record is of, by its name.
fn kind_of(name: &str) -> RecordKind {
    match name.as_bytes().first() {
        Some(b'd') => RecordKind::Detached,
        Some(b'r') => RecordKind::Run,
        _ => RecordKind::Job,
    }
}

/// Writes the record of a command that ended; a detached one's shell wrote how beside its log.
fn write_ended(folder: &Path, name: &str, pid: u32, ended_ms: u64, (code, signal): How) {
    let mut job = record(kind_of(name), name, pid);
    if job.kind == RecordKind::Detached {
        let logs = folder.parent().unwrap().parent().unwrap().join("logs");
        fs::create_dir_all(&logs).unwrap();
        let log = logs.join(format!("{name}.log"));
        let exit = log.with_extension("exit");
        fs::write(&exit, format!("{}\n", code.unwrap())).unwrap();
        written_at(&exit, ended_ms);
        job.log = Some(log);
    } else {
        job.end = Some(End {
            ended_ms,
            code,
            signal,
            by_connection: false,
        });
    }
    write(folder, name, &job);
}

fn mark_stopped(folder: &Path, name: &str, stopped_ms: u64) {
    set_marker(folder, name, Marker::Stopped).unwrap();
    written_at(&folder.join(format!("{name}.stopped")), stopped_ms);
}

fn written_at(path: &Path, at_ms: u64) {
    let file = OpenOptions::new().write(true).open(path).unwrap();
    let at = UNIX_EPOCH + Duration::from_millis(at_ms);
    file.set_modified(at).unwrap();
}

#[test]
fn reads_what_cm_hostctl_writes() {
    let record: Record = serde_json::from_str(include_str!(
        "../../../../cm-hostctl/src/ledger/fixture.json"
    ))
    .unwrap();
    assert!(record.kind == RecordKind::Job && record.id == "j1");
    assert_eq!(record.descendants.len(), 1);
    assert_eq!(record.end.and_then(|end| end.code), Some(0));
    let note: queue::Note = serde_json::from_str(include_str!(
        "../../../../cm-hostctl/src/build_slots/note-fixture.json"
    ))
    .unwrap();
    assert_eq!(
        (note.account.as_str(), note.command.as_str(), note.since),
        ("Work", "cargo test", 1_765_000_000_000)
    );
    assert!(note.connection.is_some());
}

#[tokio::test]
async fn lists_crew_jobs_stops_leftovers_and_reports_each_end_once() {
    let dir = tempfile::tempdir().unwrap();
    let jobs = registry(dir.path());
    let instance = InstanceId::generate();
    let connection = jobs.open(instance, Some(&caller())).await.unwrap();
    assert_eq!(connection.arguments()[0], "--jobs");
    let running = shell("sleep 30");
    write(
        &folder_of(&connection),
        "j1",
        &record(RecordKind::Job, "j1", running),
    );
    let listed = jobs.list().await;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].state, HostJobState::Running);
    assert_eq!(listed[0].instance, Some(instance));
    assert!(listed[0].owner.is_none() && listed[0].tail == "compiling");
    // A detached command outlives its session: neither counted nor stopped with it.
    let detached = shell("sleep 30");
    write(
        &folder_of(&connection),
        "d1",
        &record(RecordKind::Detached, "d1", detached),
    );

    // The crew server of the same conversation connects after `host`.
    let owner = JobOwner::Member {
        task: "t1".to_owned(),
    };
    jobs.note_caller(instance, &caller(), owner.clone()).await;
    let found = jobs.find(&owner, "j1").await.unwrap();
    assert_eq!(
        found.key.to_string().parse::<HostJobKey>().unwrap(),
        found.key
    );
    assert!(jobs.unreported_ends().await.is_empty());

    // cm-hostctl ends without recording how the job did.
    connection.close().await;
    until(|| is_gone(running).then_some(())).await;
    let ended = jobs.unreported_ends().await;
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0].state, HostJobState::Exited);
    assert_eq!(ended[0].cause, Some(EndCause::ConnectionEnded));
    assert_eq!(ended[0].owner, Some(owner.clone()));
    jobs.mark_reported(&ended[0].key).await;
    assert!(jobs.unreported_ends().await.is_empty());
    assert!(matches!(
        jobs.stop(&ended[0].key).await,
        Err(StopJobError::NotRunning)
    ));
    // The owner is on disk, so a restarted daemon still knows it.
    let restarted = registry(dir.path()).list().await;
    assert!(
        restarted
            .iter()
            .all(|job| job.owner.as_ref() == Some(&owner))
    );
    let left = jobs.find(&owner, "d1").await.unwrap();
    assert_eq!(left.state, HostJobState::Running);
    jobs.stop(&left.key).await.unwrap();
    until(|| is_gone(detached).then_some(())).await;
}

#[tokio::test]
async fn stopping_a_job_ends_everything_it_started() {
    let dir = tempfile::tempdir().unwrap();
    let jobs = registry(dir.path());
    let connection = jobs.open(InstanceId::generate(), None).await.unwrap();
    let marker = dir.path().join("child");
    let job = shell(&format!(
        "trap '' TERM; perl -e 'use POSIX; POSIX::setsid(); sleep 300' & echo $! > '{}'; sleep 300",
        marker.display()
    ));
    let child = pid_in(&marker).await;
    write(
        &folder_of(&connection),
        "j1",
        &record(RecordKind::Job, "j1", job),
    );
    let key = jobs.list().await[0].key.clone();
    jobs.stop(&key).await.unwrap();
    until(|| (is_gone(job) && is_gone(child)).then_some(())).await;
    connection.close().await;
    let stopped = jobs.job(&key).await.unwrap();
    assert_eq!(stopped.state, HostJobState::Exited);
    assert_eq!(stopped.cause, Some(EndCause::Stopped));
    let unknown = HostJobKey {
        connection: uuid::Uuid::now_v7().to_string(),
        name: "j1".to_owned(),
    };
    assert!(matches!(
        jobs.stop(&unknown).await,
        Err(StopJobError::NotFound)
    ));
    assert!("../x.j1".parse::<HostJobKey>().is_err());
}

#[tokio::test]
async fn stopping_a_detached_job_is_noted_beside_its_log() {
    let dir = tempfile::tempdir().unwrap();
    let folder = closed_folder(dir.path());
    let logs = folder.parent().unwrap().parent().unwrap().join("logs");
    fs::create_dir_all(&logs).unwrap();
    let jobs = registry(dir.path());
    // It failed by itself; its group keeps the sleep.
    let (failed, left) = ended_shell(dir.path()).await;
    fs::write(logs.join("4-5-6.exit"), "1\n").unwrap();
    for (name, pid, log, is_noted) in [
        ("d1", shell("sleep 30"), logs.join("1-2-3.log"), true),
        ("d2", shell("sleep 30"), dir.path().join("out.log"), false),
        ("d3", failed, logs.join("4-5-6.log"), false),
    ] {
        let mut detached = record(RecordKind::Detached, name, pid);
        detached.log = Some(log.clone());
        write(&folder, name, &detached);
        let stopped = jobs.stop(&key_of(&folder, name)).await.unwrap();
        // Of the one that failed only what it left running was stopped.
        let cause = (pid != failed).then_some(EndCause::Stopped);
        assert_eq!(stopped.cause, cause, "{name}");
        assert_eq!(log.with_extension("stop").exists(), is_noted, "{name}");
    }
    until(|| is_gone(left).then_some(())).await;
}

/// Why a command that was stopped ten minutes ago is said to have ended. It ended so many
/// milliseconds from then, and how; `None`: it never said.
async fn cause_of(name: &str, ended: Option<(i64, How)>) -> Option<EndCause> {
    let dir = tempfile::tempdir().unwrap();
    let folder = closed_folder(dir.path());
    let stopped_ms = now_ms() - 600_000;
    // No process has this number.
    let pid = 999_999;
    if let Some((after, how)) = ended {
        let ended_ms = stopped_ms.checked_add_signed(after).unwrap();
        write_ended(&folder, name, pid, ended_ms, how);
    } else {
        write(&folder, name, &record(kind_of(name), name, pid));
    }
    mark_stopped(&folder, name, stopped_ms);
    let key = key_of(&folder, name);
    let job = registry(dir.path()).job(&key).await.unwrap();
    assert_eq!(job.state, HostJobState::Exited);
    job.cause
}

/// Such as another user's: it goes on after it was told, and ends minutes later.
#[tokio::test]
async fn a_job_that_could_not_be_stopped_ends_in_its_own_way() {
    for (name, after, how, cause) in [
        ("j1", 2_000, FAILED, Some(EndCause::Stopped)),
        ("j2", 60_000, FAILED, None),
        ("j3", 60_000, KILLED, Some(EndCause::Stopped)),
        ("d1", 2_000, FAILED, Some(EndCause::Stopped)),
        ("d2", 60_000, FAILED, None),
    ] {
        let found = cause_of(name, Some((after, how))).await;
        assert_eq!(found, cause, "{name}");
    }
}

#[tokio::test]
async fn a_job_that_ended_within_thirty_seconds_of_being_stopped_counts_as_stopped() {
    for name in ["j1", "d1"] {
        let last = cause_of(name, Some((30_000, FAILED))).await;
        assert_eq!(last, Some(EndCause::Stopped), "{name}");
        let late = cause_of(name, Some((30_001, FAILED))).await;
        assert_eq!(late, None, "{name}");
    }
}

#[tokio::test]
async fn a_job_that_ended_the_moment_it_was_stopped_counts_as_stopped() {
    for (name, how) in [("j1", FAILED), ("j2", KILLED), ("d1", FAILED)] {
        let cause = cause_of(name, Some((0, how))).await;
        assert_eq!(cause, Some(EndCause::Stopped), "{name}");
    }
}

/// Only what it left running was stopped then. A clock set back in between reads the same.
#[tokio::test]
async fn a_job_that_ended_before_it_was_stopped_ended_in_its_own_way() {
    for (name, before, how) in [
        ("j1", 1, FAILED),
        ("j2", 3_600_000, FAILED),
        ("j3", 1, KILLED),
        ("d1", 1, FAILED),
        ("d2", 3_600_000, FAILED),
    ] {
        let cause = cause_of(name, Some((-before, how))).await;
        assert_eq!(cause, None, "{name}");
    }
}

#[tokio::test]
async fn a_stopped_job_that_never_said_how_it_ended_counts_as_stopped() {
    for name in ["j1", "d1"] {
        let cause = cause_of(name, None).await;
        assert_eq!(cause, Some(EndCause::Stopped), "{name}");
    }
}

/// A command that ended ten seconds ago, after it was stopped itself or not, once what it left
/// running is stopped.
async fn with_the_rest_stopped(name: &str, how: How, was_stopped: bool) -> HostJob {
    let dir = tempfile::tempdir().unwrap();
    let jobs = registry(dir.path());
    let connection = jobs.open(InstanceId::generate(), None).await.unwrap();
    let folder = folder_of(&connection);
    let (leader, left) = ended_shell(dir.path()).await;
    let ended_ms = now_ms() - 10_000;
    write_ended(&folder, name, leader, ended_ms, how);
    if was_stopped {
        mark_stopped(&folder, name, ended_ms - 5);
    }
    let key = key_of(&folder, name);
    assert!(jobs.job(&key).await.unwrap().is_lingering, "{name}");
    let job = jobs.stop(&key).await.unwrap();
    until(|| is_gone(left).then_some(())).await;
    job
}

#[tokio::test]
async fn a_job_that_ended_by_itself_keeps_how_once_what_it_left_is_stopped() {
    for (name, how) in [("j1", FAILED), ("j2", KILLED), ("j3", DONE), ("d1", DONE)] {
        let job = with_the_rest_stopped(name, how, false).await;
        assert_eq!((job.exit_code, job.signal), how, "{name}");
        assert_eq!(job.cause, None, "{name}");
    }
}

/// As when what it left did not end at the first try.
#[tokio::test]
async fn a_stopped_job_stays_stopped_once_what_it_left_is_stopped_later() {
    for name in ["j1", "d1"] {
        let job = with_the_rest_stopped(name, (Some(143), None), true).await;
        assert_eq!(job.cause, Some(EndCause::Stopped), "{name}");
    }
}

#[tokio::test]
async fn what_a_run_left_running_counts_as_stopped_however_the_run_ended() {
    for how in [DONE, FAILED, KILLED] {
        let job = with_the_rest_stopped("r1", how, false).await;
        assert_eq!(job.cause, Some(EndCause::Stopped), "{how:?}");
    }
}

#[tokio::test]
async fn after_a_restart_ends_only_what_is_still_the_recorded_process() {
    let dir = tempfile::tempdir().unwrap();
    let folder = closed_folder(dir.path());
    let job = shell("sleep 30");
    let left = shell("sleep 30");
    let reused = shell("sleep 30");
    write(&folder, "j1", &record(RecordKind::Job, "j1", job));
    write(&folder, "r1", &record(RecordKind::Run, "", left));
    let mut other = record(RecordKind::Job, "j2", reused);
    other.start_us = other.start_us.map(|start| start - 1);
    write(&folder, "j2", &other);

    let jobs = registry(dir.path());
    jobs.recover().await;
    until(|| (is_gone(job) && is_gone(left)).then_some(())).await;
    assert!(!is_gone(reused), "another process with the recorded pid");
    assert!(!record_path(&folder, "r1").exists());
    let listed = jobs.list().await;
    assert!(listed.iter().all(|job| {
        job.state == HostJobState::Exited && job.cause == Some(EndCause::ConnectionEnded)
    }));
    assert_eq!(listed.len(), 2);
    Alive::of(reused, start_of(reused), &[], ByGroup::No).end(Duration::from_secs(1));
}

#[tokio::test]
async fn leaves_a_group_alone_once_it_was_seen_empty() {
    let dir = tempfile::tempdir().unwrap();
    let jobs = registry(dir.path());
    let (leader, member) = ended_shell(dir.path()).await;
    let mut ended = record(RecordKind::Job, "j1", leader);
    ended.end = Some(End {
        ended_ms: now_ms(),
        code: Some(0),
        signal: None,
        by_connection: false,
    });
    for was_seen_empty in [true, false] {
        ended.group_gone = was_seen_empty;
        let connection = jobs.open(InstanceId::generate(), None).await.unwrap();
        let folder = folder_of(&connection);
        write(&folder, "j1", &ended);
        let job = jobs
            .list()
            .await
            .into_iter()
            .find(|job| folder.ends_with(&job.key.connection))
            .unwrap();
        assert_eq!(job.is_lingering, !was_seen_empty);
        if was_seen_empty {
            assert!(matches!(
                jobs.stop(&job.key).await,
                Err(StopJobError::NotRunning)
            ));
        }
        connection.close().await;
        if was_seen_empty {
            assert!(!is_gone(member), "the group is someone else's by now");
        }
    }
    until(|| is_gone(member).then_some(())).await;
}

#[tokio::test]
async fn reads_how_a_detached_job_ended_and_forgets_old_ones() {
    let dir = tempfile::tempdir().unwrap();
    let folder = closed_folder(dir.path());
    let logs = folder.parent().unwrap().parent().unwrap().join("logs");
    fs::create_dir_all(&logs).unwrap();
    let log = logs.join("1-2-3.log");
    fs::write(&log, "building\nfailed\n").unwrap();
    fs::write(log.with_extension("exit"), "3\n").unwrap();
    let mut detached = record(RecordKind::Detached, "d999999", 999_999);
    detached.start_us = Some(1);
    detached.log = Some(log);
    write(&folder, "d999999", &detached);
    let outside = dir.path().join("secret.log");
    fs::write(&outside, "not for the panel\n").unwrap();
    let mut elsewhere = detached.clone();
    elsewhere.log = Some(outside);
    write(&folder, "d999998", &elsewhere);
    let old = now_ms() - 8 * 24 * 3600 * 1000;
    let mut ended = record(RecordKind::Job, "j1", 999_999);
    ended.started_ms = old;
    ended.end = Some(End {
        ended_ms: old,
        code: Some(0),
        signal: None,
        by_connection: false,
    });
    write(&folder, "j1", &ended);

    let jobs = registry(dir.path());
    let listed = jobs.list().await;
    assert_eq!(listed.len(), 2, "{listed:?}");
    let by_name = |name: &str| listed.iter().find(|job| job.key.name == name).unwrap();
    let exited = by_name("d999999");
    assert_eq!(
        (exited.state, exited.exit_code),
        (HostJobState::Exited, Some(3))
    );
    assert_eq!(exited.tail, "building\nfailed");
    assert_eq!(by_name("d999998").tail, "");
    assert!(!record_path(&folder, "j1").exists());
}

#[tokio::test]
async fn reads_who_builds_and_who_waits() {
    let dir = tempfile::tempdir().unwrap();
    let jobs = registry(dir.path());
    let instance = InstanceId::generate();
    let connection = jobs.open(instance, None).await.unwrap();
    let folder = folder_of(&connection);
    let id = folder.file_name().unwrap().to_str().unwrap();
    let builds = dir.path().join("builds");
    fs::create_dir_all(&builds).unwrap();
    let note = |name: &str, text: String| fs::write(builds.join(name), text).unwrap();
    let _slot = hold(&builds.join("slot-1.lock"));
    note(
        "slot-1.json",
        format!(r#"{{"account":"A","connection":"{id}","command":"cargo test","since":1000}}"#),
    );
    fs::write(builds.join("slot-2.lock"), "").unwrap();
    note("slot-2.json", r#"{"account":"gone"}"#.to_owned());
    let _ticket = hold(&builds.join("ticket-7.lock"));
    note(
        "ticket-7.json",
        r#"{"account":"B\u0007","since":2000}"#.to_owned(),
    );
    fs::write(builds.join("ticket-8.lock"), "").unwrap();
    let queue = jobs.build_queue().await;
    assert_eq!(queue.running.len(), 1);
    assert_eq!(queue.running[0].account, "A");
    assert_eq!(queue.running[0].instance, Some(instance));
    assert_eq!(queue.running[0].command, "cargo test");
    assert_eq!(queue.queued.len(), 1);
    assert_eq!(queue.queued[0].account, "B");
    assert_eq!(queue.queued[0].instance, None);
}

#[tokio::test]
async fn a_build_that_goes_on_after_its_session_still_says_whose_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let jobs = registry(dir.path());
    let instance = InstanceId::generate();
    let owner = JobOwner::Member {
        task: "t1".to_owned(),
    };
    jobs.note_caller(instance, &caller(), owner.clone()).await;
    let connection = jobs.open(instance, Some(&caller())).await.unwrap();
    let folder = folder_of(&connection);
    write(
        &folder,
        "d1",
        &record(RecordKind::Detached, "d1", shell("sleep 30")),
    );
    let builds = dir.path().join("builds");
    fs::create_dir_all(&builds).unwrap();
    let forgotten = uuid::Uuid::now_v7().to_string();
    let connections = [folder.file_name().unwrap().to_str().unwrap(), &forgotten];
    let _held = [("slot-1", connections[0]), ("slot-2", connections[1])].map(|(slot, id)| {
        let note = format!(r#"{{"account":"A","connection":"{id}","command":"cargo test"}}"#);
        fs::write(builds.join(format!("{slot}.json")), note).unwrap();
        hold(&builds.join(format!("{slot}.lock")))
    });

    connection.close().await;
    // The second is the daemon after a restart.
    for jobs in [&jobs, &registry(dir.path())] {
        let running = jobs.build_queue().await.running;
        let whose: Vec<_> = running
            .iter()
            .map(|entry| (entry.instance, entry.owner.as_ref()))
            .collect();
        assert_eq!(whose, [(Some(instance), Some(&owner)), (None, None)]);
        assert!(
            running
                .iter()
                .all(|entry| entry.account == "A" && entry.command == "cargo test")
        );
    }
    let build = jobs.find(&owner, "d1").await.unwrap();
    jobs.stop(&build.key).await.unwrap();
}
