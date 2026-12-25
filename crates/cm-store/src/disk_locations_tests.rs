use cm_model::{Environment, Instance, InstanceName, Locale, Preferences, Resources, Timezone};
use pretty_assertions::assert_eq;
use uuid::Uuid;

use super::*;
use crate::{DiskMoveRecord, DiskMoveStep, NewInstanceRecord, RestoreRecords};

pub(crate) fn location(store: &mut Store, path: &str) -> DiskLocationRecord {
    let location = DiskLocationRecord {
        id: DiskLocationId::generate(),
        path: path.to_owned(),
        created_at: Timestamp::UNIX_EPOCH,
    };
    store.add_disk_location(&location).unwrap();
    location
}

fn record(name: &str, disk_location: Option<DiskLocationId>) -> NewInstanceRecord {
    NewInstanceRecord {
        id: InstanceId::generate(),
        name: InstanceName::parse(name).unwrap(),
        color: None,
        proxy_id: None,
        environment: Environment {
            timezone: Timezone::utc(),
            locale: Locale::parse("en_US.UTF-8").unwrap(),
        },
        resources: Resources::DEFAULT,
        hardware: crate::fixture_hardware(),
        share_sessions: false,
        sync_host_sessions: false,
        claude_version: None,
        disk_location,
        has_claude: true,
        has_codex: false,
        created_at: Timestamp::UNIX_EPOCH,
    }
}

pub(crate) fn account(
    store: &mut Store,
    name: &str,
    disk_location: Option<DiskLocationId>,
) -> Instance {
    store.create_instance(record(name, disk_location)).unwrap()
}

fn location_of_account(store: &Store, id: InstanceId) -> Option<DiskLocationId> {
    store.instance(id).unwrap().unwrap().disk_location
}

fn restore(instances: Vec<Instance>, next_slot: Slot) -> RestoreRecords {
    RestoreRecords {
        proxies: Vec::new(),
        instances,
        folders: Vec::new(),
        port_forwards: Vec::new(),
        next_slot,
        preferences: Preferences::default(),
        restored_at: Timestamp::UNIX_EPOCH,
    }
}

#[test]
fn a_location_is_recorded_once_and_follows_its_new_path() {
    let mut store = Store::open_in_memory().unwrap();
    assert!(store.disk_locations().unwrap().is_empty());
    let first = location(&mut store, "/Volumes/One/Claude Manager Linux");
    let second = location(&mut store, "/Volumes/Two/Claude Manager Linux");
    assert_eq!(
        store.disk_locations().unwrap(),
        [first.clone(), second.clone()]
    );

    let same_id = DiskLocationRecord {
        path: "/Volumes/Three/Claude Manager Linux".into(),
        ..first.clone()
    };
    let same_path = DiskLocationRecord {
        id: DiskLocationId::generate(),
        ..first.clone()
    };
    for taken in [&same_id, &same_path] {
        assert!(matches!(
            store.add_disk_location(taken),
            Err(StoreError::DiskLocationTaken(_))
        ));
    }
    assert!(matches!(
        store.relocate_disk_location(second.id, &first.path),
        Err(StoreError::DiskLocationTaken(path)) if path == first.path
    ));
    assert!(matches!(
        store.relocate_disk_location(DiskLocationId::generate(), &same_id.path),
        Err(StoreError::NotFound { .. })
    ));
    assert_eq!(
        store.disk_locations().unwrap(),
        [first.clone(), second.clone()]
    );

    let account = account(&mut store, "Work", Some(first.id));
    store.relocate_disk_location(first.id, &first.path).unwrap();
    store
        .relocate_disk_location(first.id, &same_id.path)
        .unwrap();
    assert_eq!(store.disk_locations().unwrap(), [same_id, second]);
    assert_eq!(location_of_account(&store, account.id), Some(first.id));
}

#[test]
fn a_location_in_use_is_not_removed() {
    let mut store = Store::open_in_memory().unwrap();
    let here = location(&mut store, "/Volumes/One/Claude Manager Linux");
    let there = location(&mut store, "/Volumes/Two/Claude Manager Linux");
    let account = account(&mut store, "Work", Some(here.id));
    let slots_using = |store: &mut Store, id| match store.remove_disk_location(id) {
        Err(StoreError::DiskLocationInUse { users }) => users,
        other => panic!("the location is in use: {other:?}"),
    };
    assert_eq!(slots_using(&mut store, here.id), [account.slot]);

    let move_id = Uuid::from_u128(1);
    store
        .begin_disk_move(&DiskMoveRecord {
            instance: account.id,
            move_id,
            from: Some(here.id),
            to: Some(there.id),
            step: DiskMoveStep::Switching,
            started_at: Timestamp::UNIX_EPOCH,
            total_bytes: None,
            error: None,
        })
        .unwrap();
    assert_eq!(slots_using(&mut store, there.id), [account.slot]);
    store.switch_disk(account.id, move_id).unwrap();
    assert_eq!(slots_using(&mut store, here.id), [account.slot]);
    store.end_disk_move(account.id, move_id).unwrap();

    let mut preferences = store.load_preferences().unwrap();
    preferences.new_account_disk_location = Some(here.id);
    store.save_preferences(&preferences).unwrap();
    assert_eq!(slots_using(&mut store, here.id), []);
    preferences.new_account_disk_location = None;
    store.save_preferences(&preferences).unwrap();
    store.remove_disk_location(here.id).unwrap();
    assert!(matches!(
        store.remove_disk_location(here.id),
        Err(StoreError::NotFound { .. })
    ));
    assert_eq!(store.disk_locations().unwrap(), [there]);
}

#[test]
fn an_account_is_created_only_at_a_recorded_location() {
    let mut store = Store::open_in_memory().unwrap();
    let elsewhere = Some(DiskLocationId::generate());
    assert!(store.create_instance(record("Work", elsewhere)).is_err());
    assert!(store.list_instances().unwrap().is_empty());

    let here = location(&mut store, "/Volumes/One/Claude Manager Linux");
    let created = account(&mut store, "Work", Some(here.id));
    assert_eq!(created.disk_location, Some(here.id));
    assert_eq!(store.instance(created.id).unwrap().unwrap(), created);
}

#[test]
fn neither_saving_nor_restoring_an_account_moves_its_disk() {
    let mut store = Store::open_in_memory().unwrap();
    let here = location(&mut store, "/Volumes/One/Claude Manager Linux");
    let there = location(&mut store, "/Volumes/Two/Claude Manager Linux");
    let placed = account(&mut store, "Work", Some(here.id));
    let default = account(&mut store, "Home", None);

    let elsewhere = [
        Instance {
            disk_location: None,
            ..placed.clone()
        },
        Instance {
            disk_location: Some(there.id),
            ..default.clone()
        },
    ];
    for changed in &elsewhere {
        store.update_instance(changed).unwrap();
    }
    assert_eq!(
        store.list_instances().unwrap(),
        [placed.clone(), default.clone()]
    );

    let next_slot = store.next_slot().unwrap();
    let added = Instance {
        id: InstanceId::generate(),
        name: InstanceName::parse("Added").unwrap(),
        slot: next_slot,
        disk_location: Some(there.id),
        ..placed.clone()
    };
    let records = restore(
        elsewhere.into_iter().chain([added.clone()]).collect(),
        next_slot.next().unwrap(),
    );
    store.stage_restore(&records).unwrap().commit().unwrap();
    assert_eq!(location_of_account(&store, placed.id), Some(here.id));
    assert_eq!(location_of_account(&store, default.id), None);
    assert_eq!(location_of_account(&store, added.id), Some(there.id));
}

#[test]
fn erasing_everything_keeps_only_the_locations_of_the_accounts_left() {
    let mut store = Store::open_in_memory().unwrap();
    let used = location(&mut store, "/Volumes/One/Claude Manager Linux");
    let emptied = location(&mut store, "/Volumes/Two/Claude Manager Linux");
    let erased = account(&mut store, "Work", Some(emptied.id));
    let left = account(&mut store, "Home", Some(used.id));
    let mut preferences = store.load_preferences().unwrap();
    preferences.new_account_disk_location = Some(emptied.id);
    store.save_preferences(&preferences).unwrap();

    let outcome = store.erase(&[erased.id], &["shortcuts"]).unwrap();
    assert_eq!(outcome.instances, [erased.id]);
    assert_eq!(outcome.disk_locations, [emptied]);
    assert_eq!(store.disk_locations().unwrap(), std::slice::from_ref(&used));
    assert_eq!(location_of_account(&store, left.id), Some(used.id));
    assert_eq!(
        store.load_preferences().unwrap().new_account_disk_location,
        None
    );
}
