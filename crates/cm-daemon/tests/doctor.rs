//! `system.doctor` against an in-process daemon with a temporary home folder.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_model::{DiskLocationId, InstanceId, Language, Profile};
use cm_platform::Paths;
use cm_proto::catalog::describe_check;
use cm_proto::method;
use cm_proto::{Check, CheckId, CheckOutcome, CheckStatus, InstallShortcuts};
use cm_store::{DiskLeftoverRecord, Store};
use common::disks::Disk;
use common::{TestDaemon, create_instance, fast_timing};
use tempfile::TempDir;

fn find(checks: &[Check], id: CheckId) -> &Check {
    checks.iter().find(|check| check.id == id).unwrap()
}

/// Every check came to an outcome it can have, and has a whole text for it.
fn have_texts(checks: &[Check]) {
    for check in checks {
        assert!(
            check.id.outcomes().contains(&check.outcome),
            "{} can't be {}",
            check.id,
            check.outcome
        );
        for language in [Language::En, Language::ZhTw] {
            let text = describe_check(check, language);
            assert_ne!(text, check.key(), "{} has no text", check.key());
            assert!(!text.contains('{'), "unfilled placeholder in {text}");
        }
    }
}

#[tokio::test]
async fn reports_every_check_once_in_a_stable_order_with_text() {
    let daemon = TestDaemon::start().await;
    std::fs::write(daemon.home().join(".zshrc"), "").unwrap();
    let client = daemon.client().await;
    let checks = client.call::<method::SystemDoctor>(()).await.unwrap();
    let ids: Vec<CheckId> = checks.iter().map(|check| check.id).collect();
    // The two about places outside the data folder are only there once accounts' disks are.
    let expected: Vec<CheckId> = CheckId::ALL
        .iter()
        .copied()
        .filter(|id| !matches!(id, CheckId::DiskLocation | CheckId::DiskLocationEncryption))
        .collect();
    assert_eq!(ids, expected);
    have_texts(&checks);
    assert_eq!(find(&checks, CheckId::Daemon).status, CheckStatus::Ok);
    assert_eq!(find(&checks, CheckId::DataDir).status, CheckStatus::Ok);
    assert_eq!(find(&checks, CheckId::Keychain).status, CheckStatus::Ok);
    assert_eq!(
        find(&checks, CheckId::LinuxImage).outcome,
        CheckOutcome::Missing
    );
    let shortcuts = find(&checks, CheckId::Shortcuts);
    assert_eq!(shortcuts.outcome, CheckOutcome::NotInstalled);
    assert_eq!(shortcuts.fix.as_deref(), Some("cm shortcuts install"));
    assert_eq!(
        find(&checks, CheckId::ShortcutsPath).outcome,
        CheckOutcome::NotOnPath
    );

    client
        .call::<method::ShortcutsInstall>(InstallShortcuts {
            dir: None,
            add_to_path: true,
        })
        .await
        .unwrap();
    let checks = client.call::<method::SystemDoctor>(()).await.unwrap();
    assert_eq!(find(&checks, CheckId::Shortcuts).status, CheckStatus::Ok);
    assert_eq!(
        find(&checks, CheckId::ShortcutsPath).status,
        CheckStatus::Ok
    );
    daemon.stop().await;
}

#[tokio::test]
async fn reports_each_place_accounts_disks_are_in_and_what_is_left_in_others() {
    const FORGOTTEN: &str = "/Volumes/Not connected/Claude Manager Linux";
    let (unused, gone) = (Disk::new(), Disk::new());
    let dir = TempDir::new().unwrap();
    let paths = Paths::with_root(Profile::Dev, dir.path().join("data"));
    paths.create_all().unwrap();
    let mut store = Store::open(&paths.state_db()).unwrap();
    for disk in [&unused, &gone] {
        store.add_disk_location(&disk.location).unwrap();
    }
    let mut preferences = store.load_preferences().unwrap();
    preferences.new_account_disk_location = Some(gone.location.id);
    store.save_preferences(&preferences).unwrap();
    let deleted = InstanceId::generate();
    store
        .add_disk_leftovers(&[DiskLeftoverRecord {
            location: DiskLocationId::generate(),
            folder: deleted.to_string(),
            instance: deleted,
            move_id: None,
            path: FORGOTTEN.into(),
            account: "Old".into(),
            deleted_at: jiff::Timestamp::now(),
        }])
        .unwrap();
    drop(store);
    let daemon = TestDaemon::start_in(dir, fast_timing()).await;
    let client = daemon.client().await;
    create_instance(&client, "Work", None).await;
    gone.disconnect();

    let checks = client.call::<method::SystemDoctor>(()).await.unwrap();

    have_texts(&checks);
    assert!(checks.is_sorted_by_key(|check| check.id));
    let about = |path: &str| -> Vec<(CheckId, CheckStatus, CheckOutcome)> {
        checks
            .iter()
            .filter(|check| check.params.get("path").is_some_and(|found| found == path))
            .map(|check| (check.id, check.status, check.outcome))
            .collect()
    };
    assert_eq!(
        about(&gone.location.path),
        [(
            CheckId::DiskLocation,
            CheckStatus::Error,
            CheckOutcome::Missing
        )]
    );
    assert_eq!(
        about(FORGOTTEN),
        [(
            CheckId::DiskLocation,
            CheckStatus::Info,
            CheckOutcome::Leftover
        )]
    );
    let there = about(&unused.location.path);
    let ids: Vec<CheckId> = there.iter().map(|(id, ..)| *id).collect();
    let mut expected = vec![CheckId::DiskLocation, CheckId::DiskLocationEncryption];
    if cfg!(target_os = "linux") {
        expected.pop(); // Nothing there tells whether a disk is encrypted.
    }
    assert_eq!(ids, expected);
    let (_, status, outcome) = there[0];
    assert!(
        matches!(
            outcome,
            CheckOutcome::Ok | CheckOutcome::Low | CheckOutcome::Critical
        ),
        "{outcome}"
    );
    assert!(status <= CheckStatus::Info, "nothing uses it: {status}");
    daemon.stop().await;
}
