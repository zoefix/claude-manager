use pretty_assertions::assert_eq;

use super::crew_board_migration_tests::{contents, rows_by, schema, user_version, version_after};
use super::pilot_names_migration_tests::insert_account;
use super::*;

const LOCATIONS: &str = include_str!("../migrations/0080_disk_locations.sql");
const CODEX: &str = include_str!("../migrations/0081_codex.sql");

/// 0.1.70 ended at 80, where the Linux disks are; which of Claude and Codex an account has comes
/// next.
#[test]
fn which_of_the_two_an_account_has_follows_0_1_70() {
    assert_eq!([LOCATIONS, CODEX].map(version_after), [80, 81]);
}

/// A database of 0.1.70 goes up to the latest version in one step, backed up first; each row it
/// had reads as before, every account has Claude alone, every card, goal, rest and usage warning
/// is Claude's, and it ends as a new one does.
#[test]
fn a_database_of_0_1_70_keeps_every_row_and_every_account_has_claude_alone() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(
        &mut conn,
        Some(&path),
        &MIGRATIONS[..version_after(LOCATIONS)],
    )
    .unwrap();
    assert_eq!(user_version(&conn), 80);
    let accounts = [
        insert_account(&conn, 1, "Work"),
        insert_account(&conn, 2, "Home"),
    ];
    conn.execute_batch(&format!(
        "INSERT INTO crew_projects (id, folders, created_at, updated_at) \
         VALUES ('g00001', '[]', 1, 1); \
         INSERT INTO crew_goals (id, project_id, title, folder, state, created_at, updated_at) \
         VALUES ('o00001', 'g00001', 'Ship', '/repo', 'idle', 1, 1); \
         INSERT INTO crew_members (id, project_id, name, avatar, instance_id, is_lead, position) \
         VALUES ('m00001', 'g00001', 'Pilot', \
         '{{\"kind\":\"icon\",\"icon\":\"lead\",\"color\":\"amber\"}}', '{0}', 1, 0); \
         INSERT INTO crew_worker_states (worker, state, until, problem, detail, since) VALUES \
         ('account:{0}', 'resting', 9000, NULL, 'You''ve hit your limit', 5), \
         ('account:{1}#desktop', 'unavailable', NULL, 'signed_out', NULL, 6), \
         ('agent:a0001~Gemini', 'resting', NULL, NULL, NULL, 7); \
         INSERT INTO crew_meta (key, value) VALUES \
         ('mark:quota-warned:account:{0}:weekly:90', '2027-01-15T10:00:00Z');",
        accounts[0], accounts[1]
    ))
    .unwrap();
    let before = contents(&conn);
    assert_eq!(before["instances"].1.len(), 2);
    assert!(!before.contains_key("codex_accounts"));
    drop(conn);

    let store = Store::open(&path).unwrap();
    assert_eq!(user_version(&store.conn), MIGRATIONS.len() as i64);
    for (table, (columns, rows)) in &before {
        assert_eq!(&rows_by(&store.conn, table, columns), rows, "{table}");
    }
    assert_eq!(
        store
            .list_instances()
            .unwrap()
            .iter()
            .map(|instance| (instance.id, instance.has_claude, instance.has_codex))
            .collect::<Vec<_>>(),
        accounts.map(|id| (id, true, false))
    );
    let project = store.crew_project("g00001").unwrap().unwrap();
    assert_eq!(
        (&project.members[0].worker, &*project.members[0].worker_name),
        (&crate::TeamWorkerRecord::Account(accounts[0]), "Work")
    );
    let said = |sql: &str| -> String { store.conn.query_row(sql, [], |row| row.get(0)).unwrap() };
    assert_eq!(said("SELECT provider FROM crew_members"), "claude");
    assert_eq!(said("SELECT lead_provider FROM crew_goals"), "claude");
    assert!(store.codex_accounts().unwrap().is_empty());
    let mut workers: Vec<String> = store
        .crew_worker_states()
        .unwrap()
        .into_iter()
        .map(|state| state.worker)
        .collect();
    workers.sort_unstable();
    let mut expected = vec![
        format!("account:{}", accounts[0]),
        format!("account:{}#desktop", accounts[1]),
        "agent:a0001~Gemini".to_owned(),
    ];
    expected.sort_unstable();
    assert_eq!(workers, expected);
    let warned = format!("quota-warned:account:{}:weekly:90", accounts[0]);
    assert_eq!(
        store.crew_mark(&warned).unwrap().as_deref(),
        Some("2027-01-15T10:00:00Z")
    );

    let fresh = Store::open_in_memory().unwrap();
    assert_eq!(schema(&store.conn), schema(&fresh.conn));
    let backup = Connection::open(backup_path(&path, MIGRATIONS.len())).unwrap();
    assert_eq!(user_version(&backup), 80);
    assert_eq!(contents(&backup), before);
}

#[test]
fn an_account_has_at_least_one_of_the_two() {
    let store = Store::open_in_memory().unwrap();
    let id = insert_account(&store.conn, 1, "Work").to_string();
    let set = |claude: i64, codex: i64| {
        store.conn.execute(
            "UPDATE instances SET has_claude = ?2, has_codex = ?3 WHERE id = ?1",
            rusqlite::params![id, claude, codex],
        )
    };
    for (claude, codex) in [(1, 1), (0, 1), (1, 0)] {
        assert_eq!(set(claude, codex).unwrap(), 1, "{claude}, {codex}");
    }
    for (claude, codex) in [(0, 0), (2, 0), (0, 2), (1, 2)] {
        assert!(set(claude, codex).is_err(), "{claude}, {codex}");
    }
    let without = |columns: &str, values: &str| {
        store.conn.execute(
            &format!(
                "INSERT INTO instances (id, slot, name, color, timezone, locale, cpus, \
                 memory_mib, disk_gib, share_sessions, sort_order, created_at, updated_at, \
                 sync_host_sessions, hardware, lan_access, claude_options{columns}) \
                 SELECT 'other', 9, 'Other', color, timezone, locale, cpus, memory_mib, disk_gib, \
                 share_sessions, 9, 0, 0, sync_host_sessions, hardware, lan_access, \
                 claude_options{values} FROM instances WHERE slot = 1"
            ),
            [],
        )
    };
    assert!(without(", has_claude", ", 0").is_err());
    assert_eq!(without(", has_claude, has_codex", ", 0, 1").unwrap(), 1);
}
