use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::Connection;
use rusqlite_migration::{M, Migrations};

use crate::Store;
use crate::error::{BackupError, StoreError};
use crate::test_builds::TestBuild;

const MIGRATIONS: &[M<'static>] = &[
    M::up(include_str!("../migrations/0001_init.sql")),
    M::up(include_str!("../migrations/0002_folder_writer.sql")),
    M::up(include_str!("../migrations/0003_android_phone_number.sql")),
    M::up(include_str!("../migrations/0004_android_location.sql")),
    M::up(include_str!("../migrations/0005_android_environment.sql")),
    M::up(include_str!("../migrations/0006_mcp.sql")),
    M::up(include_str!("../migrations/0007_vm_mcp.sql")),
    M::up(include_str!("../migrations/0008_host_project_sessions.sql")),
    M::up(include_str!("../migrations/0009_port_forwards.sql")),
    M::up(include_str!("../migrations/0010_browser_identities.sql")),
    M::up(include_str!("../migrations/0011_remove_android.sql")),
    M::up(include_str!("../migrations/0012_mcp_enabled.sql")),
    M::up(include_str!(
        "../migrations/0013_browser_local_services.sql"
    )),
    M::up(include_str!("../migrations/0014_browser_encryption.sql")),
    M::up(include_str!("../migrations/0015_hardware.sql")),
    M::up(include_str!("../migrations/0016_browser_fingerprint.sql")),
    M::up(include_str!("../migrations/0017_folder_read_only.sql")),
    M::up(include_str!("../migrations/0018_ssh_access.sql")),
    M::up(include_str!("../migrations/0019_team.sql")),
    M::up(include_str!("../migrations/0020_team_cleaned.sql")),
    M::up(include_str!("../migrations/0021_team_run_times.sql")),
    M::up(include_str!("../migrations/0022_host_agents.sql")),
    M::up(include_str!("../migrations/0023_host_agent_effort.sql")),
    M::up(include_str!("../migrations/0024_account_models.sql")),
    M::up(include_str!("../migrations/0025_antigravity_agents.sql")),
    M::up(include_str!("../migrations/0026_lan_access.sql")),
    M::up(include_str!("../migrations/0027_workspaces.sql")),
    M::up(include_str!("../migrations/0028_ssh_servers.sql")),
    M::up(include_str!("../migrations/0029_managed_accounts.sql")),
    M::up(include_str!("../migrations/0030_catalog_agents.sql")),
    M::up(include_str!("../migrations/0031_proxy_protocols.sql")),
    M::up(include_str!("../migrations/0032_claude_options.sql")),
    M::up(include_str!("../migrations/0033_company_proxies.sql")),
    M::up(include_str!("../migrations/0034_conversation_labels.sql")),
    M::up(include_str!("../migrations/0036_task_limit.sql")),
    M::up(include_str!("../migrations/0037_instance_avatar.sql")),
    M::up(include_str!("../migrations/0038_team_messaging.sql")),
    M::up(include_str!("../migrations/0039_task_limit_range.sql")),
    M::up(include_str!("../migrations/0040_conversation_index.sql")),
    M::up(include_str!("../migrations/0041_fullscreen_option.sql")),
    M::up(include_str!("../migrations/0042_work_orders.sql")),
    M::up(include_str!("../migrations/0043_team_checks.sql")),
    M::up(include_str!("../migrations/0044_team_history_kinds.sql")),
    M::up(include_str!("../migrations/0045_copy_checks.sql")),
    M::up(include_str!("../migrations/0046_copy_watch.sql")),
    M::up(include_str!(
        "../migrations/0047_host_control_for_everyone.sql"
    )),
    M::up(include_str!("../migrations/0048_build_place.sql")),
    M::up(include_str!("../migrations/0049_team_quota.sql")),
    M::up(include_str!("../migrations/0049_remote.sql")),
    M::up(include_str!("../migrations/0050_remote_notifications.sql")),
    M::up(include_str!("../migrations/0051_remote_removals.sql")),
    M::up(include_str!("../migrations/0052_remote_accounts.sql")),
    M::up(include_str!("../migrations/0053_folder_task_shares.sql")),
    M::up(include_str!("../migrations/0054_team_parent_desktop.sql")),
    M::up(include_str!("../migrations/0055_team_user_messages.sql")),
    M::up(include_str!("../migrations/0056_claude_version.sql")),
    M::up(include_str!("../migrations/0057_role_teams.sql")),
    M::up(include_str!("../migrations/0058_team_moves.sql")),
    M::up(include_str!("../migrations/0059_member_choices.sql")),
    M::up(include_str!("../migrations/0060_team_dispatch.sql")),
    M::up(include_str!("../migrations/0061_team_integration.sql")),
    M::up(include_str!("../migrations/0062_team_outcomes.sql")),
    M::up(include_str!("../migrations/0063_team_lineups_pause.sql")),
    M::up(include_str!("../migrations/0064_crew.sql")),
    M::up(include_str!("../migrations/0065_engines.sql")),
    M::up(include_str!("../migrations/0066_engine_last.sql")),
    M::up(include_str!("../migrations/0067_crew_ops.sql")),
    M::up(include_str!("../migrations/0068_crew_new_goal_asks.sql")),
    M::up(include_str!("../migrations/0069_remote_terminal.sql")),
    M::up(include_str!("../migrations/0070_crew_pilot_names.sql")),
    M::up(include_str!("../migrations/0071_crew_plugins.sql")),
    M::up(include_str!("../migrations/0072_plugin_grants.sql")),
    M::up(include_str!("../migrations/0073_crew_board.sql")),
    M::up(include_str!("../migrations/0074_crew_verify.sql")),
    M::up(include_str!("../migrations/0075_crew_approval_rules.sql")),
    M::up(include_str!("../migrations/0076_claude_models.sql")),
    M::up(include_str!("../migrations/0077_engine_offers.sql")),
    M::up(include_str!("../migrations/0078_proxy_fronts.sql")),
    M::up(include_str!("../migrations/0079_proxy_region.sql")),
    M::up(include_str!("../migrations/0080_disk_locations.sql")),
    M::up(include_str!("../migrations/0081_codex.sql")),
];

const BUSY_TIMEOUT: Duration = Duration::from_millis(2000);

#[cfg(test)]
#[path = "ssh_access_migration_tests.rs"]
mod ssh_access_migration_tests;

#[cfg(test)]
#[path = "host_agents_migration_tests.rs"]
mod host_agents_migration_tests;

#[cfg(test)]
#[path = "lan_access_migration_tests.rs"]
mod lan_access_migration_tests;

#[cfg(test)]
#[path = "workspaces_migration_tests.rs"]
mod workspaces_migration_tests;

#[cfg(test)]
#[path = "ssh_servers_migration_tests.rs"]
mod ssh_servers_migration_tests;

#[cfg(test)]
#[path = "managed_migration_tests.rs"]
mod managed_migration_tests;

#[cfg(test)]
#[path = "proxy_protocols_migration_tests.rs"]
mod proxy_protocols_migration_tests;

#[cfg(test)]
#[path = "proxy_fronts_migration_tests.rs"]
mod proxy_fronts_migration_tests;

#[cfg(test)]
#[path = "proxy_region_migration_tests.rs"]
mod proxy_region_migration_tests;

#[cfg(test)]
#[path = "claude_options_migration_tests.rs"]
mod claude_options_migration_tests;

#[cfg(test)]
#[path = "fullscreen_migration_tests.rs"]
mod fullscreen_migration_tests;

#[cfg(test)]
#[path = "company_migration_tests.rs"]
mod company_migration_tests;

#[cfg(test)]
#[path = "task_limit_migration_tests.rs"]
mod task_limit_migration_tests;

#[cfg(test)]
#[path = "claude_version_migration_tests.rs"]
mod claude_version_migration_tests;

#[cfg(test)]
#[path = "avatar_migration_tests.rs"]
mod avatar_migration_tests;

#[cfg(test)]
#[path = "conversation_index_migration_tests.rs"]
mod conversation_index_migration_tests;

#[cfg(test)]
#[path = "work_orders_migration_tests.rs"]
mod work_orders_migration_tests;

#[cfg(test)]
#[path = "copy_checks_tests.rs"]
mod copy_checks_tests;

#[cfg(test)]
#[path = "remote_migration_tests.rs"]
mod remote_migration_tests;

#[cfg(test)]
#[path = "remote_accounts_migration_tests.rs"]
mod remote_accounts_migration_tests;

#[cfg(test)]
#[path = "team_notifications_migration_tests.rs"]
mod team_notifications_migration_tests;

#[cfg(test)]
#[path = "teams_migration_tests.rs"]
mod teams_migration_tests;

#[cfg(test)]
#[path = "dispatch_migration_tests.rs"]
mod dispatch_migration_tests;

#[cfg(test)]
#[path = "integration_migration_tests.rs"]
mod integration_migration_tests;

#[cfg(test)]
#[path = "outcomes_migration_tests.rs"]
mod outcomes_migration_tests;

#[cfg(test)]
#[path = "crew_migration_tests.rs"]
mod crew_migration_tests;

#[cfg(test)]
#[path = "new_goal_asks_migration_tests.rs"]
mod new_goal_asks_migration_tests;

#[cfg(test)]
#[path = "remote_terminal_migration_tests.rs"]
mod remote_terminal_migration_tests;

#[cfg(test)]
#[path = "pilot_names_migration_tests.rs"]
mod pilot_names_migration_tests;

#[cfg(test)]
#[path = "crew_plugins_migration_tests.rs"]
mod crew_plugins_migration_tests;

#[cfg(test)]
#[path = "crew_board_migration_tests.rs"]
mod crew_board_migration_tests;

#[cfg(test)]
#[path = "approval_rules_migration_tests.rs"]
mod approval_rules_migration_tests;

#[cfg(test)]
#[path = "crew_board_test_builds_tests.rs"]
mod crew_board_test_builds_tests;

#[cfg(test)]
#[path = "approval_rules_test_build_tests.rs"]
mod approval_rules_test_build_tests;

#[cfg(test)]
#[path = "engine_offers_migration_tests.rs"]
mod engine_offers_migration_tests;

#[cfg(test)]
#[path = "disk_locations_migration_tests.rs"]
mod disk_locations_migration_tests;

#[cfg(test)]
#[path = "codex_migration_tests.rs"]
mod codex_migration_tests;

impl Store {
    /// Opens (creating if needed) and upgrades the database at `path`. An existing database is
    /// copied to [`backup_path`] before any pending migration runs.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        let mut conn = Connection::open(path)?;
        configure(&conn)?;
        migrate(&mut conn, Some(path), MIGRATIONS)?;
        Ok(Self { conn })
    }

    /// A private database for tests.
    pub fn open_in_memory() -> Result<Self, StoreError> {
        let mut conn = Connection::open_in_memory()?;
        configure(&conn)?;
        migrate(&mut conn, None, MIGRATIONS)?;
        Ok(Self { conn })
    }

    /// Moves the write-ahead log into the main file, as at a clean shutdown.
    pub fn checkpoint(&self) -> Result<(), StoreError> {
        self.conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }
}

/// Where the copy taken before upgrading to schema `version` is kept.
pub fn backup_path(database: &Path, version: usize) -> PathBuf {
    let mut name = database.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".pre-v{version}"));
    database.with_file_name(name)
}

fn configure(conn: &Connection) -> rusqlite::Result<()> {
    conn.pragma_update(None, "foreign_keys", true)?;
    conn.busy_timeout(BUSY_TIMEOUT)?;
    // In-memory databases answer "memory"; files switch to write-ahead logging.
    let _mode: String =
        conn.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))?;
    Ok(())
}

fn migrate(
    conn: &mut Connection,
    path: Option<&Path>,
    steps: &[M<'static>],
) -> Result<(), StoreError> {
    let mut steps = steps.to_vec();
    // Accounts created before profiles existed get one without touching their MAC address,
    // so an upgrade never breaks an account's network configuration.
    if steps.len() >= 15 {
        steps[14] = M::up_with_hook(
            include_str!("../migrations/0015_hardware.sql"),
            crate::hardware::migrate,
        );
    }
    let test_build = TestBuild::recognize(conn, steps.len())?;
    if let Some(build) = test_build {
        build.fill_in(&mut steps);
    }
    let target = steps.len();
    let migrations = Migrations::new(steps);
    let current = usize::from(&migrations.current_version(conn)?);
    if current > target {
        return Err(StoreError::TooNew {
            found: current,
            supported: target,
        });
    }
    if current == target {
        return Ok(());
    }
    // A brand-new database has nothing worth keeping.
    if current > 0
        && let Some(path) = path
    {
        backup(conn, &backup_path(path, target))?;
    }
    if let Some(build) = test_build {
        tracing::warn!(
            version = build.version(),
            "filling in what a test build of {} left out",
            build.of()
        );
    }
    migrations
        .to_latest(conn)
        .map_err(|source| match test_build {
            Some(build) => StoreError::TestBuild {
                of: build.of(),
                version: build.version(),
                source,
            },
            None => StoreError::Migration(source),
        })?;
    tracing::info!(from = current, to = target, "upgraded the database");
    Ok(())
}

fn backup(conn: &Connection, target: &Path) -> Result<(), StoreError> {
    let failed = |source| StoreError::Backup {
        path: target.to_owned(),
        source,
    };
    match std::fs::remove_file(target) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(failed(BackupError::Remove(error))),
    }
    // Unlike a file copy, this also captures pages still in the write-ahead log.
    conn.execute("VACUUM INTO ?1", [target.to_string_lossy()])
        .map_err(|error| failed(BackupError::Write(error)))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    const NEXT_VERSION: &[M<'static>] = &[
        M::up(include_str!("../migrations/0001_init.sql")),
        M::up(include_str!("../migrations/0002_folder_writer.sql")),
        M::up(include_str!("../migrations/0003_android_phone_number.sql")),
        M::up(include_str!("../migrations/0004_android_location.sql")),
        M::up(include_str!("../migrations/0005_android_environment.sql")),
        M::up(include_str!("../migrations/0006_mcp.sql")),
        M::up(include_str!("../migrations/0007_vm_mcp.sql")),
        M::up(include_str!("../migrations/0008_host_project_sessions.sql")),
        M::up(include_str!("../migrations/0009_port_forwards.sql")),
        M::up(include_str!("../migrations/0010_browser_identities.sql")),
        M::up(include_str!("../migrations/0011_remove_android.sql")),
        M::up(include_str!("../migrations/0012_mcp_enabled.sql")),
        M::up(include_str!(
            "../migrations/0013_browser_local_services.sql"
        )),
        M::up(include_str!("../migrations/0014_browser_encryption.sql")),
        M::up(include_str!("../migrations/0015_hardware.sql")),
        M::up(include_str!("../migrations/0016_browser_fingerprint.sql")),
        M::up(include_str!("../migrations/0017_folder_read_only.sql")),
        M::up(include_str!("../migrations/0018_ssh_access.sql")),
        M::up(include_str!("../migrations/0019_team.sql")),
        M::up(include_str!("../migrations/0020_team_cleaned.sql")),
        M::up(include_str!("../migrations/0021_team_run_times.sql")),
        M::up(include_str!("../migrations/0022_host_agents.sql")),
        M::up(include_str!("../migrations/0023_host_agent_effort.sql")),
        M::up(include_str!("../migrations/0024_account_models.sql")),
        M::up(include_str!("../migrations/0025_antigravity_agents.sql")),
        M::up(include_str!("../migrations/0026_lan_access.sql")),
        M::up(include_str!("../migrations/0027_workspaces.sql")),
        M::up(include_str!("../migrations/0028_ssh_servers.sql")),
        M::up(include_str!("../migrations/0029_managed_accounts.sql")),
        M::up(include_str!("../migrations/0030_catalog_agents.sql")),
        M::up(include_str!("../migrations/0031_proxy_protocols.sql")),
        M::up(include_str!("../migrations/0032_claude_options.sql")),
        M::up(include_str!("../migrations/0033_company_proxies.sql")),
        M::up(include_str!("../migrations/0034_conversation_labels.sql")),
        M::up(include_str!("../migrations/0036_task_limit.sql")),
        M::up(include_str!("../migrations/0037_instance_avatar.sql")),
        M::up(include_str!("../migrations/0038_team_messaging.sql")),
        M::up(include_str!("../migrations/0039_task_limit_range.sql")),
        M::up(include_str!("../migrations/0040_conversation_index.sql")),
        M::up(include_str!("../migrations/0041_fullscreen_option.sql")),
        M::up(include_str!("../migrations/0042_work_orders.sql")),
        M::up(include_str!("../migrations/0043_team_checks.sql")),
        M::up(include_str!("../migrations/0044_team_history_kinds.sql")),
        M::up(include_str!("../migrations/0045_copy_checks.sql")),
        M::up(include_str!("../migrations/0046_copy_watch.sql")),
        M::up(include_str!(
            "../migrations/0047_host_control_for_everyone.sql"
        )),
        M::up(include_str!("../migrations/0048_build_place.sql")),
        M::up(include_str!("../migrations/0049_team_quota.sql")),
        M::up(include_str!("../migrations/0049_remote.sql")),
        M::up(include_str!("../migrations/0050_remote_notifications.sql")),
        M::up(include_str!("../migrations/0051_remote_removals.sql")),
        M::up(include_str!("../migrations/0052_remote_accounts.sql")),
        M::up(include_str!("../migrations/0053_folder_task_shares.sql")),
        M::up(include_str!("../migrations/0054_team_parent_desktop.sql")),
        M::up(include_str!("../migrations/0055_team_user_messages.sql")),
        M::up(include_str!("../migrations/0056_claude_version.sql")),
        M::up(include_str!("../migrations/0057_role_teams.sql")),
        M::up(include_str!("../migrations/0058_team_moves.sql")),
        M::up(include_str!("../migrations/0059_member_choices.sql")),
        M::up(include_str!("../migrations/0060_team_dispatch.sql")),
        M::up(include_str!("../migrations/0061_team_integration.sql")),
        M::up(include_str!("../migrations/0062_team_outcomes.sql")),
        M::up(include_str!("../migrations/0063_team_lineups_pause.sql")),
        M::up(include_str!("../migrations/0064_crew.sql")),
        M::up(include_str!("../migrations/0065_engines.sql")),
        M::up(include_str!("../migrations/0066_engine_last.sql")),
        M::up(include_str!("../migrations/0067_crew_ops.sql")),
        M::up(include_str!("../migrations/0068_crew_new_goal_asks.sql")),
        M::up(include_str!("../migrations/0069_remote_terminal.sql")),
        M::up(include_str!("../migrations/0070_crew_pilot_names.sql")),
        M::up(include_str!("../migrations/0071_crew_plugins.sql")),
        M::up(include_str!("../migrations/0072_plugin_grants.sql")),
        M::up(include_str!("../migrations/0073_crew_board.sql")),
        M::up(include_str!("../migrations/0074_crew_verify.sql")),
        M::up(include_str!("../migrations/0075_crew_approval_rules.sql")),
        M::up(include_str!("../migrations/0076_claude_models.sql")),
        M::up(include_str!("../migrations/0077_engine_offers.sql")),
        M::up(include_str!("../migrations/0078_proxy_fronts.sql")),
        M::up(include_str!("../migrations/0079_proxy_region.sql")),
        M::up(include_str!("../migrations/0080_disk_locations.sql")),
        M::up(include_str!("../migrations/0081_codex.sql")),
        M::up("CREATE TABLE example (id INTEGER PRIMARY KEY) STRICT;"),
    ];

    #[test]
    fn new_databases_are_created_without_a_backup() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("state.db");
        Store::open(&path).unwrap();
        assert!(path.exists());
        assert!(!backup_path(&path, MIGRATIONS.len()).exists());
    }

    #[test]
    fn existing_databases_are_backed_up_before_migrating() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("state.db");
        let store = Store::open(&path).unwrap();
        store
            .conn
            .execute("INSERT INTO preferences VALUES ('marker', '1')", [])
            .unwrap();
        drop(store);

        let mut conn = Connection::open(&path).unwrap();
        configure(&conn).unwrap();
        migrate(&mut conn, Some(&path), NEXT_VERSION).unwrap();

        let backup = backup_path(&path, NEXT_VERSION.len());
        assert_eq!(
            backup.file_name().unwrap(),
            format!("state.db.pre-v{}", NEXT_VERSION.len()).as_str()
        );
        let copy = Connection::open(&backup).unwrap();
        let marker: String = copy
            .query_row(
                "SELECT value FROM preferences WHERE key = 'marker'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(marker, "1");
        let has_example: bool = copy
            .query_row(
                "SELECT count(*) > 0 FROM sqlite_master WHERE name = 'example'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(!has_example, "the backup predates the migration");
    }

    #[test]
    fn hardware_migration_fits_each_account_memory_and_keeps_legacy_macs() {
        let mut conn = Connection::open_in_memory().unwrap();
        configure(&conn).unwrap();
        migrate(&mut conn, None, &MIGRATIONS[..14]).unwrap();

        let accounts = [
            ("01920000-0000-7000-8000-000000000001", 1, "Four GiB", 4096),
            (
                "01920000-0000-7000-8000-000000000002",
                2,
                "Sixteen GiB",
                16384,
            ),
        ];
        for (id, slot, name, memory_mib) in accounts {
            conn.execute(
                "INSERT INTO instances (id, slot, name, color, proxy_id, timezone, locale, \
                 cpus, memory_mib, disk_gib, share_sessions, sort_order, created_at, updated_at, \
                 proxy_location_override, sync_host_sessions) \
                 VALUES (?1, ?2, ?3, 'blue', NULL, 'UTC', 'C.UTF-8', 4, ?4, 32, 1, ?2, 0, 0, \
                 NULL, 0)",
                rusqlite::params![id, slot, name, memory_mib],
            )
            .unwrap();
        }

        migrate(&mut conn, None, MIGRATIONS).unwrap();

        let profiles = accounts.map(|(id, _, _, memory_mib)| {
            let encoded: String = conn
                .query_row(
                    "SELECT hardware FROM instances WHERE id = ?1",
                    [id],
                    |row| row.get(0),
                )
                .unwrap();
            let profile = crate::hardware::decode(&encoded).unwrap();
            assert!(
                profile
                    .memory_summary
                    .contains(&format!("{} GB", memory_mib / 1024)),
                "{}: {}",
                id,
                profile.memory_summary
            );
            if !profile.memory.is_empty() {
                assert_eq!(
                    profile
                        .memory
                        .iter()
                        .map(|module| module.size_mib)
                        .sum::<u32>(),
                    memory_mib
                );
            }
            assert_eq!(profile.nic.mac, cm_model::legacy_mac(id));
            profile
        });
        assert_ne!(profiles[0].preset, profiles[1].preset);
        assert_ne!(profiles[0].system.uuid, profiles[1].system.uuid);
    }

    #[test]
    fn refuses_databases_from_newer_versions() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("state.db");
        let mut conn = Connection::open(&path).unwrap();
        migrate(&mut conn, Some(&path), NEXT_VERSION).unwrap();
        drop(conn);
        assert!(matches!(
            Store::open(&path),
            Err(StoreError::TooNew { found, supported })
                if found == NEXT_VERSION.len() && supported == MIGRATIONS.len()
        ));
    }

    #[test]
    fn folders_shared_before_keep_the_account_they_were_shared_with_first_writing() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("state.db");
        let mut conn = Connection::open(&path).unwrap();
        configure(&conn).unwrap();
        migrate(&mut conn, Some(&path), &MIGRATIONS[..1]).unwrap();
        let account = |n: u32| format!("01920000-0000-7000-8000-00000000000{n}");
        for n in 1..=3 {
            conn.execute(
                "INSERT INTO instances (id, slot, name, color, proxy_id, timezone, locale, cpus, \
                 memory_mib, disk_gib, android_enabled, share_sessions, sort_order, created_at, \
                 updated_at) VALUES (?1, ?2, ?3, 'blue', NULL, 'UTC', 'C.UTF-8', 4, 4096, 32, \
                 0, 1, 0, 0, 0)",
                rusqlite::params![account(n), n, format!("Account {n}")],
            )
            .unwrap();
        }
        let folder = |n: u32| format!("01920000-0000-7000-8000-0000000000f{n}");
        for n in 1..=3 {
            conn.execute(
                "INSERT INTO folders VALUES (?1, ?2, '1', 1, 0)",
                rusqlite::params![folder(n), format!("/Users/a/{n}")],
            )
            .unwrap();
        }
        // Folder 1: account 2 first. Folder 2: shared with 3 and 1 at once. Folder 3: nobody.
        for (folder_n, account_n, granted_at) in [(1, 1, 200), (1, 2, 100), (2, 3, 50), (2, 1, 50)]
        {
            conn.execute(
                "INSERT INTO folder_access VALUES (?1, ?2, ?3)",
                rusqlite::params![folder(folder_n), account(account_n), granted_at],
            )
            .unwrap();
        }
        drop(conn);

        let store = Store::open(&path).unwrap();
        assert!(backup_path(&path, MIGRATIONS.len()).exists());
        // The account each folder was shared with first kept writing; the others only read.
        let read_only: Vec<(String, Vec<String>)> = store
            .list_folders()
            .unwrap()
            .into_iter()
            .map(|record| {
                let ids = record.read_only.iter().map(ToString::to_string).collect();
                (record.folder.path, ids)
            })
            .collect();
        assert_eq!(
            read_only,
            [
                ("/Users/a/1".to_owned(), vec![account(1)]),
                ("/Users/a/2".to_owned(), vec![account(3)]),
                ("/Users/a/3".to_owned(), Vec::new()),
            ]
        );
        store
            .conn
            .execute(
                "UPDATE folder_access SET is_read_only = 0 WHERE folder_id = ?1",
                [folder(1)],
            )
            .unwrap();
        let both = store.list_folders().unwrap().remove(0);
        assert_eq!(
            both.writers().count(),
            2,
            "several accounts may change a folder"
        );
    }

    #[test]
    fn folders_read_only_for_everyone_stay_so() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("state.db");
        let mut conn = Connection::open(&path).unwrap();
        configure(&conn).unwrap();
        migrate(&mut conn, Some(&path), &MIGRATIONS[..16]).unwrap();
        let account = |n: u32| format!("01920000-0000-7000-8000-00000000000{n}");
        for n in 1..=3 {
            conn.execute(
                "INSERT INTO instances (id, slot, name, color, proxy_id, timezone, locale, cpus, \
                 memory_mib, disk_gib, share_sessions, sort_order, created_at, updated_at) \
                 VALUES (?1, ?2, ?3, 'blue', NULL, 'UTC', 'C.UTF-8', 4, 4096, 32, 0, 0, 0, 0)",
                rusqlite::params![account(n), n, format!("Account {n}")],
            )
            .unwrap();
        }
        let folder = |n: u32| format!("01920000-0000-7000-8000-0000000000f{n}");
        for n in 1..=2 {
            conn.execute(
                "INSERT INTO folders VALUES (?1, ?2, '1', 1, 0)",
                rusqlite::params![folder(n), format!("/Users/a/{n}")],
            )
            .unwrap();
        }
        // Folder 1: account 2 writes, 1 and 3 read. Folder 2: shared with 1 and 2, nobody writes.
        for (folder_n, account_n, is_writer) in
            [(1, 1, 0), (1, 2, 1), (1, 3, 0), (2, 1, 0), (2, 2, 0)]
        {
            conn.execute(
                "INSERT INTO folder_access (folder_id, instance_id, granted_at, is_writer) \
                 VALUES (?1, ?2, 0, ?3)",
                rusqlite::params![folder(folder_n), account(account_n), is_writer],
            )
            .unwrap();
        }
        drop(conn);

        let store = Store::open(&path).unwrap();
        let folders = store.list_folders().unwrap();
        let writers = |index: usize| -> Vec<String> {
            folders[index].writers().map(|id| id.to_string()).collect()
        };
        assert_eq!(writers(0), [account(2)]);
        assert_eq!(folders[0].read_only.len(), 2);
        assert!(writers(1).is_empty());
        assert_eq!(folders[1].read_only.len(), 2);
    }

    #[test]
    fn enables_foreign_keys_and_wal() {
        let dir = TempDir::new().unwrap();
        let store = Store::open(&dir.path().join("state.db")).unwrap();
        let foreign_keys: bool = store
            .conn
            .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
            .unwrap();
        let mode: String = store
            .conn
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .unwrap();
        assert!(foreign_keys);
        assert_eq!(mode, "wal");
        store.checkpoint().unwrap();
    }
}
