//! Which accounts this computer's own `ssh` may reach.
#![allow(clippy::unwrap_used)]

use cm_model::{
    Color, Environment, Instance, InstanceId, InstanceName, Locale, Preferences, Resources, Slot,
    Timezone,
};
use cm_store::{NewInstanceRecord, RestoreRecords, SshAccessRecord, Store, StoreError};
use jiff::Timestamp;
use pretty_assertions::assert_eq;

fn at(milliseconds: i64) -> Timestamp {
    Timestamp::from_millisecond(milliseconds).unwrap()
}

fn hardware() -> cm_model::HardwareProfile {
    cm_model::HardwareProfile::generate(cm_model::HardwareArch::host(), [0x22; 32], &[])
        .expect("the catalog builds a profile")
}

fn account(store: &mut Store, name: &str) -> Instance {
    store
        .create_instance(NewInstanceRecord {
            id: InstanceId::generate(),
            name: InstanceName::parse(name).unwrap(),
            color: None,
            proxy_id: None,
            environment: Environment {
                timezone: Timezone::utc(),
                locale: Locale::parse("en_US.UTF-8").unwrap(),
            },
            resources: Resources::DEFAULT,
            hardware: hardware(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            disk_location: None,
            has_claude: true,
            has_codex: false,
            created_at: Timestamp::UNIX_EPOCH,
        })
        .unwrap()
}

#[test]
fn accounts_start_without_ssh_access() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    assert!(!store.is_ssh_access_enabled(work.id).unwrap());
    assert!(store.list_ssh_access().unwrap().is_empty());
    assert!(!store.disable_ssh_access(work.id).unwrap());
}

#[test]
fn turning_it_on_and_off_is_per_account_and_repeatable() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let home = account(&mut store, "Home");
    let other = account(&mut store, "Other");

    assert!(store.enable_ssh_access(home.id, at(2_000)).unwrap());
    assert!(store.enable_ssh_access(work.id, at(3_000)).unwrap());
    assert!(
        !store.enable_ssh_access(home.id, at(9_000)).unwrap(),
        "already on"
    );
    assert_eq!(
        store.list_ssh_access().unwrap(),
        [
            SshAccessRecord {
                instance: home.id,
                created_at: at(2_000),
            },
            SshAccessRecord {
                instance: work.id,
                created_at: at(3_000),
            },
        ],
        "in the order they were turned on, keeping the first time"
    );
    assert!(store.is_ssh_access_enabled(work.id).unwrap());
    assert!(!store.is_ssh_access_enabled(other.id).unwrap());

    assert!(store.disable_ssh_access(home.id).unwrap());
    assert!(!store.disable_ssh_access(home.id).unwrap());
    assert!(!store.is_ssh_access_enabled(home.id).unwrap());
    assert!(store.is_ssh_access_enabled(work.id).unwrap());

    assert!(store.enable_ssh_access(home.id, at(5_000)).unwrap());
    assert_eq!(store.list_ssh_access().unwrap()[1].created_at, at(5_000));
}

#[test]
fn only_existing_accounts_can_have_it() {
    let mut store = Store::open_in_memory().unwrap();
    let stranger = InstanceId::generate();
    assert!(matches!(
        store.enable_ssh_access(stranger, at(1)),
        Err(StoreError::NotFound { what: "account", id }) if id == stranger.to_string()
    ));
    assert!(store.list_ssh_access().unwrap().is_empty());
    assert!(!store.is_ssh_access_enabled(stranger).unwrap());
}

#[test]
fn deleting_an_account_takes_its_ssh_access_along() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut store = Store::open(&path).unwrap();
    let work = account(&mut store, "Work");
    let home = account(&mut store, "Home");
    store.enable_ssh_access(work.id, at(1)).unwrap();
    store.enable_ssh_access(home.id, at(2)).unwrap();

    store.delete_instance(work.id, false).unwrap();
    assert!(!store.is_ssh_access_enabled(work.id).unwrap());
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.list_ssh_access().unwrap(),
        [SshAccessRecord {
            instance: home.id,
            created_at: at(2),
        }]
    );
}

#[test]
fn a_reset_turns_it_off_for_every_account() {
    let mut store = Store::open_in_memory().unwrap();
    let gone = account(&mut store, "Gone");
    let kept = account(&mut store, "Kept");
    store.enable_ssh_access(gone.id, at(1)).unwrap();
    store.enable_ssh_access(kept.id, at(2)).unwrap();

    store.erase(&[gone.id], &[]).unwrap();
    assert!(store.list_ssh_access().unwrap().is_empty());
    assert!(store.instance(kept.id).unwrap().is_some());
}

#[test]
fn restored_accounts_start_without_it_and_others_keep_theirs() {
    let mut store = Store::open_in_memory().unwrap();
    let restored = account(&mut store, "Restored");
    let untouched = account(&mut store, "Untouched");
    store.enable_ssh_access(restored.id, at(1)).unwrap();
    store.enable_ssh_access(untouched.id, at(2)).unwrap();
    let brand_new = Instance {
        id: InstanceId::generate(),
        slot: Slot::new(7).unwrap(),
        name: InstanceName::parse("Brand new").unwrap(),
        color: Color::Teal,
        ..restored.clone()
    };
    let records = RestoreRecords {
        proxies: Vec::new(),
        instances: vec![restored.clone(), brand_new.clone()],
        folders: Vec::new(),
        port_forwards: Vec::new(),
        next_slot: Slot::new(8).unwrap(),
        preferences: Preferences::default(),
        restored_at: at(10),
    };

    drop(store.stage_restore(&records).unwrap());
    assert!(
        store.is_ssh_access_enabled(restored.id).unwrap(),
        "an abandoned restore changes nothing"
    );

    store.stage_restore(&records).unwrap().commit().unwrap();
    assert!(!store.is_ssh_access_enabled(restored.id).unwrap());
    assert!(!store.is_ssh_access_enabled(brand_new.id).unwrap());
    assert!(store.is_ssh_access_enabled(untouched.id).unwrap());
}
