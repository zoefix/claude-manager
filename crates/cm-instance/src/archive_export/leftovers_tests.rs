use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use super::super::cleanup::Worker;
use super::*;

const MARK: &str = ".worker";
/// The folder that `work_until_killed` works in.
const FOLDER_VARIABLE: &str = "CM_TEST_WORK_IN";
const AT_WORK: &str = "at work";

fn instances() -> (tempfile::TempDir, PathBuf) {
    let scratch = tempfile::tempdir().unwrap();
    let instances = scratch.path().join("instances");
    cm_platform::create_private_dir(&instances).unwrap();
    (scratch, instances)
}

/// A worker whose Linux has its disk and its keys.
fn at_work(instances: &Path) -> Worker {
    let worker = Worker::create(instances).unwrap();
    let dir = worker.dir();
    dir.create_private_dirs().unwrap();
    fs::create_dir(dir.keys()).unwrap();
    fs::write(dir.keys().join("client_ed25519"), b"a key").unwrap();
    fs::write(dir.disk(), b"a copy of the base image").unwrap();
    worker
}

/// An account's folder with a disk, and nothing yet that says whose it is.
fn folder_of_an_account(instances: &Path) -> (Uuid, InstanceDir) {
    let id = Uuid::new_v4();
    let dir = InstanceDir::new(instances, id);
    dir.create_private_dirs().unwrap();
    fs::write(dir.disk(), b"the account's own").unwrap();
    (id, dir)
}

/// As every version writes it that knows format 1.
fn mark(folder: &Path, worker: Uuid) {
    let said = format!(r#"{{"format":1,"worker":"{worker}"}}"#);
    fs::write(folder.join(MARK), said).unwrap();
}

/// Everything in `folder`, with what its files hold.
fn tree(folder: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let is_folder = fs::symlink_metadata(&path).unwrap().is_dir();
        if is_folder {
            found.extend(tree(&path));
        }
        let holds = (!is_folder).then(|| fs::read(&path).unwrap_or_default());
        found.insert(path, holds);
    }
    found
}

/// Another test that starts a program holds a copy of every open file until its exec, and with it
/// the mark of a worker that is gone.
fn clear_until_gone(instances: &Path, left: &InstanceDir, patience: Duration) {
    let started = Instant::now();
    while left.root().exists() {
        assert!(started.elapsed() < Duration::from_secs(20), "still there");
        clear(instances, patience);
    }
}

#[test]
fn what_a_worker_left_goes_and_what_is_beside_it_stays() {
    let (_scratch, instances) = instances();
    let (_, account) = folder_of_an_account(&instances);
    fs::write(account.record(), b"{}").unwrap();
    fs::write(instances.join(".DS_Store"), b"").unwrap();
    let running = at_work(&instances);
    let before = tree(&instances);
    let left = [at_work(&instances), at_work(&instances)].map(Worker::cut_short);
    assert_ne!(tree(&instances), before);

    for dir in left {
        clear_until_gone(&instances, &dir, Duration::ZERO);
    }
    assert_eq!(tree(&instances), before);
    drop(running);
}

#[test]
fn an_accounts_folder_is_never_touched() {
    let (_scratch, instances) = instances();
    // As they are.
    let (_, created) = folder_of_an_account(&instances);
    fs::write(created.record(), b"{}").unwrap();
    let (_, half_made) = folder_of_an_account(&instances);
    fs::write(half_made.creating_marker(), b"").unwrap();
    let (_, unclear) = folder_of_an_account(&instances);
    fs::write(unclear.root().join("avatar.png"), b"a picture").unwrap();
    fs::create_dir(instances.join(Uuid::new_v4().to_string())).unwrap();
    // With a mark in them, however it got there.
    let (id, created) = folder_of_an_account(&instances);
    fs::write(created.record(), b"not even a record").unwrap();
    mark(created.root(), id);
    let (id, half_made) = folder_of_an_account(&instances);
    fs::write(half_made.creating_marker(), b"").unwrap();
    mark(half_made.root(), id);
    let (_, with_anothers) = folder_of_an_account(&instances);
    mark(with_anothers.root(), id);
    // Not where a worker works.
    let id = Uuid::new_v4();
    let renamed = instances.join(id.to_string().to_uppercase());
    fs::create_dir(&renamed).unwrap();
    mark(&renamed, id);
    #[cfg(unix)]
    {
        let id = Uuid::new_v4();
        let elsewhere = instances.join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        mark(&elsewhere, id);
        std::os::unix::fs::symlink(&elsewhere, instances.join(id.to_string())).unwrap();
    }
    let before = tree(&instances);

    clear(&instances, Duration::ZERO);

    assert_eq!(tree(&instances), before);
}

/// Another spelling is the same folder where the disk tells no capitals apart.
#[test]
fn only_the_name_a_worker_gives_its_folder_counts() {
    let id = Uuid::from_u128(0xabc);
    assert_eq!(worker_named(&id.to_string()), Some(id));
    for other in [
        id.to_string().to_uppercase(),
        id.simple().to_string(),
        id.braced().to_string(),
        id.urn().to_string(),
    ] {
        assert_eq!(worker_named(&other), None, "{other}");
    }
}

#[test]
fn a_mark_that_leaves_any_doubt_keeps_its_folder() {
    let (_scratch, instances) = instances();
    let other = Uuid::new_v4();
    let own = "<the folder's own>";
    let too_long = format!(r#"{{"format":1,"worker":"{own}"{}}}"#, " ".repeat(2000));
    for said in [
        "",
        "\0\0\0\0\0\0\0\0",
        "not a mark",
        r#"{"format":1,"wor"#,
        r#"{"format":1}"#,
        r#"{"format":2,"worker":"<the folder's own>"}"#,
        &format!(r#"{{"format":1,"worker":"{other}"}}"#),
        &too_long,
    ] {
        let worker = at_work(&instances);
        let said = said.replace(own, &worker.id().to_string());
        fs::write(worker.cut_short().root().join(MARK), said).unwrap();
    }
    let folder_as_mark = at_work(&instances).cut_short().root().join(MARK);
    fs::remove_file(&folder_as_mark).unwrap();
    fs::create_dir(&folder_as_mark).unwrap();
    #[cfg(unix)]
    {
        let worker = at_work(&instances);
        let id = worker.id();
        let folder = worker.cut_short().root().to_owned();
        fs::remove_file(folder.join(MARK)).unwrap();
        mark(&instances, id);
        std::os::unix::fs::symlink(instances.join(MARK), folder.join(MARK)).unwrap();
    }
    let before = tree(&instances);

    clear(&instances, Duration::ZERO);

    assert_eq!(tree(&instances), before);
}

#[test]
#[ignore = "another daemon at work, for the test below: until it is killed"]
fn work_until_killed() {
    let Some(instances) = std::env::var_os(FOLDER_VARIABLE) else {
        return;
    };
    let _worker = at_work(Path::new(&instances));
    println!("{AT_WORK}");
    sleep(Duration::from_secs(60));
}

#[test]
fn what_another_daemon_works_in_stays_until_that_is_gone() {
    let (_scratch, instances) = instances();
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "archive_export::leftovers::tests::work_until_killed",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(FOLDER_VARIABLE, &instances)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut other = cm_platform::spawn_std_child(&mut command).unwrap();
    let said = BufReader::new(other.stdout.take().unwrap());
    let is_at_work = said
        .lines()
        .any(|line| line.is_ok_and(|line| line.contains(AT_WORK)));
    assert!(is_at_work, "the other process did not get to work");
    let before = tree(&instances);

    clear(&instances, Duration::ZERO);
    let while_at_work = tree(&instances);

    // As it is when the daemon crashes or is killed: nothing of its own runs any more.
    other.kill().unwrap();
    other.wait().unwrap();
    assert_eq!(while_at_work, before);
    clear(&instances, Duration::ZERO);
    assert_eq!(tree(&instances), BTreeMap::new());
}

#[test]
fn a_linux_that_outlives_its_daemon_keeps_its_folder_until_it_has_ended() {
    let (_scratch, instances) = instances();
    let left = at_work(&instances).cut_short();
    // Windows deletes nothing that is open like this.
    let linux = cm_vm::disk::hold_disk(&left.vm()).unwrap().unwrap();
    clear(&instances, Duration::ZERO);
    assert!(left.disk().exists());

    let end = std::thread::spawn(move || {
        sleep(Duration::from_millis(300));
        drop(linux);
    });
    clear_until_gone(&instances, &left, Duration::from_secs(10));
    end.join().unwrap();
}

#[cfg(unix)]
#[test]
fn a_removal_that_was_cut_short_goes_on_the_next_time() {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;

    let (_scratch, instances) = instances();
    let left = at_work(&instances).cut_short();
    let stuck = left.vm().join("stuck");
    fs::create_dir(&stuck).unwrap();
    fs::write(stuck.join("file"), b"").unwrap();
    fs::set_permissions(&stuck, Permissions::from_mode(0o500)).unwrap();
    clear(&instances, Duration::ZERO);
    assert!(stuck.join("file").exists());

    fs::set_permissions(&stuck, Permissions::from_mode(0o700)).unwrap();
    clear_until_gone(&instances, &left, Duration::ZERO);
}
