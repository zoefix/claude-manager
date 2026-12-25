use cm_model::{InstanceId, MAX_TASK_LIMIT};

use super::*;

/// The schema before `0036_task_limit.sql`, which runs 35th (`docs/data-model.md`).
const BEFORE: usize = 34;
/// The schema before `0039_task_limit_range.sql`, which runs 38th, with limits up to 20.
const BEFORE_RANGE: usize = 37;

#[test]
fn accounts_from_before_the_task_limit_are_automatic() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..BEFORE]).unwrap();
    assert!(
        !has_column(&conn, "task_limit"),
        "the migration is the next one"
    );
    assert!(has_column(&conn, "claude_options"));
    let id = InstanceId::generate();
    conn.execute(
        "INSERT INTO instances (id, slot, name, color, proxy_id, timezone, locale, cpus, \
         memory_mib, disk_gib, share_sessions, sort_order, created_at, updated_at, \
         sync_host_sessions, hardware, lan_access, claude_options) \
         VALUES (?1, 1, 'Work', 'blue', NULL, 'UTC', 'C.UTF-8', 4, 4096, 32, 0, 0, 0, 0, 1, ?2, \
         1, '[\"chrome\"]')",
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
    assert_eq!(instance.task_limit, None);
    assert!(instance.lan_access, "other settings stay");
    assert_eq!(instance.claude_options, ["chrome", "fullscreen"]);

    instance.task_limit = Some(3);
    store.update_instance(&instance).unwrap();
    drop(store);
    let mut store = Store::open(&path).unwrap();
    let mut instance = store.instance(id).unwrap().unwrap();
    assert_eq!(instance.task_limit, Some(3));

    instance.task_limit = None;
    store.update_instance(&instance).unwrap();
    assert_eq!(store.instance(id).unwrap().unwrap().task_limit, None);
}

#[test]
fn limits_out_of_range_are_kept_out() {
    let mut store = Store::open_in_memory().unwrap();
    let id = InstanceId::generate();
    store
        .create_instance(crate::NewInstanceRecord {
            id,
            name: cm_model::InstanceName::parse("Work").unwrap(),
            color: None,
            proxy_id: None,
            environment: cm_model::Environment {
                timezone: cm_model::Timezone::utc(),
                locale: cm_model::Locale::parse("en_US.UTF-8").unwrap(),
            },
            resources: cm_model::Resources::DEFAULT,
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
    let mut instance = store.instance(id).unwrap().unwrap();
    assert_eq!(instance.task_limit, None, "new accounts are automatic");
    for (wanted, kept) in [
        (Some(MAX_TASK_LIMIT), Some(MAX_TASK_LIMIT)),
        (Some(1), Some(1)),
        (Some(384), Some(384)),
        (Some(MAX_TASK_LIMIT + 1), None),
        (Some(0), None),
    ] {
        instance.task_limit = wanted;
        store.update_instance(&instance).unwrap();
        assert_eq!(
            store.instance(id).unwrap().unwrap().task_limit,
            kept,
            "{wanted:?}"
        );
    }
    let refused = store.conn.execute(
        "UPDATE instances SET task_limit = 1025 WHERE id = ?1",
        [id.to_string()],
    );
    assert!(refused.is_err(), "the schema refuses it too");
}

#[test]
fn limits_set_before_the_wider_range_stay() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..BEFORE_RANGE]).unwrap();
    let (limited, automatic) = (InstanceId::generate(), InstanceId::generate());
    for (slot, id, limit) in [(1, limited, Some(7)), (2, automatic, None)] {
        conn.execute(
            "INSERT INTO instances (id, slot, name, color, proxy_id, timezone, locale, cpus, \
             memory_mib, disk_gib, share_sessions, sort_order, created_at, updated_at, \
             sync_host_sessions, hardware, lan_access, claude_options, task_limit) \
             VALUES (?1, ?2, ?3, 'blue', NULL, 'UTC', 'C.UTF-8', 4, 4096, 32, 0, 0, 0, 0, 1, ?4, \
             1, '[]', ?5)",
            rusqlite::params![
                id.to_string(),
                slot,
                format!("Account {slot}"),
                crate::hardware::encode(&crate::fixture_hardware()),
                limit
            ],
        )
        .unwrap();
    }
    assert!(
        conn.execute(
            "UPDATE instances SET task_limit = 21 WHERE id = ?1",
            [limited.to_string()],
        )
        .is_err(),
        "20 was the most before"
    );
    drop(conn);

    let mut store = Store::open(&path).unwrap();
    assert_eq!(
        store.instance(limited).unwrap().unwrap().task_limit,
        Some(7)
    );
    assert_eq!(store.instance(automatic).unwrap().unwrap().task_limit, None);
    let mut instance = store.instance(automatic).unwrap().unwrap();
    instance.task_limit = Some(MAX_TASK_LIMIT);
    store.update_instance(&instance).unwrap();
    assert_eq!(
        store.instance(automatic).unwrap().unwrap().task_limit,
        Some(MAX_TASK_LIMIT)
    );
}

pub(crate) fn has_column(conn: &Connection, name: &str) -> bool {
    conn.prepare("SELECT 1 FROM pragma_table_info('instances') WHERE name = ?1")
        .unwrap()
        .exists([name])
        .unwrap()
}
