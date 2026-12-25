use cm_model::{ClaudeVersion, Environment, InstanceId, InstanceName, Locale, Resources, Timezone};

use super::*;
use crate::NewInstanceRecord;

fn version(text: &str) -> ClaudeVersion {
    ClaudeVersion::parse(text).unwrap()
}

fn record(claude_version: Option<ClaudeVersion>) -> NewInstanceRecord {
    NewInstanceRecord {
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
        claude_version,
        disk_location: None,
        has_claude: true,
        has_codex: false,
        created_at: jiff::Timestamp::UNIX_EPOCH,
    }
}

#[test]
fn accounts_from_before_the_version_choice_follow_the_latest() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    // The schema before `0056_claude_version.sql`, the last migration.
    migrate(&mut conn, Some(&path), &MIGRATIONS[..MIGRATIONS.len() - 1]).unwrap();
    let id = InstanceId::generate();
    conn.execute(
        "INSERT INTO instances (id, slot, name, color, proxy_id, timezone, locale, cpus, \
         memory_mib, disk_gib, share_sessions, sort_order, created_at, updated_at, \
         sync_host_sessions, hardware, lan_access, claude_options, build_place) \
         VALUES (?1, 1, 'Work', 'blue', NULL, 'UTC', 'C.UTF-8', 4, 4096, 32, 0, 0, 0, 0, 1, ?2, \
         1, '[\"chrome\"]', 'linux')",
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
    assert_eq!(instance.claude_version, None);
    assert!(instance.lan_access, "other settings stay");
    assert_eq!(instance.build_place, cm_model::BuildPlace::Linux);

    instance.claude_version = Some(version("2.1.325"));
    store.update_instance(&instance).unwrap();
    drop(store);
    let mut store = Store::open(&path).unwrap();
    let mut instance = store.instance(id).unwrap().unwrap();
    assert_eq!(instance.claude_version, Some(version("2.1.325")));

    instance.claude_version = None;
    store.update_instance(&instance).unwrap();
    assert_eq!(store.instance(id).unwrap().unwrap().claude_version, None);
}

#[test]
fn a_new_account_keeps_the_version_it_was_created_with() {
    let mut store = Store::open_in_memory().unwrap();
    let pinned = store
        .create_instance(record(Some(version("2.1.330"))))
        .unwrap();
    assert_eq!(
        store.instance(pinned.id).unwrap().unwrap().claude_version,
        Some(version("2.1.330"))
    );
    let mut second = record(None);
    second.name = InstanceName::parse("Home").unwrap();
    let latest = store.create_instance(second).unwrap();
    assert_eq!(
        store.instance(latest.id).unwrap().unwrap().claude_version,
        None
    );
}

#[test]
fn the_column_takes_only_version_numbers() {
    let mut store = Store::open_in_memory().unwrap();
    let id = store.create_instance(record(None)).unwrap().id;
    for refused in [
        "latest",
        "2.1.325; DROP TABLE instances",
        "2.1",
        "",
        "2.1.325-beta",
    ] {
        let result = store.conn.execute(
            "UPDATE instances SET claude_version = ?2 WHERE id = ?1",
            rusqlite::params![id.to_string(), refused],
        );
        assert!(result.is_err(), "{refused:?}");
    }
    // Chosen when the minimum was lower: it stays, and saving the account keeps it.
    store
        .conn
        .execute(
            "UPDATE instances SET claude_version = '2.1.300' WHERE id = ?1",
            [id.to_string()],
        )
        .unwrap();
    let mut instance = store.instance(id).unwrap().unwrap();
    let older = ClaudeVersion::read("2.1.300").unwrap();
    assert_eq!(instance.claude_version, Some(older));
    instance.name = InstanceName::parse("Renamed").unwrap();
    store.update_instance(&instance).unwrap();
    assert_eq!(
        store.instance(id).unwrap().unwrap().claude_version,
        Some(older)
    );
}
