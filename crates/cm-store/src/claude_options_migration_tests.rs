use cm_model::{Environment, InstanceId, InstanceName, Locale, Resources, Timezone};

use super::*;
use crate::NewInstanceRecord;

fn create(store: &mut Store) -> cm_model::Instance {
    store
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
        .unwrap()
}

#[test]
fn accounts_from_before_launch_options_start_with_none() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..31]).unwrap();
    // Version 31 as the released app left it, with an account it created.
    let id = InstanceId::generate();
    conn.execute(
        "INSERT INTO instances (id, slot, name, color, proxy_id, timezone, locale, cpus, \
         memory_mib, disk_gib, share_sessions, sort_order, created_at, updated_at, \
         sync_host_sessions, hardware, lan_access) \
         VALUES (?1, 1, 'Work', 'blue', NULL, 'UTC', 'C.UTF-8', 4, 4096, 32, 0, 0, 0, 0, 1, ?2, 1)",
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
    assert_eq!(
        instance.claude_options,
        ["fullscreen"],
        "none of their own, then the fullscreen interface every account has"
    );
    assert!(
        instance.lan_access && instance.sync_host_sessions,
        "other settings stay"
    );

    instance.claude_options = vec!["chrome".into()];
    store.update_instance(&instance).unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.instance(id).unwrap().unwrap().claude_options,
        ["chrome"]
    );
}

#[test]
fn options_are_kept_tidy_including_ids_from_a_newer_version() {
    let mut store = Store::open_in_memory().unwrap();
    let mut instance = create(&mut store);
    assert_eq!(
        instance.claude_options,
        cm_model::NEW_ACCOUNT_LAUNCH_OPTIONS,
        "new accounts start with the fullscreen interface"
    );
    instance.claude_options = ["skip-permissions", "chrome", "Not An Id", "chrome", "later"]
        .map(String::from)
        .to_vec();
    store.update_instance(&instance).unwrap();
    assert_eq!(
        store.instance(instance.id).unwrap().unwrap().claude_options,
        ["chrome", "later", "skip-permissions"]
    );
}

#[test]
fn the_column_only_takes_a_json_array_and_skips_entries_that_are_not_ids() {
    let mut store = Store::open_in_memory().unwrap();
    let instance = create(&mut store);
    for refused in ["chrome", "{\"chrome\":true}", "[", ""] {
        let result = store.conn.execute(
            "UPDATE instances SET claude_options = ?2 WHERE id = ?1",
            [instance.id.to_string(), refused.to_owned()],
        );
        assert!(result.is_err(), "{refused:?}");
    }
    store
        .conn
        .execute(
            "UPDATE instances SET claude_options = '[\"chrome\", 7, null, \"--x\"]' WHERE id = ?1",
            [instance.id.to_string()],
        )
        .unwrap();
    assert_eq!(
        store.instance(instance.id).unwrap().unwrap().claude_options,
        ["chrome"]
    );
}
