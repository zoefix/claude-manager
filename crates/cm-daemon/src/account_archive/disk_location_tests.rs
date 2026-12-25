//! Where an account's disk is belongs to one computer: copies have the same in them wherever it
//! is and never say it, and an imported account's disk is in the data folder.
use std::fs;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use cm_instance::InstanceDir;
use cm_model::DiskLocationId;
use cm_platform::MemoryStore;
use cm_store::{DiskLocationRecord, NewInstanceRecord, Store};
use jiff::Timestamp;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::error::ArchiveError;
use super::files::{self, Source};
use super::format::Entry;
use super::progress::Progress;
use super::tests::{extracted_stage, fixture, password};
use super::{codec, commit, configuration};

/// What a copy has of an account made by [`fill`].
const COPIED: [&str; 7] = [
    "instance.json",
    "keys",
    "keys/id_ed25519",
    "vm",
    "vm/disk.img",
    "vm/seed.img",
    "vm/uefi-vars.fd",
];

/// The files of an account that has Linux, its disk wherever `dir` has it.
fn fill(dir: &InstanceDir) {
    for folder in [dir.root().to_owned(), dir.keys(), dir.vm()] {
        cm_platform::create_private_dir(&folder).unwrap();
    }
    fs::write(dir.record(), b"{\"format\":1}").unwrap();
    fs::write(dir.keys().join("id_ed25519"), b"test-only guest key").unwrap();
    let mut disk = fs::File::create(dir.disk()).unwrap();
    disk.set_len(12 * 1024 * 1024 + 7).unwrap();
    disk.seek(SeekFrom::Start(3 * 1024 * 1024 + 91)).unwrap();
    disk.write_all(b"persisted app state").unwrap();
    fs::write(dir.seed(), b"private seed").unwrap();
    fs::write(dir.uefi_variables(), b"firmware variables").unwrap();
    fs::write(dir.vm().join("console.log"), b"must not travel").unwrap();
}

/// An account with its disk on another disk, and what may lie around of moving it there and back.
fn account_elsewhere() -> (tempfile::TempDir, InstanceDir) {
    let computer = tempfile::tempdir().unwrap();
    let volume = computer.path().join("Disk");
    fs::create_dir(&volume).unwrap();
    let place = cm_instance::testing::disk_location(&volume);
    let instances = computer.path().join("instances");
    let dir = InstanceDir::new(&instances, Uuid::new_v4()).at(Some(place));
    fill(&dir);
    fs::write(dir.vm().join(".cm-move.json"), b"{}").unwrap();
    for stale in ["vm", ".moving-vm"] {
        let folder = dir.root().join(stale);
        cm_platform::create_private_dir(&folder).unwrap();
        for name in ["disk.img", "seed.img"] {
            fs::write(folder.join(name), b"not the account's disk any more").unwrap();
        }
    }
    (computer, dir)
}

fn scan(source: &Source, disk: Option<&files::DiskOverride>) -> Vec<Entry> {
    files::scan_with_disk(source, disk, &CancellationToken::new(), &Progress::silent()).unwrap()
}

/// Saves `entries` of `source` as a copy and takes it apart again.
fn copied(source: &Source, schema: u32, entries: Vec<Entry>) -> tempfile::TempDir {
    let (_, mut manifest) = fixture();
    manifest.schema = schema;
    manifest.entries = entries;
    let output = tempfile::tempdir().unwrap();
    let archive = output.path().join("account.cmaccount");
    let token = CancellationToken::new();
    codec::write_with_progress(
        source,
        &archive,
        &manifest,
        &password(),
        false,
        4,
        &token,
        &Progress::silent(),
        &output.path().join("notes"),
    )
    .unwrap();
    let target = tempfile::tempdir().unwrap();
    codec::read(&archive, &password(), Some(target.path()), &token).unwrap();
    target
}

/// Every file and folder below `root`, by its name in a copy.
fn names(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut left = vec![PathBuf::new()];
    while let Some(folder) = left.pop() {
        for entry in fs::read_dir(root.join(&folder)).unwrap() {
            let entry = entry.unwrap();
            let name = folder.join(entry.file_name());
            found.push(name.to_str().unwrap().replace('\\', "/"));
            if entry.file_type().unwrap().is_dir() {
                left.push(name);
            }
        }
    }
    found.sort();
    found
}

#[test]
fn a_copy_has_the_same_in_it_wherever_the_disk_is() {
    let (_computer, there) = account_elsewhere();
    let data = tempfile::tempdir().unwrap();
    let here = InstanceDir::new(data.path(), Uuid::new_v4());
    fill(&here);

    let source = Source::of(&there);
    let entries = scan(&source, None);
    let listed: Vec<&str> = entries.iter().map(|entry| entry.path.as_str()).collect();
    assert_eq!(listed, COPIED);
    assert_eq!(
        serde_json::to_value(&entries).unwrap(),
        serde_json::to_value(scan(&Source::of(&here), None)).unwrap()
    );

    let copy = copied(&source, 1, entries);
    assert_eq!(names(copy.path()), COPIED);
    for (name, original) in [
        ("instance.json", there.record()),
        ("keys/id_ed25519", there.keys().join("id_ed25519")),
        ("vm/disk.img", there.disk()),
        ("vm/seed.img", there.seed()),
        ("vm/uefi-vars.fd", there.uefi_variables()),
    ] {
        assert!(
            fs::read(copy.path().join(name)).unwrap() == fs::read(original).unwrap(),
            "{name}"
        );
    }
}

#[test]
fn the_cleaned_disk_stands_in_for_one_that_is_elsewhere() {
    let (_computer, there) = account_elsewhere();
    let source = Source::of(&there);
    let token = CancellationToken::new();
    let path = files::disk_path(&source, &token).unwrap().unwrap();
    assert_eq!(path, there.disk());
    let workspace = tempfile::tempdir().unwrap();
    let cleaned = workspace.path().join("cleaned.img");
    fs::write(&cleaned, b"without conversations").unwrap();
    let disk = files::DiskOverride {
        path: cleaned,
        original: files::snapshot(&path, &token, &Progress::silent()).unwrap(),
    };

    let copy = copied(&source, 2, scan(&source, Some(&disk)));
    assert_eq!(names(copy.path()), COPIED);
    assert_eq!(
        fs::read(copy.path().join("vm/disk.img")).unwrap(),
        b"without conversations"
    );
    assert_eq!(
        fs::read(copy.path().join("vm/seed.img")).unwrap(),
        b"private seed"
    );

    // The disk goes away after it was found: there is no listing without it.
    fs::rename(there.vm(), workspace.path().join("away")).unwrap();
    let listed = files::scan_with_disk(&source, Some(&disk), &token, &Progress::silent());
    assert!(matches!(listed, Err(ArchiveError::File { .. })));
}

#[test]
fn an_account_without_linux_has_none_to_copy_elsewhere_either() {
    let (_computer, there) = account_elsewhere();
    fs::remove_dir_all(there.vm()).unwrap();
    let source = Source::of(&there);
    let token = CancellationToken::new();
    assert_eq!(files::disk_path(&source, &token).unwrap(), None);
    let entries = scan(&source, None);
    let listed: Vec<&str> = entries.iter().map(|entry| entry.path.as_str()).collect();
    assert_eq!(
        listed,
        COPIED[..3],
        "the disk it once had in the data folder is no stand-in"
    );
}

#[test]
fn a_copy_does_not_say_where_the_disk_was() {
    let (_source, original) = fixture();
    let account = original.instance;
    let mut store = Store::open_in_memory().unwrap();
    let disk = DiskLocationRecord {
        id: DiskLocationId::generate(),
        path: "/Volumes/Disk/Claude Manager Linux".into(),
        created_at: Timestamp::now(),
    };
    store.add_disk_location(&disk).unwrap();
    store
        .create_instance(NewInstanceRecord {
            id: account.id,
            name: account.name,
            color: None,
            proxy_id: None,
            environment: account.environment,
            resources: account.resources,
            hardware: cm_model::HardwareProfile::default(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            disk_location: Some(disk.id),
            has_claude: true,
            has_codex: false,
            created_at: Timestamp::now(),
        })
        .unwrap();

    let copied = configuration::collect(&store, &MemoryStore::new(), account.id).unwrap();

    let copied = serde_json::to_value(&copied).unwrap();
    assert_eq!(copied["instance"]["id"], account.id.to_string());
    assert!(copied["instance"].get("diskLocation").is_none());
    assert_eq!(
        store.instance(account.id).unwrap().unwrap().disk_location,
        Some(disk.id)
    );
}

#[test]
fn an_imported_accounts_disk_is_in_the_data_folder() {
    let (source, mut manifest) = fixture();
    manifest.instance.disk_location = Some(DiskLocationId::generate());
    let data = tempfile::tempdir().unwrap();
    let instances = data.path().join("instances");
    cm_platform::create_private_dir(&instances).unwrap();
    let mut store = Store::open_in_memory().unwrap();
    let stage = extracted_stage(source.path(), &manifest, data.path());

    let applied =
        commit::apply(&mut store, &MemoryStore::new(), &instances, stage, manifest).unwrap();

    let id = applied.instance.id;
    assert_eq!(applied.instance.disk_location, None);
    assert_eq!(store.instance(id).unwrap().unwrap().disk_location, None);
    assert!(instances.join(id.to_string()).join("vm/disk.img").is_file());
}
