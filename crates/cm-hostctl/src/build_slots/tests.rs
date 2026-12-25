#![allow(clippy::unwrap_used)]

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};

use super::*;

/// Names the slot file the helper below locks in its own process.
const HOLD_VARIABLE: &str = "HOSTCTL_TEST_HOLD_SLOT";
const HELD: &str = "slot held";

fn slots(dir: &Path, account: &str, owner: &str) -> BuildSlots {
    BuildSlots {
        folder: dir.to_owned(),
        account: account.to_owned(),
        owner: owner.to_owned(),
        connection: None,
        wait: Duration::ZERO,
        poll: Duration::from_millis(20),
        is_closed: Arc::default(),
    }
}

/// One attempt of a caller that is not yet in line.
fn attempt(slots: &BuildSlots, now: u64) -> Attempt {
    slots
        .try_take(now, &BuildRequest::default(), &mut None)
        .unwrap()
}

fn taken(attempt: Attempt) -> File {
    match attempt {
        Attempt::Taken(lock, _) => lock,
        Attempt::Busy { holders, .. } => panic!("no slot was free: {holders:?}"),
    }
}

fn holders(attempt: Attempt) -> Vec<String> {
    match attempt {
        Attempt::Taken(..) => panic!("a slot was free"),
        Attempt::Busy { holders, .. } => holders,
    }
}

/// A child that another test forks in this process shares our descriptors, and with them a
/// lock just let go, until it execs a moment later.
fn taken_soon(slots: &BuildSlots) -> File {
    for _ in 0..100 {
        if let Attempt::Taken(lock, _) = attempt(slots, 1_000) {
            return lock;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    taken(attempt(slots, 1_000))
}

fn request(command: &str) -> BuildRequest {
    BuildRequest {
        folder: "/Users/someone/project".to_owned(),
        command: command.to_owned(),
    }
}

#[test]
fn two_holders_block_a_third_until_one_lets_go() {
    let dir = tempfile::tempdir().unwrap();
    let first = taken(attempt(&slots(dir.path(), "A", "A#1"), 1_000));
    let _second = taken(attempt(&slots(dir.path(), "B", "B#2"), 2_000));
    let third = slots(dir.path(), "C", "C#3");
    assert_eq!(
        holders(attempt(&third, 62_000)),
        ["account A, for 1 min", "account B, for 1 min"]
    );
    drop(first);
    let _third = taken_soon(&third);
}

#[test]
fn names_holders_of_this_account_and_this_session() {
    let dir = tempfile::tempdir().unwrap();
    let _first = taken(attempt(&slots(dir.path(), "A", "A#1"), 1_000));
    let _second = taken(attempt(&slots(dir.path(), "A", "A#2"), 1_000));
    assert_eq!(
        holders(attempt(&slots(dir.path(), "A", "A#2"), 4_000)),
        [
            "another Claude session of this account, for 3 s",
            "another command of this session, for 3 s"
        ]
    );
}

#[test]
fn garbage_in_the_slot_files_is_harmless() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("slot-1.lock"), b"\0\xff not a lock").unwrap();
    let _first = taken(attempt(&slots(dir.path(), "A", "A#1"), 1_000));
    let _second = taken(attempt(&slots(dir.path(), "B", "B#2"), 1_000));
    fs::write(dir.path().join("slot-1.json"), b"{not json").unwrap();
    fs::write(
        dir.path().join("slot-2.json"),
        br#"{"account":"\u0007X\u001b","since":99999999999999}"#,
    )
    .unwrap();
    fs::write(dir.path().join("ticket-x.lock"), b"?").unwrap();
    fs::write(dir.path().join("next-ticket"), b"not a number").unwrap();
    let third = slots(dir.path(), "C", "C#3");
    assert_eq!(
        holders(attempt(&third, 2_000)),
        ["an unknown account", "account X"]
    );
    fs::write(dir.path().join("slot-1.json"), vec![b' '; 10_000]).unwrap();
    assert_eq!(holders(attempt(&third, 2_000))[0], "an unknown account");
}

/// The daemon keeps the folder when it restarts, and with it what its last run left there.
#[test]
fn what_an_earlier_run_left_holds_nothing() {
    let dir = tempfile::tempdir().unwrap();
    for left in ["slot-1", "slot-2", "ticket-7"] {
        fs::write(dir.path().join(format!("{left}.lock")), b"").unwrap();
        let note = br#"{"account":"gone","since":1}"#;
        fs::write(dir.path().join(format!("{left}.json")), note).unwrap();
    }
    fs::write(dir.path().join("next-ticket"), b"7").unwrap();
    let _first = taken(attempt(&slots(dir.path(), "A", "A#1"), 1_000));
    let _second = taken(attempt(&slots(dir.path(), "B", "B#2"), 1_000));
    let mut place = None;
    let third = slots(dir.path(), "C", "C#3")
        .try_take(2_000, &BuildRequest::default(), &mut place)
        .unwrap();
    assert_eq!(holders(third), ["account A, for 1 s", "account B, for 1 s"]);
    assert_eq!(place.unwrap().number(), 8);
}

#[test]
fn waiters_take_turns_in_the_order_they_asked() {
    let dir = tempfile::tempdir().unwrap();
    let first = taken(attempt(&slots(dir.path(), "A", "A#1"), 1_000));
    let _second = taken(attempt(&slots(dir.path(), "B", "B#2"), 1_000));
    let earlier = slots(dir.path(), "C", "C#3");
    let later = slots(dir.path(), "D", "D#4");
    let mut earlier_place = None;
    let mut later_place = None;
    let ahead = |attempt: Attempt| match attempt {
        Attempt::Busy { ahead, .. } => ahead,
        Attempt::Taken(..) => panic!("a slot was free"),
    };
    let none = BuildRequest::default();
    assert_eq!(
        ahead(earlier.try_take(1_000, &none, &mut earlier_place).unwrap()),
        0
    );
    assert_eq!(
        ahead(later.try_take(1_000, &none, &mut later_place).unwrap()),
        1
    );
    drop(first);
    // The later one may not jump the line, and neither may a newcomer.
    assert_eq!(
        ahead(later.try_take(1_000, &none, &mut later_place).unwrap()),
        1
    );
    assert_eq!(ahead(attempt(&slots(dir.path(), "E", "E#5"), 1_000)), 2);
    let _third = (0..100)
        .find_map(
            |_| match earlier.try_take(1_000, &none, &mut earlier_place).unwrap() {
                Attempt::Taken(lock, _) => Some(lock),
                Attempt::Busy { .. } => {
                    std::thread::sleep(Duration::from_millis(20));
                    None
                }
            },
        )
        .expect("the first in line gets the freed slot");
    assert!(earlier_place.is_none(), "it left the line");
    assert_eq!(
        ahead(later.try_take(1_000, &none, &mut later_place).unwrap()),
        0
    );
}

/// As if the holder of the first ticket had not been heard from for a minute.
fn age_the_first_ticket(folder: &Path) {
    let mut options = OpenOptions::new();
    let ticket = options.write(true).open(folder.join("ticket-1.lock"));
    let long_ago = SystemTime::now() - Duration::from_secs(60);
    ticket.unwrap().set_modified(long_ago).unwrap();
}

#[test]
fn a_waiter_not_heard_from_loses_its_place() {
    let dir = tempfile::tempdir().unwrap();
    let _first = taken(attempt(&slots(dir.path(), "A", "A#1"), 1_000));
    let _second = taken(attempt(&slots(dir.path(), "B", "B#2"), 1_000));
    let mut hung = None;
    let waiting = slots(dir.path(), "C", "C#3");
    waiting
        .try_take(1_000, &BuildRequest::default(), &mut hung)
        .unwrap();
    age_the_first_ticket(dir.path());
    assert!(queue::waiting(dir.path()).unwrap().is_empty());
    hung.as_ref().unwrap().beat();
    assert_eq!(queue::waiting(dir.path()).unwrap(), [1]);
    drop(hung);
    assert!(queue::waiting(dir.path()).unwrap().is_empty());
    assert!(!dir.path().join("ticket-1.json").exists());
}

#[test]
fn a_waiter_keeps_its_place_while_the_line_is_taken() {
    let dir = tempfile::tempdir().unwrap();
    let _first = taken(attempt(&slots(dir.path(), "A", "A#1"), 1_000));
    let _second = taken(attempt(&slots(dir.path(), "B", "B#2"), 1_000));
    let waiting = slots(dir.path(), "C", "C#3");
    let mut place = None;
    let mut ask = || {
        let attempt = waiting.try_take(1_000, &BuildRequest::default(), &mut place);
        holders(attempt.unwrap())
    };
    assert_eq!(ask().len(), SLOTS);
    age_the_first_ticket(dir.path());
    let line = queue::lock_queue(dir.path()).unwrap();
    assert!(ask().is_empty(), "nobody can be seen now");
    drop(line);
    assert_eq!(queue::waiting(dir.path()).unwrap(), [1]);
}

/// A child that another thread is starting has a copy of every open file for a moment.
#[test]
fn the_line_is_let_go_of_whoever_has_a_copy_of_its_file() {
    let dir = tempfile::tempdir().unwrap();
    let line = queue::lock_queue(dir.path()).unwrap().unwrap();
    let _copy = line.0.try_clone().unwrap();
    drop(line);
    assert!(queue::lock_queue(dir.path()).unwrap().is_some());
}

#[tokio::test]
async fn names_whom_it_saw_last_when_the_line_is_taken_at_the_end() {
    let dir = tempfile::tempdir().unwrap();
    let none = BuildRequest::default();
    let _first = slots(dir.path(), "A", "A#1").take(&none).await.unwrap();
    let _second = slots(dir.path(), "B", "B#2").take(&none).await.unwrap();
    let third = slots(dir.path(), "C", "C#3").waiting(Duration::from_secs(3));
    let waiting = tokio::spawn(async move { third.take(&BuildRequest::default()).await });
    let line = loop {
        let line = queue::lock_queue(dir.path()).unwrap();
        if !queue::waiting(dir.path()).unwrap().is_empty() {
            break line;
        }
        drop(line);
        assert!(!waiting.is_finished(), "it gave up before it was seen");
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    let refused = waiting.await.unwrap().unwrap_err().to_string();
    drop(line);
    assert!(refused.contains("(account A, for "), "{refused}");
    assert!(refused.contains("; account B, for "), "{refused}");
}

#[tokio::test]
async fn shows_who_runs_and_who_waits_and_a_dropped_wait_leaves_the_line() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("builds");
    let viewer = slots(&folder, "A", "A#9");
    assert!(viewer.state().await.unwrap().running.is_empty());
    let first = slots(&folder, "A", "A#1")
        .take(&request("cargo build"))
        .await
        .unwrap();
    let _second = slots(&folder, "B", "B#2")
        .take(&request("pnpm test"))
        .await
        .unwrap();
    let third = slots(&folder, "C", "C#3").waiting(Duration::from_secs(30));
    let waiting = tokio::spawn(async move { third.take(&request("pytest")).await });
    let state = loop {
        let state = viewer.state().await.unwrap();
        if !state.waiting.is_empty() {
            break state;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_eq!(
        state
            .running
            .iter()
            .map(|entry| (entry.who.as_str(), entry.command.as_str()))
            .collect::<Vec<_>>(),
        [
            ("another Claude session of this account", "cargo build"),
            ("account B", "pnpm test")
        ]
    );
    let own: Vec<bool> = state.running.iter().map(|entry| entry.is_own).collect();
    assert_eq!(own, [true, false]);
    assert!(!state.waiting[0].is_own);
    assert_eq!(state.waiting.len(), 1);
    assert_eq!(state.waiting[0].who, "account C");
    assert_eq!(state.waiting[0].folder, "/Users/someone/project");
    assert!(state.waiting[0].for_millis.is_some());
    waiting.abort();
    let _ = waiting.await;
    for _ in 0..100 {
        if viewer.state().await.unwrap().waiting.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(viewer.state().await.unwrap().waiting.is_empty());
    drop(first);
    assert!(!folder.join("slot-1.json").exists());
}

/// Run by the test below in a child process: holds the slot file named by
/// `HOSTCTL_TEST_HOLD_SLOT` until it is killed.
#[test]
#[ignore = "a helper that the cross-process test runs in a child process"]
fn hold_a_slot_until_killed() {
    let Some(path) = std::env::var_os(HOLD_VARIABLE) else {
        return;
    };
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .unwrap();
    lock.lock().unwrap();
    println!("{HELD}");
    std::thread::sleep(Duration::from_secs(60));
}

#[test]
fn a_slot_held_by_another_process_counts_until_that_process_dies() {
    let dir = tempfile::tempdir().unwrap();
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "build_slots::tests::hold_a_slot_until_killed",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(HOLD_VARIABLE, dir.path().join("slot-1.lock"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut holder = cm_platform::spawn_std_child(&mut command).unwrap();
    let output = BufReader::new(holder.stdout.take().unwrap());
    let is_held = output
        .lines()
        .any(|line| line.is_ok_and(|line| line.contains(HELD)));
    assert!(is_held, "the helper process did not take the slot");

    let _ours = taken(attempt(&slots(dir.path(), "A", "A#1"), 1_000));
    let other = slots(dir.path(), "B", "B#2");
    assert_eq!(holders(attempt(&other, 1_000)).len(), SLOTS);

    holder.kill().unwrap();
    holder.wait().unwrap();
    let _freed = taken_soon(&other);
}

#[tokio::test]
async fn waits_for_a_slot_to_free_and_says_how_long_it_waited() {
    let dir = tempfile::tempdir().unwrap();
    let none = BuildRequest::default();
    let first = slots(dir.path(), "A", "A#1").take(&none).await.unwrap();
    assert_eq!(first.waited(), None);
    let _second = slots(dir.path(), "B", "B#2").take(&none).await.unwrap();
    let release = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(first);
    });
    let third = slots(dir.path(), "C", "C#3")
        .waiting(Duration::from_secs(10))
        .take(&none)
        .await
        .unwrap();
    assert!(
        third
            .waited()
            .is_some_and(|waited| waited >= Duration::from_millis(250)),
        "{:?}",
        third.waited()
    );
    release.await.unwrap();
}

#[tokio::test]
async fn who_waits_when_the_session_ends_gets_no_slot_even_if_one_frees() {
    let dir = tempfile::tempdir().unwrap();
    let none = BuildRequest::default();
    let first = slots(dir.path(), "A", "A#1").take(&none).await.unwrap();
    let _second = slots(dir.path(), "B", "B#2").take(&none).await.unwrap();
    let ending = slots(dir.path(), "C", "C#3").waiting(Duration::from_secs(60));
    let waiting = ending.clone();
    let waiting = tokio::spawn(async move { waiting.take(&BuildRequest::default()).await });
    let viewer = slots(dir.path(), "D", "D#4");
    while viewer.state().await.unwrap().waiting.is_empty() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    ending.close();
    drop(first);
    let refused = waiting.await.unwrap().unwrap_err();
    assert!(matches!(refused, SlotError::Closed), "{refused}");
    let next = slots(dir.path(), "E", "E#5").waiting(Duration::from_secs(60));
    next.take(&none).await.unwrap();
}

#[tokio::test]
async fn gives_up_after_the_wait_naming_the_holders() {
    let dir = tempfile::tempdir().unwrap();
    let nested = dir.path().join("run").join("host-builds");
    let none = BuildRequest::default();
    let _first = slots(&nested, "A", "A#1").take(&none).await.unwrap();
    let _second = slots(&nested, "B", "B#2").take(&none).await.unwrap();
    let refused = slots(&nested, "C", "C#3")
        .waiting(Duration::from_millis(200))
        .take(&none)
        .await
        .unwrap_err();
    assert!(matches!(&refused, SlotError::Busy { holders, .. } if holders.len() == 2));
    assert_eq!(
        refused.to_string(),
        "Two builds are already running on this computer (account A, for 0 s; account B, \
         for 0 s) and neither finished within 0 s."
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&nested).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }
}

/// The daemon's reader is tested against the same file.
#[test]
fn writes_notes_the_daemon_reads() {
    let shared: serde_json::Value =
        serde_json::from_str(include_str!("note-fixture.json")).unwrap();
    let note = Note {
        account: "Work".to_owned(),
        owner: "Work#4242".to_owned(),
        connection: Some("01920000-0000-7000-8000-000000000001".to_owned()),
        folder: "/Users/someone/project".to_owned(),
        command: "cargo test".to_owned(),
        since: 1_765_000_000_000,
    };
    assert_eq!(serde_json::to_value(note).unwrap(), shared);
}

#[test]
fn says_when_others_were_first_in_line() {
    let behind = SlotError::Busy {
        holders: vec!["account A, for 1 min".to_owned()],
        ahead: 2,
        waited: Duration::from_secs(600),
    };
    assert_eq!(
        behind.to_string(),
        "Builds on this computer run two at a time, in the order they asked (account A, for \
         1 min); after 10 min this one was still behind 2 earlier builds."
    );
}

#[test]
fn writes_durations_plainly() {
    assert_eq!(duration_text(40_500), "40 s");
    assert_eq!(duration_text(185_000), "3 min");
    assert_eq!(duration_text(3 * 3_600_000), "3 h");
}
