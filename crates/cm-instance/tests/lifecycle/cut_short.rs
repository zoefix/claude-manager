//! A daemon that is killed while a private Linux runs for it, to export an account or to give a
//! new one's disk its identity. What it leaves of that goes, and the account loses nothing.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use cm_instance::clear_worker_leftovers;
use cm_instance::testing::IMAGE_VERSION;

use crate::boot::of_the_kind_made_now;
use crate::export::export;
use crate::fixture::Fixture;

/// What `another_daemon` does, on which data folder and with which account.
const WORK: &str = "CM_TEST_WORK";
const ROOT: &str = "CM_TEST_ROOT";
const ACCOUNT: &str = "CM_TEST_ACCOUNT";
const AT_WORK: &str = "its private Linux runs";

/// Another daemon on the data folder of a fixture, with a private Linux that never gets anywhere.
struct OtherDaemon(Child);

impl OtherDaemon {
    fn at_work(work: &str, fixture: &Fixture) -> Self {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "cut_short::another_daemon",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(WORK, work)
            .env(ROOT, &fixture.root)
            .env(ACCOUNT, fixture.runtime.id().to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut other = Self(cm_platform::spawn_std_child(&mut command).unwrap());
        let said = BufReader::new(other.0.stdout.take().unwrap());
        let is_at_work = said
            .lines()
            .any(|line| line.is_ok_and(|line| line.contains(AT_WORK)));
        assert!(is_at_work, "the other daemon did not get to its work");
        other
    }
}

/// Killed outright, as by a crash: nothing of its own runs any more.
impl Drop for OtherDaemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test]
#[ignore = "another daemon, for the tests below: works until it is killed"]
async fn another_daemon() {
    let Some(root) = std::env::var_os(ROOT) else {
        return;
    };
    let is_making = std::env::var(WORK).unwrap() == "create";
    let id = std::env::var(ACCOUNT).unwrap().parse().unwrap();
    let root = PathBuf::from(root);
    let configure = |spec: &mut cm_instance::InstanceSpec| {
        of_the_kind_made_now(spec);
        spec.id = id;
    };
    let fixture = Fixture::on(&root, configure, false);
    fixture.hypervisor.behavior.lock().unwrap().ssh_never = true;
    let work = async {
        if is_making {
            fixture.runtime.create().await.err()
        } else {
            let workspace = root.join("workspace of the other");
            std::fs::create_dir(&workspace).unwrap();
            export(&fixture, workspace, true).await.0.err()
        }
    };
    let says = async {
        fixture.first_vm_after_some_tries().await;
        println!("{AT_WORK}");
        std::future::pending::<()>().await;
    };
    tokio::select! {
        ended = work => panic!("it ended by itself: {ended:?}"),
        () = says => {}
    }
}

/// Every file in `folder`, with its length and what it holds. The disk of a private Linux is 8 GB
/// long, with next to nothing in it: there the length has to do.
fn files(folder: &Path) -> BTreeMap<PathBuf, (u64, Vec<u8>)> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files(&path));
            continue;
        }
        let length = path.metadata().unwrap().len();
        let holds = if length < 1 << 30 {
            std::fs::read(&path).unwrap()
        } else {
            Vec::new()
        };
        found.insert(path, (length, holds));
    }
    found
}

fn folders(instances: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(instances)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect()
}

#[tokio::test]
async fn a_new_account_is_made_from_the_beginning_after_its_daemon_was_killed() {
    let fixture = Fixture::with(of_the_kind_made_now);
    let instances = fixture.root.join("instances");
    let account = fixture.instance_dir();
    let other = OtherDaemon::at_work("create", &fixture);
    let at_work = files(&instances);
    assert_eq!(folders(&instances).len(), 2, "the account's and another");

    clear_worker_leftovers(&instances);
    assert_eq!(files(&instances), at_work, "the other daemon is at work");

    drop(other);
    let before = files(&account);
    clear_worker_leftovers(&instances);
    assert_eq!(folders(&instances), [account.as_path()]);
    assert_eq!(files(&account), before, "nothing of the account's went");

    // A base image to know the new disk by.
    let base: Vec<u8> = (0..1u32 << 18).flat_map(u32::to_le_bytes).collect();
    let images = fixture.root.join("components/linux");
    std::fs::write(images.join(IMAGE_VERSION).join("disk.raw"), &base).unwrap();
    fixture.runtime.create().await.unwrap();
    let disk = std::fs::read(account.join("vm/disk.img")).unwrap();
    assert_eq!(disk.len(), 4 << 20);
    let (own, grown) = disk.split_at(base.len());
    assert!(own == base, "every byte of the base image");
    assert!(grown.iter().all(|byte| *byte == 0));
    assert!(account.join("instance.json").exists());
    assert!(!account.join(".creating").exists());
    fixture.runtime.ensure_ready().await.unwrap();
    assert_eq!(folders(&instances), [account]);
}

#[tokio::test]
async fn the_next_new_account_clears_what_one_that_was_killed_left() {
    let fixture = Fixture::with(of_the_kind_made_now);
    drop(OtherDaemon::at_work("create", &fixture));
    let instances = fixture.root.join("instances");
    assert_eq!(folders(&instances).len(), 2);

    fixture.runtime.create().await.unwrap();

    assert_eq!(folders(&instances), [fixture.instance_dir()]);
    fixture.runtime.ensure_ready().await.unwrap();
}

#[tokio::test]
async fn the_next_export_clears_what_one_that_was_killed_left() {
    let fixture = Fixture::new().created().await;
    let instances = fixture.root.join("instances");
    let account = files(&fixture.instance_dir());
    drop(OtherDaemon::at_work("export", &fixture));
    assert_eq!(folders(&instances).len(), 2);

    let workspace = fixture.root.join("workspace");
    std::fs::create_dir(&workspace).unwrap();
    // The fake Linux has no disks to copy, which it says once it has started.
    let (result, asked) = export(&fixture, workspace, true).await;
    assert!(result.is_err());
    assert_eq!(asked, [None]);

    assert_eq!(folders(&instances), [fixture.instance_dir()]);
    assert_eq!(files(&fixture.instance_dir()), account);
}
