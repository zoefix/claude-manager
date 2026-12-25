use cm_model::{Environment, InstanceId, InstanceName, Locale, Resources, Slot, Timezone};
use jiff::Timestamp;

use super::task_limit_migration_tests::has_column;
use super::*;
use crate::{NewInstanceRecord, RestoreRecords};

const VERSION: &str = "0123456789abcdef";
/// The schema before `0037_instance_avatar.sql`, which runs 36th (`docs/data-model.md`).
const BEFORE: usize = 35;

fn create(store: &mut Store, name: &str) -> cm_model::Instance {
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
            hardware: crate::fixture_hardware(),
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
fn accounts_from_before_pictures_start_without_one() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..BEFORE]).unwrap();
    assert!(
        !has_column(&conn, "avatar"),
        "the migration is the next one"
    );
    assert!(has_column(&conn, "task_limit"));
    let id = InstanceId::generate();
    conn.execute(
        "INSERT INTO instances (id, slot, name, color, proxy_id, timezone, locale, cpus, \
         memory_mib, disk_gib, share_sessions, sort_order, created_at, updated_at, \
         sync_host_sessions, hardware, lan_access, claude_options) \
         VALUES (?1, 1, 'Work', 'blue', NULL, 'UTC', 'C.UTF-8', 4, 4096, 32, 0, 0, 0, 0, 1, ?2, 0, \
         '[\"chrome\"]')",
        rusqlite::params![
            id.to_string(),
            crate::hardware::encode(&crate::fixture_hardware())
        ],
    )
    .unwrap();
    drop(conn);

    let mut store = Store::open(&path).unwrap();
    assert!(backup_path(&path, MIGRATIONS.len()).exists());
    let instance = store.instance(id).unwrap().unwrap();
    assert_eq!(instance.avatar, None);
    assert_eq!(
        instance.claude_options,
        ["chrome", "fullscreen"],
        "other settings stay"
    );
    store.set_instance_avatar(id, Some(VERSION)).unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.instance(id).unwrap().unwrap().avatar.as_deref(),
        Some(VERSION)
    );
}

#[test]
fn only_its_own_setter_changes_the_version() {
    let mut store = Store::open_in_memory().unwrap();
    let instance = create(&mut store, "Work");
    assert_eq!(instance.avatar, None, "new accounts start without one");
    store
        .set_instance_avatar(instance.id, Some(VERSION))
        .unwrap();

    // Saving settings from a copy that predates the picture keeps it.
    let mut stale = instance.clone();
    stale.name = InstanceName::parse("Renamed").unwrap();
    store.update_instance(&stale).unwrap();
    let saved = store.instance(instance.id).unwrap().unwrap();
    assert_eq!(saved.name.as_str(), "Renamed");
    assert_eq!(saved.avatar.as_deref(), Some(VERSION));

    // So does restoring the account's settings; a new account is written with its own.
    let added = cm_model::Instance {
        id: InstanceId::generate(),
        name: InstanceName::parse("Added").unwrap(),
        slot: Slot::new(7).unwrap(),
        avatar: Some("fedcba9876543210".into()),
        ..saved.clone()
    };
    let restored = cm_model::Instance {
        avatar: None,
        ..saved.clone()
    };
    store
        .stage_restore(&RestoreRecords {
            proxies: Vec::new(),
            instances: vec![restored, added.clone()],
            folders: Vec::new(),
            port_forwards: Vec::new(),
            next_slot: Slot::new(8).unwrap(),
            preferences: store.load_preferences().unwrap(),
            restored_at: Timestamp::UNIX_EPOCH,
        })
        .unwrap()
        .commit()
        .unwrap();
    assert_eq!(
        store
            .instance(instance.id)
            .unwrap()
            .unwrap()
            .avatar
            .as_deref(),
        Some(VERSION)
    );
    assert_eq!(
        store.instance(added.id).unwrap().unwrap().avatar.as_deref(),
        Some("fedcba9876543210")
    );

    store.set_instance_avatar(instance.id, None).unwrap();
    assert_eq!(store.instance(instance.id).unwrap().unwrap().avatar, None);
    assert!(matches!(
        store.set_instance_avatar(InstanceId::generate(), Some(VERSION)),
        Err(StoreError::NotFound { .. })
    ));
}

#[test]
fn the_column_only_takes_a_short_lowercase_hash() {
    let mut store = Store::open_in_memory().unwrap();
    let instance = create(&mut store, "Work");
    for refused in [
        "",
        "0123456789ABCDEF",
        "0123456789abcde",
        "0123456789abcdef0",
        "0123456789abcdeg",
        "../../etc/passwd",
    ] {
        assert!(
            store
                .set_instance_avatar(instance.id, Some(refused))
                .is_err(),
            "{refused:?}"
        );
    }
    assert_eq!(store.instance(instance.id).unwrap().unwrap().avatar, None);
}
