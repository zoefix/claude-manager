#![allow(clippy::unwrap_used)]

use cm_model::{
    Environment, InstanceId, InstanceName, Locale, Preferences, ProxyLocationOverride, Resources,
    Slot, Timezone,
};
use cm_store::{NewInstanceRecord, RestoreRecords, Store, backup_path};
use jiff::Timestamp;
use rusqlite::Connection;

/// The version a database reaches when it opens: one per migration file.
fn latest_version() -> usize {
    std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/migrations"))
        .unwrap()
        .filter(|entry| {
            entry
                .as_ref()
                .unwrap()
                .path()
                .extension()
                .is_some_and(|extension| extension == "sql")
        })
        .count()
}

const MIGRATIONS_BEFORE_ANDROID_REMOVAL: [&str; 10] = [
    include_str!("../migrations/0001_init.sql"),
    include_str!("../migrations/0002_folder_writer.sql"),
    include_str!("../migrations/0003_android_phone_number.sql"),
    include_str!("../migrations/0004_android_location.sql"),
    include_str!("../migrations/0005_android_environment.sql"),
    include_str!("../migrations/0006_mcp.sql"),
    include_str!("../migrations/0007_vm_mcp.sql"),
    include_str!("../migrations/0008_host_project_sessions.sql"),
    include_str!("../migrations/0009_port_forwards.sql"),
    include_str!("../migrations/0010_browser_identities.sql"),
];

fn record(name: &str) -> NewInstanceRecord {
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
        hardware: cm_model::HardwareProfile::generate(
            cm_model::HardwareArch::host(),
            [0x22; 32],
            &[],
        )
        .expect("the catalog builds a profile"),
        share_sessions: false,
        sync_host_sessions: false,
        claude_version: None,
        disk_location: None,
        has_claude: true,
        has_codex: false,
        created_at: Timestamp::UNIX_EPOCH,
    }
}

fn correction() -> ProxyLocationOverride {
    serde_json::from_value(serde_json::json!({
        "exitIp": "198.51.100.138", "country": "United States", "countryCode": "US",
        "region": "Illinois", "city": "Chicago", "timezone": "America/Chicago"
    }))
    .unwrap()
}

fn columns(connection: &Connection, table: &str) -> Vec<String> {
    let mut statement = connection
        .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
        .unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn has_table(connection: &Connection, table: &str) -> bool {
    connection
        .query_row(
            "SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [table],
            |row| row.get(0),
        )
        .unwrap()
}

#[test]
fn environment_and_ip_correction_survive_reopen_and_clear_independently() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut store = Store::open(&path).unwrap();
    let mut instance = store.create_instance(record("Settings")).unwrap();
    assert!(instance.proxy_location_override.is_none());
    instance.environment.timezone = Timezone::parse("America/Chicago").unwrap();
    instance.environment.locale = Locale::parse("en_US.UTF-8").unwrap();
    instance.proxy_location_override = Some(correction());
    store.update_instance(&instance).unwrap();
    drop(store);

    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.instance(instance.id).unwrap(), Some(instance.clone()));
    let original = instance.clone();
    instance.proxy_location_override = None;
    store.update_instance(&instance).unwrap();
    let saved = store.instance(instance.id).unwrap().unwrap();
    assert_eq!(saved, instance);
    assert_eq!(saved.environment, original.environment);
    assert_eq!(saved.resources, original.resources);
}

#[test]
fn restored_settings_round_trip_both_insert_and_replace_and_rollback_atomically() {
    let mut original = Store::open_in_memory().unwrap();
    let mut instance = original.create_instance(record("Backup")).unwrap();
    instance.environment.timezone = Timezone::parse("America/Chicago").unwrap();
    instance.proxy_location_override = Some(correction());
    let encoded = serde_json::to_vec(&instance).unwrap();
    let restored = serde_json::from_slice(&encoded).unwrap();
    let mut records = RestoreRecords {
        proxies: Vec::new(),
        instances: vec![restored],
        folders: Vec::new(),
        port_forwards: Vec::new(),
        next_slot: Slot::new(2).unwrap(),
        preferences: Preferences::default(),
        restored_at: Timestamp::UNIX_EPOCH,
    };
    let mut destination = Store::open_in_memory().unwrap();
    destination
        .stage_restore(&records)
        .unwrap()
        .commit()
        .unwrap();
    assert_eq!(
        destination.instance(instance.id).unwrap(),
        Some(instance.clone())
    );
    records.instances[0].proxy_location_override = None;
    drop(destination.stage_restore(&records).unwrap());
    assert_eq!(destination.instance(instance.id).unwrap(), Some(instance));
    destination
        .stage_restore(&records)
        .unwrap()
        .commit()
        .unwrap();
    assert_eq!(
        destination.instance(records.instances[0].id).unwrap(),
        Some(records.instances[0].clone())
    );
}

#[test]
fn version_four_upgrade_keeps_the_settings_and_backs_up_first() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let connection = Connection::open(&path).unwrap();
    for migration in &MIGRATIONS_BEFORE_ANDROID_REMOVAL[..4] {
        connection.execute_batch(migration).unwrap();
    }
    connection.pragma_update(None, "user_version", 4).unwrap();
    let id = InstanceId::generate();
    connection.execute(
        "INSERT INTO instances (id, slot, name, color, timezone, locale, cpus, memory_mib, disk_gib, android_enabled, share_sessions, sort_order, created_at, updated_at, android_phone_number, android_location) VALUES (?1,1,'Existing','blue','Asia/Taipei','zh_TW.UTF-8',4,4096,32,1,0,0,0,0,'+14155550123',?2)",
        rusqlite::params![id.to_string(), r#"{"latitude":44.66,"longitude":-111.1,"label":"Saved GPS"}"#],
    ).unwrap();
    drop(connection);
    let store = Store::open(&path).unwrap();
    let existing = store.instance(id).unwrap().unwrap();
    assert_eq!(existing.environment.timezone.as_str(), "Asia/Taipei");
    assert_eq!(existing.environment.locale.as_str(), "zh_TW.UTF-8");
    assert!(existing.proxy_location_override.is_none());
    let copy = Connection::open(backup_path(&path, latest_version())).unwrap();
    assert_eq!(
        copy.query_row("PRAGMA user_version", [], |row| row.get::<_, u32>(0))
            .unwrap(),
        4
    );
    assert!(
        copy.prepare("SELECT proxy_location_override FROM instances")
            .is_err()
    );
    assert_eq!(
        copy.query_row("SELECT android_phone_number FROM instances", [], |row| {
            row.get::<_, String>(0)
        })
        .unwrap(),
        "+14155550123"
    );
}

#[test]
fn version_ten_database_with_android_data_upgrades_and_drops_it() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let connection = Connection::open(&path).unwrap();
    for migration in MIGRATIONS_BEFORE_ANDROID_REMOVAL {
        connection.execute_batch(migration).unwrap();
    }
    connection.pragma_update(None, "user_version", 10).unwrap();
    let id = InstanceId::generate();
    connection
        .execute(
            "INSERT INTO instances (id, slot, name, color, timezone, locale, cpus, memory_mib, \
             disk_gib, android_enabled, share_sessions, sort_order, created_at, updated_at, \
             android_phone_number, android_location, android_model, android_device_name, \
             proxy_location_override, sync_host_sessions) VALUES (?1, 1, 'Phone user', 'blue', \
             'America/Chicago', 'en_US.UTF-8', 4, 4096, 32, 1, 1, 0, 5, 6, '+13125550123', ?2, \
             'Pixel 9 Pro', 'Chicago phone', ?3, 1)",
            rusqlite::params![
                id.to_string(),
                r#"{"latitude":41.88,"longitude":-87.63,"label":"Chicago"}"#,
                serde_json::to_string(&correction()).unwrap(),
            ],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO browser_identities VALUES (?1, randomblob(32), 1)",
            [id.to_string()],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO license_acceptances VALUES ('android-sdk-license', ?1, 7)",
            ["0".repeat(64)],
        )
        .unwrap();
    let seed: Vec<u8> = connection
        .query_row("SELECT seed FROM browser_identities", [], |row| row.get(0))
        .unwrap();
    drop(connection);

    let mut store = Store::open(&path).unwrap();
    let existing = store.instance(id).unwrap().unwrap();
    assert_eq!(existing.name.as_str(), "Phone user");
    assert_eq!(existing.environment.timezone.as_str(), "America/Chicago");
    assert_eq!(existing.proxy_location_override, Some(correction()));
    assert!(existing.share_sessions);
    assert!(existing.sync_host_sessions);
    assert!(!existing.lan_access);
    let mut renamed = existing.clone();
    renamed.name = InstanceName::parse("Renamed").unwrap();
    store.update_instance(&renamed).unwrap();
    drop(store);

    let upgraded = Connection::open(&path).unwrap();
    assert_eq!(
        upgraded
            .query_row("PRAGMA user_version", [], |row| row.get::<_, u32>(0))
            .unwrap(),
        u32::try_from(latest_version()).unwrap()
    );
    assert!(
        !columns(&upgraded, "instances")
            .iter()
            .any(|column| column.starts_with("android_"))
    );
    assert!(!has_table(&upgraded, "license_acceptances"));
    let kept_seed: Vec<u8> = upgraded
        .query_row("SELECT seed FROM browser_identities", [], |row| row.get(0))
        .unwrap();
    assert_eq!(kept_seed, seed);

    let copy = Connection::open(backup_path(&path, latest_version())).unwrap();
    assert!(has_table(&copy, "license_acceptances"));
    assert_eq!(
        copy.query_row("SELECT android_model FROM instances", [], |row| {
            row.get::<_, String>(0)
        })
        .unwrap(),
        "Pixel 9 Pro"
    );
}
