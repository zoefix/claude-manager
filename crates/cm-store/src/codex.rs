//! What each account's Codex showed last, for when its Linux is off: its version, and as the JSON
//! the daemon saved, who is signed in, its models and its quota. Never a token.

use cm_model::{Instance, InstanceId};
use jiff::Timestamp;
use rusqlite::{Connection, params};

use crate::convert::{millis, parsed};
use crate::error::StoreError;
use crate::instances::not_found;
use crate::{StagedRestore, Store};

/// One account's Codex, as saved; `None` for what was never read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodexAccountRecord {
    pub instance: InstanceId,
    pub version: Option<String>,
    pub sign_in: Option<String>,
    pub models: Option<String>,
    pub quota: Option<String>,
}

/// One thing of an account's Codex, saved on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodexSeen {
    Version,
    SignIn,
    Models,
    Quota,
}

impl CodexSeen {
    const fn column(self) -> &'static str {
        match self {
            Self::Version => "version",
            Self::SignIn => "sign_in",
            Self::Models => "models",
            Self::Quota => "quota",
        }
    }
}

impl Store {
    /// Records whether the account has Codex, and answers the account as it is then. What was seen
    /// of a Codex that goes is forgotten with it.
    pub fn set_has_codex(
        &mut self,
        instance: InstanceId,
        has_codex: bool,
        now: Timestamp,
    ) -> Result<Instance, StoreError> {
        let id = instance.to_string();
        let tx = self.conn.transaction()?;
        let changed = tx.execute(
            "UPDATE instances SET has_codex = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, has_codex, millis(now)],
        )?;
        if changed == 0 {
            return Err(not_found(instance));
        }
        if !has_codex {
            tx.execute("DELETE FROM codex_accounts WHERE instance_id = ?1", [&id])?;
            tx.execute("DELETE FROM codex_threads WHERE instance_id = ?1", [&id])?;
        }
        tx.commit()?;
        self.instance(instance)?.ok_or_else(|| not_found(instance))
    }

    pub fn codex_accounts(&self) -> Result<Vec<CodexAccountRecord>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT instance_id, version, sign_in, models, quota FROM codex_accounts \
             ORDER BY instance_id",
        )?;
        let found = statement
            .query_map([], |row| {
                Ok(CodexAccountRecord {
                    instance: parsed(row, "instance_id", str::parse::<InstanceId>)?,
                    version: row.get("version")?,
                    sign_in: row.get("sign_in")?,
                    models: row.get("models")?,
                    quota: row.get("quota")?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(found)
    }

    /// Saves one thing and leaves the others as they are; `None` is not read. Nothing for an
    /// account that is gone, or has no Codex any more.
    pub fn save_codex_seen(
        &mut self,
        instance: InstanceId,
        what: CodexSeen,
        value: Option<&str>,
    ) -> Result<(), StoreError> {
        save_seen(&self.conn, instance, what, value)
    }

    /// Whether `thread` is one of the account's Codex conversations, as last listed.
    pub fn is_codex_thread(&self, instance: InstanceId, thread: &str) -> Result<bool, StoreError> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM codex_threads WHERE instance_id = ?1 AND thread_id = ?2)",
            params![instance.to_string(), thread],
            |row| row.get(0),
        )?)
    }
}

impl StagedRestore<'_> {
    /// As [`Store::save_codex_seen`], with the restore.
    pub fn save_codex_seen(
        &mut self,
        instance: InstanceId,
        what: CodexSeen,
        value: Option<&str>,
    ) -> Result<(), StoreError> {
        save_seen(&self.tx, instance, what, value)
    }
}

fn save_seen(
    conn: &Connection,
    instance: InstanceId,
    what: CodexSeen,
    value: Option<&str>,
) -> Result<(), StoreError> {
    let column = what.column();
    conn.execute(
        &format!(
            "INSERT INTO codex_accounts (instance_id, {column}) \
             SELECT ?1, ?2 WHERE EXISTS \
             (SELECT 1 FROM instances WHERE id = ?1 AND has_codex = 1) \
             ON CONFLICT(instance_id) DO UPDATE SET {column} = excluded.{column}"
        ),
        params![instance.to_string(), value],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engines::tests::account;

    const THREAD: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

    fn with_codex(store: &mut Store) -> InstanceId {
        let instance = account(store).id;
        let now = Timestamp::UNIX_EPOCH;
        store.set_has_codex(instance, true, now).unwrap().id
    }

    fn list_thread(store: &Store, instance: InstanceId) {
        store
            .conn
            .execute(
                "INSERT INTO codex_threads (instance_id, thread_id, cwd, created_at, updated_at) \
                 VALUES (?1, ?2, '/Users/me/app', 0, 0)",
                params![instance.to_string(), THREAD],
            )
            .unwrap();
    }

    fn saved(store: &Store) -> CodexAccountRecord {
        let mut accounts = store.codex_accounts().unwrap();
        assert_eq!(accounts.len(), 1);
        accounts.remove(0)
    }

    #[test]
    fn each_thing_is_saved_on_its_own() {
        let mut store = Store::open_in_memory().unwrap();
        let instance = with_codex(&mut store);
        assert!(store.codex_accounts().unwrap().is_empty());
        let mut expected = CodexAccountRecord {
            instance,
            version: None,
            sign_in: None,
            models: None,
            quota: None,
        };

        let quota = Some(r#"{"windows":[]}"#);
        store
            .save_codex_seen(instance, CodexSeen::Quota, quota)
            .unwrap();
        expected.quota = quota.map(str::to_owned);
        assert_eq!(saved(&store), expected);

        store
            .save_codex_seen(instance, CodexSeen::Version, Some("0.128.0"))
            .unwrap();
        store
            .save_codex_seen(instance, CodexSeen::SignIn, Some(r#"{"kind":"signedOut"}"#))
            .unwrap();
        store
            .save_codex_seen(instance, CodexSeen::Models, Some("[]"))
            .unwrap();
        expected.version = Some("0.128.0".to_owned());
        expected.sign_in = Some(r#"{"kind":"signedOut"}"#.to_owned());
        expected.models = Some("[]".to_owned());
        assert_eq!(saved(&store), expected);

        store
            .save_codex_seen(instance, CodexSeen::Quota, None)
            .unwrap();
        expected.quota = None;
        assert_eq!(saved(&store), expected);
    }

    #[test]
    fn too_much_is_refused_and_everything_goes_with_the_account() {
        let mut store = Store::open_in_memory().unwrap();
        let instance = with_codex(&mut store);
        store
            .save_codex_seen(instance, CodexSeen::Version, Some("0.128.0"))
            .unwrap();
        for (what, most) in [
            (CodexSeen::SignIn, 4096),
            (CodexSeen::Quota, 16_384),
            (CodexSeen::Models, 262_144),
        ] {
            store
                .save_codex_seen(instance, what, Some(&"x".repeat(most)))
                .unwrap();
            let more = "x".repeat(most + 1);
            assert!(store.save_codex_seen(instance, what, Some(&more)).is_err());
            // Bytes, not characters.
            let wide = "\u{4e2d}".repeat(most / 2);
            assert!(store.save_codex_seen(instance, what, Some(&wide)).is_err());
        }

        store.delete_instance(instance, false).unwrap();
        assert!(store.codex_accounts().unwrap().is_empty());
        store
            .save_codex_seen(instance, CodexSeen::Version, Some("0.128.0"))
            .unwrap();
        assert!(
            store.codex_accounts().unwrap().is_empty(),
            "nothing for an account that is gone"
        );
    }

    #[test]
    fn a_codex_that_goes_takes_what_was_seen_of_it() {
        let mut store = Store::open_in_memory().unwrap();
        let instance = with_codex(&mut store);
        let version = Some("0.180.0");
        store
            .save_codex_seen(instance, CodexSeen::Version, version)
            .unwrap();
        list_thread(&store, instance);
        let now = Timestamp::from_second(9).unwrap();
        let left = store.set_has_codex(instance, false, now).unwrap();
        assert!(left.has_claude && !left.has_codex);
        assert_eq!(left.updated_at, now);
        // Whoever still held something of it to save comes too late.
        store
            .save_codex_seen(instance, CodexSeen::Version, version)
            .unwrap();
        for _ in 0..2 {
            assert!(store.codex_accounts().unwrap().is_empty());
            assert!(!store.is_codex_thread(instance, THREAD).unwrap());
            store.set_has_codex(instance, true, now).unwrap();
        }
        let unknown = store.set_has_codex(InstanceId::generate(), true, now);
        assert!(matches!(unknown, Err(StoreError::NotFound { .. })));
    }

    #[test]
    fn an_account_keeps_one_of_the_two() {
        let mut store = Store::open_in_memory().unwrap();
        let instance = with_codex(&mut store);
        store
            .conn
            .execute("UPDATE instances SET has_claude = 0", [])
            .unwrap();
        let now = Timestamp::UNIX_EPOCH;
        store.set_has_codex(instance, false, now).unwrap_err();
        assert!(store.instance(instance).unwrap().unwrap().has_codex);
    }

    #[test]
    fn a_thread_is_the_accounts_that_listed_it() {
        let mut store = Store::open_in_memory().unwrap();
        let instance = account(&mut store).id;
        assert!(!store.is_codex_thread(instance, THREAD).unwrap());
        list_thread(&store, instance);
        assert!(store.is_codex_thread(instance, THREAD).unwrap());
        assert!(
            !store
                .is_codex_thread(InstanceId::generate(), THREAD)
                .unwrap()
        );
        store.delete_instance(instance, false).unwrap();
        assert!(!store.is_codex_thread(instance, THREAD).unwrap());
    }
}
