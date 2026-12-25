//! The latest usage readings of the accounts that take tasks (`docs/delegation.md`〈額度〉), kept so that a restart does not hand work straight back to an account
//! whose limit is reached.

use cm_model::InstanceId;
use jiff::Timestamp;
use rusqlite::params;

use crate::Store;
use crate::convert::{millis, optional_timestamp, parsed, timestamp};
use crate::error::StoreError;

/// Longest window kind kept, in bytes.
pub const MAX_QUOTA_KIND_BYTES: usize = 64;

/// One window of one account, as its Claude Code last said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamQuotaRecord {
    pub instance: InstanceId,
    /// Claude Code's name for the window, such as `five_hour` or `seven_day_opus`.
    pub kind: String,
    /// 0–100, when a share was said.
    pub used_percent: Option<u8>,
    pub resets_at: Option<Timestamp>,
    pub is_limited: bool,
    pub observed_at: Timestamp,
}

impl Store {
    /// Every reading kept, by account and then kind.
    pub fn team_quota(&self) -> Result<Vec<TeamQuotaRecord>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT instance_id, kind, used_percent, resets_at, is_limited, observed_at \
             FROM team_quota ORDER BY instance_id, kind",
        )?;
        let rows = statement.query_map([], |row| {
            let used: Option<i64> = row.get("used_percent")?;
            Ok(TeamQuotaRecord {
                instance: parsed(row, "instance_id", str::parse)?,
                kind: row.get("kind")?,
                used_percent: used.and_then(|used| u8::try_from(used.clamp(0, 100)).ok()),
                resets_at: optional_timestamp(row, "resets_at")?,
                is_limited: row.get("is_limited")?,
                observed_at: timestamp(row, "observed_at")?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Keeps `record` in place of the earlier reading of the same window. A kind that is not
    /// 1–64 bytes, or a share over 100, is refused.
    pub fn save_team_quota(&mut self, record: &TeamQuotaRecord) -> Result<(), StoreError> {
        if record.kind.is_empty()
            || record.kind.len() > MAX_QUOTA_KIND_BYTES
            || record.used_percent.is_some_and(|used| used > 100)
        {
            return Err(StoreError::Corrupt("usage reading"));
        }
        self.conn.execute(
            "INSERT INTO team_quota (instance_id, kind, used_percent, resets_at, is_limited, \
             observed_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
             ON CONFLICT (instance_id, kind) DO UPDATE SET used_percent = excluded.used_percent, \
             resets_at = excluded.resets_at, is_limited = excluded.is_limited, \
             observed_at = excluded.observed_at",
            params![
                record.instance.to_string(),
                record.kind,
                record.used_percent,
                record.resets_at.map(millis),
                record.is_limited,
                millis(record.observed_at),
            ],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use cm_model::{Environment, InstanceName, Locale, Resources, Timezone};

    use super::*;
    use crate::NewInstanceRecord;

    fn account() -> (Store, InstanceId) {
        let mut store = Store::open_in_memory().unwrap();
        let id = InstanceId::generate();
        store
            .create_instance(NewInstanceRecord {
                id,
                name: InstanceName::parse("Ultra").unwrap(),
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
        (store, id)
    }

    fn reading(instance: InstanceId, kind: &str, used: Option<u8>) -> TeamQuotaRecord {
        TeamQuotaRecord {
            instance,
            kind: kind.to_owned(),
            used_percent: used,
            resets_at: Some(Timestamp::from_millisecond(1_800_000_000_000).unwrap()),
            is_limited: used == Some(100),
            observed_at: Timestamp::from_millisecond(1_799_000_000_000).unwrap(),
        }
    }

    #[test]
    fn keeps_the_latest_reading_of_each_window() {
        let (mut store, ultra) = account();
        store
            .save_team_quota(&reading(ultra, "five_hour", Some(40)))
            .unwrap();
        store
            .save_team_quota(&reading(ultra, "seven_day", Some(100)))
            .unwrap();
        store
            .save_team_quota(&reading(ultra, "five_hour", Some(55)))
            .unwrap();
        let kept = store.team_quota().unwrap();
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0].kind, "five_hour");
        assert_eq!(kept[0].used_percent, Some(55));
        assert!(kept[1].is_limited);
    }

    #[test]
    fn refuses_unbounded_readings() {
        let (mut store, ultra) = account();
        let long = reading(ultra, &"k".repeat(65), None);
        assert!(store.save_team_quota(&long).is_err());
        let over = reading(ultra, "five_hour", Some(101));
        assert!(store.save_team_quota(&over).is_err());
    }

    #[test]
    fn readings_go_with_their_account() {
        let (mut store, ultra) = account();
        store
            .save_team_quota(&reading(ultra, "five_hour", Some(40)))
            .unwrap();
        store.delete_instance(ultra, false).unwrap();
        assert!(store.team_quota().unwrap().is_empty());
    }
}
