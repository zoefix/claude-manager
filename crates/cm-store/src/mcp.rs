//! MCP servers added in Claude Manager, and the servers each account has turned off.

use cm_model::InstanceId;
use jiff::Timestamp;
use rusqlite::{OptionalExtension, Row, params};

use crate::Store;
use crate::convert::{millis, parsed, timestamp};
use crate::error::StoreError;

/// An MCP server added in Claude Manager. The daemon owns the meaning of `transport`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServerRecord {
    /// Names the server's secrets in the keychain.
    pub id: String,
    /// Unique, compared exactly as Claude Code compares server names.
    pub name: String,
    /// JSON without the values of secrets.
    pub transport: String,
    pub has_secrets: bool,
    pub created_at: Timestamp,
}

/// One server turned off for one account, by the server's stable id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpDisabled {
    pub server: String,
    pub instance: InstanceId,
}

/// A server that is off unless turned on (Claude Manager's Chrome DevTools), turned on for an
/// account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpEnabled {
    pub server: String,
    pub instance: InstanceId,
}

impl Store {
    /// Servers added in Claude Manager, by name.
    pub fn list_mcp_servers(&self) -> Result<Vec<McpServerRecord>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, name, transport, has_secrets, created_at FROM mcp_servers ORDER BY name",
        )?;
        let records = statement
            .query_map([], record_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(records)
    }

    /// Fails with `NameTaken` when another server added here has the name.
    pub fn add_mcp_server(&mut self, record: &McpServerRecord) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        let taken: bool = tx.query_row(
            "SELECT count(*) > 0 FROM mcp_servers WHERE name = ?1",
            [&record.name],
            |row| row.get(0),
        )?;
        if taken {
            return Err(StoreError::NameTaken(record.name.clone()));
        }
        tx.execute(
            "INSERT INTO mcp_servers (id, name, transport, has_secrets, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                record.id,
                record.name,
                record.transport,
                record.has_secrets,
                millis(record.created_at),
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Removes the server named `name` and every account's choice about `server_id`.
    /// Returns what was removed; `None` when there was no such server.
    pub fn remove_mcp_server(
        &mut self,
        name: &str,
        server_id: &str,
    ) -> Result<Option<McpServerRecord>, StoreError> {
        let tx = self.conn.transaction()?;
        let record = tx
            .query_row(
                "SELECT id, name, transport, has_secrets, created_at FROM mcp_servers \
                 WHERE name = ?1",
                [name],
                record_from_row,
            )
            .optional()?;
        if record.is_some() {
            tx.execute("DELETE FROM mcp_servers WHERE name = ?1", [name])?;
            tx.execute("DELETE FROM mcp_disabled WHERE server_id = ?1", [server_id])?;
        }
        tx.commit()?;
        Ok(record)
    }

    /// Every server turned off for some account.
    pub fn mcp_disabled(&self) -> Result<Vec<McpDisabled>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT server_id, instance_id FROM mcp_disabled ORDER BY server_id")?;
        let rows = statement
            .query_map([], |row| {
                Ok(McpDisabled {
                    server: row.get("server_id")?,
                    instance: parsed(row, "instance_id", str::parse::<InstanceId>)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Every off-by-default server turned on for some account.
    pub fn mcp_enabled(&self) -> Result<Vec<McpEnabled>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT server_id, instance_id FROM mcp_enabled ORDER BY server_id")?;
        let rows = statement
            .query_map([], |row| {
                Ok(McpEnabled {
                    server: row.get("server_id")?,
                    instance: parsed(row, "instance_id", str::parse::<InstanceId>)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Turns an off-by-default `server` on or off for `instance`.
    pub fn set_mcp_opted_in(
        &mut self,
        server: &str,
        instance: InstanceId,
        enabled: bool,
    ) -> Result<(), StoreError> {
        if enabled {
            self.conn.execute(
                "INSERT INTO mcp_enabled (server_id, instance_id) VALUES (?1, ?2) \
                 ON CONFLICT DO NOTHING",
                params![server, instance.to_string()],
            )?;
        } else {
            self.conn.execute(
                "DELETE FROM mcp_enabled WHERE server_id = ?1 AND instance_id = ?2",
                params![server, instance.to_string()],
            )?;
        }
        Ok(())
    }

    /// Turns `server` on or off for `instance`; doing what is already done changes nothing.
    pub fn set_mcp_enabled(
        &mut self,
        server: &str,
        instance: InstanceId,
        enabled: bool,
    ) -> Result<(), StoreError> {
        if enabled {
            self.conn.execute(
                "DELETE FROM mcp_disabled WHERE server_id = ?1 AND instance_id = ?2",
                params![server, instance.to_string()],
            )?;
        } else {
            self.conn.execute(
                "INSERT INTO mcp_disabled (server_id, instance_id) VALUES (?1, ?2) \
                 ON CONFLICT DO NOTHING",
                params![server, instance.to_string()],
            )?;
        }
        Ok(())
    }
}

fn record_from_row(row: &Row<'_>) -> rusqlite::Result<McpServerRecord> {
    Ok(McpServerRecord {
        id: row.get("id")?,
        name: row.get("name")?,
        transport: row.get("transport")?,
        has_secrets: row.get("has_secrets")?,
        created_at: timestamp(row, "created_at")?,
    })
}

#[cfg(test)]
mod tests {
    use cm_model::{Environment, InstanceName, Locale, Resources, Timezone};

    use super::*;

    fn record(name: &str) -> McpServerRecord {
        McpServerRecord {
            id: format!("id-{name}"),
            name: name.to_owned(),
            transport: r#"{"stdio":{"command":"npx","args":[],"envNames":["TOKEN"]}}"#.into(),
            has_secrets: true,
            created_at: Timestamp::from_millisecond(1_000).unwrap(),
        }
    }

    fn account(store: &mut Store) -> InstanceId {
        let id = InstanceId::generate();
        let count = store.list_instances().unwrap().len();
        store
            .create_instance(crate::NewInstanceRecord {
                id,
                name: InstanceName::parse(&format!("Account {count}")).unwrap(),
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
            .unwrap();
        id
    }

    #[test]
    fn manual_servers_round_trip_with_unique_names() {
        let mut store = Store::open_in_memory().unwrap();
        store.add_mcp_server(&record("unity")).unwrap();
        store.add_mcp_server(&record("chrome")).unwrap();
        assert!(matches!(
            store.add_mcp_server(&record("unity")),
            Err(StoreError::NameTaken(name)) if name == "unity"
        ));
        // Claude Code tells names apart by case.
        store.add_mcp_server(&record("Unity")).unwrap();
        let names: Vec<String> = store
            .list_mcp_servers()
            .unwrap()
            .into_iter()
            .map(|record| record.name)
            .collect();
        assert_eq!(names, ["Unity", "chrome", "unity"]);
        assert_eq!(store.list_mcp_servers().unwrap()[2], record("unity"));
    }

    #[test]
    fn removing_a_server_forgets_every_choice_about_it() {
        let mut store = Store::open_in_memory().unwrap();
        let first = account(&mut store);
        store.add_mcp_server(&record("unity")).unwrap();
        store.set_mcp_enabled("manual:unity", first, false).unwrap();
        store.set_mcp_enabled("user:other", first, false).unwrap();
        let removed = store.remove_mcp_server("unity", "manual:unity").unwrap();
        assert_eq!(removed, Some(record("unity")));
        assert_eq!(
            store.mcp_disabled().unwrap(),
            [McpDisabled {
                server: "user:other".into(),
                instance: first
            }]
        );
        assert_eq!(
            store.remove_mcp_server("unity", "manual:unity").unwrap(),
            None
        );
    }

    #[test]
    fn choices_are_per_account_idempotent_and_go_with_the_account() {
        let mut store = Store::open_in_memory().unwrap();
        let first = account(&mut store);
        let second = account(&mut store);
        for _ in 0..2 {
            store.set_mcp_enabled("user:chrome", first, false).unwrap();
        }
        store.set_mcp_enabled("user:chrome", second, false).unwrap();
        store.set_mcp_enabled("user:chrome", second, true).unwrap();
        store.set_mcp_enabled("user:chrome", second, true).unwrap();
        assert_eq!(
            store.mcp_disabled().unwrap(),
            [McpDisabled {
                server: "user:chrome".into(),
                instance: first
            }]
        );
        store.delete_instance(first, false).unwrap();
        assert!(store.mcp_disabled().unwrap().is_empty());
    }

    #[test]
    fn off_by_default_servers_are_on_only_where_turned_on() {
        let mut store = Store::open_in_memory().unwrap();
        let first = account(&mut store);
        let second = account(&mut store);
        for _ in 0..2 {
            store
                .set_mcp_opted_in("builtin:chrome-devtools", first, true)
                .unwrap();
        }
        store
            .set_mcp_opted_in("builtin:chrome-devtools", second, true)
            .unwrap();
        store
            .set_mcp_opted_in("builtin:chrome-devtools", second, false)
            .unwrap();
        assert_eq!(
            store.mcp_enabled().unwrap(),
            [McpEnabled {
                server: "builtin:chrome-devtools".into(),
                instance: first
            }]
        );
        assert!(store.mcp_disabled().unwrap().is_empty());
        store.delete_instance(first, false).unwrap();
        assert!(store.mcp_enabled().unwrap().is_empty());
        store
            .set_mcp_opted_in("builtin:chrome-devtools", second, true)
            .unwrap();
        store.erase(&[], &[]).unwrap();
        assert!(store.mcp_enabled().unwrap().is_empty());
    }

    #[test]
    fn a_reset_erases_servers_and_choices() {
        let mut store = Store::open_in_memory().unwrap();
        let kept = account(&mut store);
        store.add_mcp_server(&record("unity")).unwrap();
        store.set_mcp_enabled("user:chrome", kept, false).unwrap();
        let erased = store.erase(&[], &[]).unwrap();
        assert_eq!(erased.mcp_servers, ["id-unity"]);
        assert!(store.list_mcp_servers().unwrap().is_empty());
        assert!(store.mcp_disabled().unwrap().is_empty());
    }
}
