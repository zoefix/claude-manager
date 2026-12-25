#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions, TryLockError};

use cm_model::Profile;

use super::*;
use crate::mcp::HostJobs;

const NOTE: &str = r#"{"account":"Work","command":"cargo test","since":1000}"#;

/// A data folder whose `run` holds `files`, each path relative to it.
fn left_by_a_run(dir: &Path, files: &[&str]) -> Paths {
    let paths = Paths::with_root(Profile::Dev, dir.join("data"));
    for file in files {
        let path = paths.run_dir().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, NOTE).unwrap();
    }
    paths
}

fn open(path: &Path) -> File {
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .unwrap()
}

fn names(folder: &Path) -> BTreeSet<String> {
    fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect()
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|&name| name.to_owned()).collect()
}

#[tokio::test]
async fn a_build_that_outlives_the_daemon_keeps_its_slot() {
    let dir = tempfile::tempdir().unwrap();
    let paths = left_by_a_run(
        dir.path(),
        &["host-builds/slot-1.lock", "host-builds/slot-1.json"],
    );
    let folder = paths.run_dir().join(BUILD_SLOTS_DIR);
    let build = open(&folder.join("slot-1.lock"));
    build.try_lock().unwrap();

    clear_run_dir(&paths).unwrap();

    let next = open(&folder.join("slot-1.lock"));
    assert!(matches!(next.try_lock(), Err(TryLockError::WouldBlock)));
    let queue = HostJobs::new(None, Some(folder)).build_queue().await;
    let running: Vec<_> = queue
        .running
        .iter()
        .map(|entry| (entry.account.as_str(), entry.command.as_str()))
        .collect();
    assert_eq!(running, [("Work", "cargo test")]);
}

#[tokio::test]
async fn slots_and_places_in_line_nobody_holds_are_free_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let left = [
        "queue.lock",
        "next-ticket",
        "slot-1.lock",
        "slot-1.json",
        "slot-2.lock",
        "ticket-12.lock",
        "ticket-12.json",
    ];
    let paths = left_by_a_run(dir.path(), &[]);
    let folder = paths.run_dir().join(BUILD_SLOTS_DIR);
    fs::create_dir_all(&folder).unwrap();
    for name in left {
        fs::write(folder.join(name), NOTE).unwrap();
    }
    clear_run_dir(&paths).unwrap();
    assert_eq!(names(&folder), set(&left));
    let queue = HostJobs::new(None, Some(folder)).build_queue().await;
    assert!(queue.running.is_empty() && queue.queued.is_empty());
}

#[test]
fn a_restart_clears_run_but_for_the_lock_and_the_build_slots() {
    let dir = tempfile::tempdir().unwrap();
    let paths = left_by_a_run(
        dir.path(),
        &[
            "daemon.lock",
            "daemon.pid",
            "pids/4000",
            "host-builds/slot-1.lock",
            "host-builds/slot-3.lock",
            "host-builds/slot-x.json",
            "host-builds/ticket-1.txt",
            "host-builds/ticket-.lock",
            "host-builds/notes.txt",
            "host-builds/queue.lock/inside",
            "host-builds/more/inside",
        ],
    );
    clear_run_dir(&paths).unwrap();
    let run = paths.run_dir();
    assert_eq!(names(&run), set(&["daemon.lock", "host-builds", "pids"]));
    assert_eq!(names(&run.join("pids")), set(&[]));
    assert_eq!(names(&run.join("host-builds")), set(&["slot-1.lock"]));
}

#[cfg(unix)]
#[test]
fn links_among_the_build_slots_go_and_what_they_lead_to_stays() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let dir = tempfile::tempdir().unwrap();
    let outside = dir.path().join("outside");
    fs::create_dir(&outside).unwrap();
    for name in ["slot-1.lock", "mine.txt"] {
        fs::write(outside.join(name), "mine").unwrap();
    }
    let stays = || {
        for name in ["slot-1.lock", "mine.txt"] {
            assert_eq!(fs::read_to_string(outside.join(name)).unwrap(), "mine");
        }
        assert_eq!(names(&outside), set(&["mine.txt", "slot-1.lock"]));
    };

    let paths = left_by_a_run(dir.path(), &["host-builds/slot-2.lock"]);
    let folder = paths.run_dir().join(BUILD_SLOTS_DIR);
    symlink(outside.join("slot-1.lock"), folder.join("slot-1.lock")).unwrap();
    symlink(&outside, folder.join("ticket-1.lock")).unwrap();
    clear_run_dir(&paths).unwrap();
    assert_eq!(names(&folder), set(&["slot-2.lock"]));
    stays();

    fs::remove_dir_all(&folder).unwrap();
    symlink(&outside, &folder).unwrap();
    clear_run_dir(&paths).unwrap();
    let made = fs::symlink_metadata(&folder).unwrap();
    assert!(made.is_dir());
    assert_eq!(made.permissions().mode() & 0o777, 0o700);
    assert_eq!(names(&folder), set(&[]));
    stays();
}
