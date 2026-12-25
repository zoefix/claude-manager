#![allow(clippy::unwrap_used)]

use std::fs::{self, File, OpenOptions};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Barrier;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::handover::{GIVEN, take_back};
use super::{BuildRequest, BuildSlots, Slot};

/// The slot file, and the file with which to ask for it, of the helper below.
const SLOT_VARIABLE: &str = "HOSTCTL_TEST_SLOT_FILE";
const ASKING_VARIABLE: &str = "HOSTCTL_TEST_ASKING_FILE";

fn slots(folder: &Path, account: &str) -> BuildSlots {
    BuildSlots::new(folder.to_owned(), account.to_owned()).waiting(Duration::from_secs(60))
}

async fn taken(folder: &Path, account: &str) -> Slot {
    let request = BuildRequest::default();
    slots(folder, account).take(&request).await.unwrap()
}

fn open(path: &Path) -> File {
    let mut options = OpenOptions::new();
    options.read(true).write(true).open(path).unwrap()
}

/// The names in the notes of the slots that are held.
async fn holders(folder: &Path) -> Vec<String> {
    let state = slots(folder, "Z").state().await.unwrap();
    state.running.into_iter().map(|entry| entry.who).collect()
}

/// Run by the test below in a child process: takes over a slot and holds it until it is
/// killed, as the process around a detached build does on Windows.
#[test]
#[ignore = "a helper that a test runs in a child process"]
fn take_over_a_slot() {
    let Some(slot) = std::env::var_os(SLOT_VARIABLE) else {
        return;
    };
    let asking = std::env::var_os(ASKING_VARIABLE).unwrap();
    let lock = open(Path::new(&slot));
    // Slow at both steps, as on a busy computer: whoever does not wait for it goes wrong.
    let pause = || std::thread::sleep(Duration::from_millis(500));
    pause();
    fs::write(&asking, "").unwrap();
    while fs::read_to_string(&asking).unwrap() != GIVEN {
        std::thread::sleep(Duration::from_millis(20));
    }
    pause();
    while lock.try_lock().is_err() {
        std::thread::sleep(Duration::from_millis(20));
    }
    fs::rename(&asking, Path::new(&asking).with_extension("taken")).unwrap();
    std::thread::sleep(Duration::from_secs(120));
}

fn helper(slot: &Slot, asking: &Path) -> Child {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "build_slots::handover_tests::take_over_a_slot",
            "--ignored",
            "--test-threads=1",
        ])
        .env(SLOT_VARIABLE, slot.lock_path())
        .env(ASKING_VARIABLE, asking)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cm_platform::spawn_std_child(&mut command).unwrap()
}

#[tokio::test]
async fn another_process_takes_a_slot_over_and_nobody_gets_in_between() {
    let dir = tempfile::tempdir().unwrap();
    let slot = taken(dir.path(), "A").await;
    let _other = taken(dir.path(), "B").await;
    let asking = dir.path().join("asking");
    let mut helper = helper(&slot, &asking);

    // Another account asks for a slot again and again, far more often than one would.
    let is_over = AtomicBool::new(false);
    let (handed, got_in) = std::thread::scope(|scope| {
        let eager = scope.spawn(|| {
            let eager = slots(dir.path(), "C");
            let mut ticket = None;
            while !is_over.load(Ordering::Relaxed) {
                let attempt = eager.try_take(1_000, &BuildRequest::default(), &mut ticket);
                if let Ok(super::Attempt::Taken(..)) = attempt {
                    return true;
                }
            }
            false
        });
        let handed = slot.hand_over(&asking, || matches!(helper.try_wait(), Ok(None)));
        is_over.store(true, Ordering::Relaxed);
        (handed, eager.join().unwrap())
    });
    assert!(!got_in, "the slot went to another build");
    handed.unwrap();
    assert_eq!(holders(dir.path()).await, ["account A", "account B"]);

    helper.kill().unwrap();
    helper.wait().unwrap();
    let _next = taken(dir.path(), "C").await;
}

#[tokio::test]
async fn a_slot_goes_back_when_the_other_process_ends_without_it() {
    let dir = tempfile::tempdir().unwrap();
    let asking = dir.path().join("asking");
    let _other = taken(dir.path(), "B").await;
    // It never asks, or asks and is gone before it has the lock.
    for looks in [0, 5] {
        let slot = taken(dir.path(), "A").await;
        if looks > 0 {
            fs::write(&asking, "").unwrap();
        }
        let mut left = looks;
        let refused = slot.hand_over(&asking, || {
            left -= 1;
            left > 0
        });
        let refused = refused.unwrap_err().to_string();
        assert!(refused.contains("was not started"), "{refused}");
        assert!(!dir.path().join("slot-2.json").exists());
        assert!(!asking.exists(), "it could still count as given");
        let _next = taken(dir.path(), "C").await;
    }
}

/// The other process moves the file away when it takes a slot; we remove it when that took too
/// long. Both at once must not end with a build that runs but was refused, or the reverse.
#[test]
fn only_one_side_gets_the_file_that_gives_a_slot() {
    let dir = tempfile::tempdir().unwrap();
    let asking = dir.path().join("asking");
    let taken = dir.path().join("asking.taken");
    for _ in 0..300 {
        fs::write(&asking, GIVEN).unwrap();
        let start = Barrier::new(2);
        let (is_taken, is_refused) = std::thread::scope(|scope| {
            let other = scope.spawn(|| {
                start.wait();
                fs::rename(&asking, &taken).is_ok()
            });
            start.wait();
            let is_refused = take_back(&asking);
            (other.join().unwrap(), is_refused)
        });
        assert_ne!(is_taken, is_refused);
        assert!(!asking.exists());
    }
}
