use pretty_assertions::assert_eq;

use super::*;

/// Every migration up to `0070_crew_pilot_names.sql`; `0071_crew_approval_rules.sql` comes
/// after it, whatever else does.
fn through_pilot_names() -> usize {
    let pilot_names = M::up(include_str!("../migrations/0070_crew_pilot_names.sql"));
    MIGRATIONS
        .iter()
        .position(|migration| *migration == pilot_names)
        .expect("0070 is a migration")
        + 1
}

fn count(store: &Store, table: &str) -> i64 {
    store
        .conn
        .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .unwrap()
}

/// SRPTGR5E: a goal and a task kept before approvals held beyond one question start with none,
/// and what they keep goes with the goal.
#[test]
fn goals_kept_before_start_with_nothing_approved_and_no_rules() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..through_pilot_names()]).unwrap();
    conn.execute(
        "INSERT INTO crew_projects (id, folders, created_at, updated_at) \
         VALUES ('gaaaaa', '[]', 1, 1)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO crew_goals (id, project_id, title, folder, state, created_at, updated_at) \
         VALUES ('oaaaaa', 'gaaaaa', 'Ship', '/repo', 'idle', 1, 1)",
        [],
    )
    .unwrap();
    drop(conn);

    let mut store = Store::open(&path).unwrap();
    for table in [
        "crew_task_allowed",
        "crew_goal_allowed",
        "crew_scripts",
        "crew_rules",
    ] {
        assert_eq!(count(&store, table), 0, "{table}");
    }
    let at = jiff::Timestamp::from_second(2).unwrap();
    let sha = "a".repeat(64);
    assert!(
        store
            .allow_crew_goal_script("oaaaaa", "bash check.sh", &sha, "someone", at)
            .is_err()
    );
    assert!(
        store
            .allow_crew_goal_script("oaaaaa", "bash check.sh", "short", "user", at)
            .is_err()
    );
    store
        .allow_crew_goal_script("oaaaaa", "bash check.sh", &sha, "user", at)
        .unwrap();
    store
        .add_crew_rule(&crate::CrewRuleRecord {
            id: "raaaaa".into(),
            goal: "oaaaaa".into(),
            kind: "everything".into(),
            value: "rm".into(),
            reason: None,
            state: "active".into(),
            proposed_at: at,
            decided_at: None,
            hits: 0,
            hit_at: None,
        })
        .unwrap_err();
    store
        .conn
        .execute("DELETE FROM crew_goals WHERE id = 'oaaaaa'", [])
        .unwrap();
    assert_eq!(count(&store, "crew_goal_allowed"), 0);
}
