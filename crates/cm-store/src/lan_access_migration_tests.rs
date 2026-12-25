use cm_model::{Environment, InstanceId, InstanceName, Locale, Resources, Timezone};

use super::*;
use crate::NewInstanceRecord;

#[test]
fn accounts_from_before_lan_access_start_without_it() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..25]).unwrap();
    // Version 25 as the released app left it, with an account it created.
    let id = InstanceId::generate();
    conn.execute(
        "INSERT INTO instances (id, slot, name, color, proxy_id, timezone, locale, cpus, \
         memory_mib, disk_gib, share_sessions, sort_order, created_at, updated_at, \
         sync_host_sessions, hardware) \
         VALUES (?1, 1, 'Work', 'blue', NULL, 'UTC', 'C.UTF-8', 4, 4096, 32, 0, 0, 0, 0, 1, ?2)",
        rusqlite::params![
            id.to_string(),
            crate::hardware::encode(&crate::fixture_hardware())
        ],
    )
    .unwrap();
    drop(conn);

    let mut store = Store::open(&path).unwrap();
    assert!(backup_path(&path, MIGRATIONS.len()).exists());
    let mut instance = store.instance(id).unwrap().unwrap();
    assert!(!instance.lan_access);
    assert!(instance.sync_host_sessions, "other settings stay");

    instance.lan_access = true;
    store.update_instance(&instance).unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    assert!(store.instance(id).unwrap().unwrap().lan_access);
}

#[test]
fn the_column_only_takes_on_or_off() {
    let mut store = Store::open_in_memory().unwrap();
    let instance = store
        .create_instance(NewInstanceRecord {
            id: InstanceId::generate(),
            name: InstanceName::parse("Work").unwrap(),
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
            created_at: jiff::Timestamp::UNIX_EPOCH,
        })
        .unwrap();
    assert!(!instance.lan_access, "new accounts start without it");
    let refused = store.conn.execute(
        "UPDATE instances SET lan_access = 2 WHERE id = ?1",
        [instance.id.to_string()],
    );
    assert!(refused.is_err());
}
