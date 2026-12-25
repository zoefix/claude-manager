use cm_model::{
    BuildPlace, ClaudeEngineSetting, ClaudeVersion, Color, DiskLocationId, Environment,
    HardwareProfile, Instance, InstanceId, InstanceName, Locale, ProxyId, Resources, Slot,
    Timezone,
};
use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::Store;
use crate::convert::{converted, millis, parsed, parsed_optional, timestamp};
use crate::error::StoreError;
use crate::region::{Region, RegionFollow};

pub(crate) const COLUMNS: &str = "id, slot, name, color, proxy_id, timezone, locale, cpus, \
     memory_mib, disk_gib, share_sessions, sort_order, created_at, updated_at, \
     proxy_location_override, sync_host_sessions, hardware, lan_access, claude_options, \
     task_limit, avatar, build_place, claude_version, engine, disk_location_id, region_follow, \
     has_claude, has_codex, region_proxy_id, region_before";

/// An account to create; the store assigns its slot and position.
#[derive(Debug, Clone)]
pub struct NewInstanceRecord {
    pub id: InstanceId,
    pub name: InstanceName,
    /// Defaults to a color picked by slot.
    pub color: Option<Color>,
    pub proxy_id: Option<ProxyId>,
    pub environment: Environment,
    pub resources: Resources,
    /// The machine this account's Linux presents, generated when the account was created.
    pub hardware: HardwareProfile,
    pub share_sessions: bool,
    pub sync_host_sessions: bool,
    /// The Claude Code release to hold the account to; `None` follows the latest.
    pub claude_version: Option<ClaudeVersion>,
    /// The folder its Linux disk goes in; `None` is the data folder.
    pub disk_location: Option<DiskLocationId>,
    /// Of Claude and Codex, at least one.
    pub has_claude: bool,
    pub has_codex: bool,
    pub created_at: Timestamp,
}

impl Store {
    /// All accounts in display order.
    pub fn list_instances(&self) -> Result<Vec<Instance>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM instances ORDER BY sort_order, slot"
        ))?;
        let instances = statement
            .query_map([], instance_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(instances)
    }

    pub fn instance(&self, id: InstanceId) -> Result<Option<Instance>, StoreError> {
        self.instance_where("id = ?1", id.to_string())
    }

    pub fn instance_by_slot(&self, slot: Slot) -> Result<Option<Instance>, StoreError> {
        self.instance_where("slot = ?1", slot.get())
    }

    /// Case-insensitive lookup.
    pub fn instance_by_name(&self, name: &str) -> Result<Option<Instance>, StoreError> {
        self.instance_where("name = ?1", name)
    }

    fn instance_where(
        &self,
        condition: &str,
        value: impl rusqlite::ToSql,
    ) -> Result<Option<Instance>, StoreError> {
        let sql = format!("SELECT {COLUMNS} FROM instances WHERE {condition}");
        let instance = self
            .conn
            .query_row(&sql, [value], instance_from_row)
            .optional()?;
        Ok(instance)
    }

    /// Creates an account with the next slot. Slots are never handed out twice, even after
    /// the account holding one is deleted. Whether it follows its proxy is left undecided, for
    /// [`Store::update_with_region`].
    pub fn create_instance(&mut self, record: NewInstanceRecord) -> Result<Instance, StoreError> {
        let tx = self.conn.transaction()?;
        ensure_name_free(&tx, record.name.as_str(), None)?;
        let slot = next_slot(&tx)?;
        let following = slot.next().ok_or(StoreError::SlotsExhausted)?;
        tx.execute(
            "UPDATE meta SET value = ?1 WHERE key = 'next_slot'",
            [following.get().to_string()],
        )?;
        let sort_order: u32 = tx.query_row(
            "SELECT COALESCE(MAX(sort_order) + 1, 0) FROM instances",
            [],
            |row| row.get(0),
        )?;
        let instance = Instance {
            id: record.id,
            slot,
            name: record.name,
            color: record.color.unwrap_or_else(|| Color::for_slot(slot)),
            proxy_id: record.proxy_id,
            environment: record.environment,
            resources: record.resources,
            hardware: record.hardware,
            proxy_location_override: None,
            follow_proxy_region: None,
            is_timezone_settled: false,
            share_sessions: record.share_sessions,
            sync_host_sessions: record.sync_host_sessions,
            lan_access: false,
            claude_options: cm_model::tidy_launch_options(
                cm_model::NEW_ACCOUNT_LAUNCH_OPTIONS
                    .iter()
                    .map(|id| (*id).to_owned()),
            ),
            task_limit: None,
            build_place: BuildPlace::default(),
            claude_version: record.claude_version,
            engine: ClaudeEngineSetting::default(),
            has_claude: record.has_claude,
            has_codex: record.has_codex,
            avatar: None,
            disk_location: record.disk_location,
            sort_order,
            created_at: record.created_at,
            updated_at: record.created_at,
        };
        insert(&tx, &instance)?;
        tx.commit()?;
        Ok(instance)
    }

    /// Saves every changeable field of an existing account. The slot and creation time never
    /// change, the disk's location only when the disk moves (`disk_moves.rs`), and only
    /// [`Store::update_with_region`] changes how it goes with its proxy.
    pub fn update_instance(&mut self, instance: &Instance) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        update(&tx, instance)?;
        tx.commit()?;
        Ok(())
    }

    /// Deletes an account and its folder access in one transaction, with its old tasks and its
    /// place in every team (team tasks stay). With
    /// `delete_unused_proxy`, its proxy goes too when no other account, SSH server or proxy
    /// uses it; the deleted proxy's id is returned.
    pub fn delete_instance(
        &mut self,
        id: InstanceId,
        delete_unused_proxy: bool,
    ) -> Result<Option<ProxyId>, StoreError> {
        let tx = self.conn.transaction()?;
        let proxy_id = tx
            .query_row(
                "SELECT proxy_id FROM instances WHERE id = ?1",
                [id.to_string()],
                |row| parsed_optional(row, "proxy_id", str::parse::<ProxyId>),
            )
            .optional()?
            .ok_or_else(|| not_found(id))?;
        // A hidden proxy came with the account and nothing else may use it, so it goes too.
        let is_hidden = match proxy_id {
            Some(proxy_id) => crate::managed::is_hidden(&tx, proxy_id)?,
            None => false,
        };
        crate::teams::forget_account(&tx, id)?;
        tx.execute("DELETE FROM instances WHERE id = ?1", [id.to_string()])?;
        let mut deleted_proxy = None;
        if (delete_unused_proxy || is_hidden)
            && let Some(proxy_id) = proxy_id
        {
            let users: u32 = tx.query_row(
                "SELECT (SELECT count(*) FROM instances WHERE proxy_id = ?1) \
                 + (SELECT count(*) FROM ssh_servers WHERE proxy_id = ?1) \
                 + (SELECT count(*) FROM proxies WHERE front_id = ?1)",
                [proxy_id.to_string()],
                |row| row.get(0),
            )?;
            if users == 0 {
                tx.execute("DELETE FROM proxies WHERE id = ?1", [proxy_id.to_string()])?;
                deleted_proxy = Some(proxy_id);
            }
        }
        tx.commit()?;
        Ok(deleted_proxy)
    }

    /// The slot the next account will get.
    pub fn next_slot(&self) -> Result<Slot, StoreError> {
        next_slot(&self.conn)
    }

    /// Records whether the account has Claude, and answers the account as it is then. How its
    /// Claude is set up stays on record without one, for when it comes back.
    pub fn set_has_claude(
        &mut self,
        id: InstanceId,
        has_claude: bool,
        now: Timestamp,
    ) -> Result<Instance, StoreError> {
        let changed = self.conn.execute(
            "UPDATE instances SET has_claude = ?2, updated_at = ?3 WHERE id = ?1",
            params![id.to_string(), has_claude, millis(now)],
        )?;
        if changed == 0 {
            return Err(not_found(id));
        }
        self.instance(id)?.ok_or_else(|| not_found(id))
    }

    /// Records the version of the account's picture, or that it has none. Nothing else
    /// writes it: saving an account's settings or restoring them keeps the one it has.
    pub fn set_instance_avatar(
        &mut self,
        id: InstanceId,
        version: Option<&str>,
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE instances SET avatar = ?2 WHERE id = ?1",
            params![id.to_string(), version],
        )?;
        if changed == 0 {
            return Err(not_found(id));
        }
        Ok(())
    }
}

/// [`Store::update_instance`] as a part of a larger change.
pub(crate) fn update(conn: &Connection, instance: &Instance) -> Result<(), StoreError> {
    ensure_name_free(conn, instance.name.as_str(), Some(instance.id))?;
    let changed = conn.execute(
        "UPDATE instances SET name = ?2, color = ?3, proxy_id = ?4, timezone = ?5, \
         locale = ?6, cpus = ?7, memory_mib = ?8, disk_gib = ?9, share_sessions = ?10, \
         sort_order = ?11, updated_at = ?12, proxy_location_override = ?13, \
         sync_host_sessions = ?14, hardware = ?15, lan_access = ?16, claude_options = ?17, \
         task_limit = ?18, build_place = ?19, claude_version = ?20, engine = ?21, \
         has_claude = ?22, has_codex = ?23 WHERE id = ?1",
        params![
            instance.id.to_string(),
            instance.name.as_str(),
            instance.color.as_str(),
            instance.proxy_id.map(|id| id.to_string()),
            instance.environment.timezone.as_str(),
            instance.environment.locale.as_str(),
            instance.resources.cpus,
            instance.resources.memory_mib,
            instance.resources.disk_gib,
            instance.share_sessions,
            instance.sort_order,
            millis(instance.updated_at),
            location_override(instance),
            instance.sync_host_sessions,
            crate::hardware::encode(&instance.hardware),
            instance.lan_access,
            encode_options(&instance.claude_options),
            task_limit(instance),
            instance.build_place.as_str(),
            claude_version(instance),
            instance.engine.as_str(),
            instance.has_claude,
            instance.has_codex,
        ],
    )?;
    if changed == 0 {
        return Err(not_found(instance.id));
    }
    Ok(())
}

/// Saves `instance` over the account with the same id, or adds it with its slot. An existing
/// account keeps its slot and creation time, and its disk stays where it is and never shrinks.
/// What was said of its time zone comes along, but it has to be confirmed again.
pub(crate) fn upsert(conn: &Connection, instance: &Instance) -> Result<(), StoreError> {
    ensure_name_free(conn, instance.name.as_str(), Some(instance.id))?;
    let changed = conn.execute(
        "UPDATE instances SET name = ?2, color = ?3, proxy_id = ?4, timezone = ?5, \
         locale = ?6, cpus = ?7, memory_mib = ?8, disk_gib = MAX(disk_gib, ?9), \
         share_sessions = ?10, sort_order = ?11, updated_at = ?12, \
         proxy_location_override = ?13, sync_host_sessions = ?14, hardware = ?15, \
         lan_access = ?16, claude_options = ?17, task_limit = ?18, build_place = ?19, \
         claude_version = ?20, engine = ?21, region_follow = ?22, has_claude = ?23, \
         has_codex = ?24, region_proxy_id = NULL, region_before = NULL WHERE id = ?1",
        params![
            instance.id.to_string(),
            instance.name.as_str(),
            instance.color.as_str(),
            instance.proxy_id.map(|id| id.to_string()),
            instance.environment.timezone.as_str(),
            instance.environment.locale.as_str(),
            instance.resources.cpus,
            instance.resources.memory_mib,
            instance.resources.disk_gib,
            instance.share_sessions,
            instance.sort_order,
            millis(instance.updated_at),
            location_override(instance),
            instance.sync_host_sessions,
            crate::hardware::encode(&instance.hardware),
            instance.lan_access,
            encode_options(&instance.claude_options),
            task_limit(instance),
            instance.build_place.as_str(),
            claude_version(instance),
            instance.engine.as_str(),
            RegionFollow::said(instance.follow_proxy_region).as_str(),
            instance.has_claude,
            instance.has_codex,
        ],
    )?;
    if changed == 0 {
        insert(conn, instance)?;
    }
    Ok(())
}

/// Raises the next slot to `slot`; it never goes down.
pub(crate) fn raise_next_slot(conn: &Connection, slot: Slot) -> Result<(), StoreError> {
    if slot > next_slot(conn)? {
        conn.execute(
            "UPDATE meta SET value = ?1 WHERE key = 'next_slot'",
            [slot.get().to_string()],
        )?;
    }
    Ok(())
}

fn insert(conn: &Connection, instance: &Instance) -> Result<(), StoreError> {
    conn.execute(
        &format!(
            "INSERT INTO instances ({COLUMNS}) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, \
             ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, NULL, NULL)"
        ),
        params![
            instance.id.to_string(),
            instance.slot.get(),
            instance.name.as_str(),
            instance.color.as_str(),
            instance.proxy_id.map(|id| id.to_string()),
            instance.environment.timezone.as_str(),
            instance.environment.locale.as_str(),
            instance.resources.cpus,
            instance.resources.memory_mib,
            instance.resources.disk_gib,
            instance.share_sessions,
            instance.sort_order,
            millis(instance.created_at),
            millis(instance.updated_at),
            location_override(instance),
            instance.sync_host_sessions,
            crate::hardware::encode(&instance.hardware),
            instance.lan_access,
            encode_options(&instance.claude_options),
            task_limit(instance),
            instance.avatar,
            instance.build_place.as_str(),
            claude_version(instance),
            instance.engine.as_str(),
            instance.disk_location.map(|id| id.to_string()),
            RegionFollow::said(instance.follow_proxy_region).as_str(),
            instance.has_claude,
            instance.has_codex,
        ],
    )?;
    Ok(())
}

fn location_override(instance: &Instance) -> Option<String> {
    instance
        .proxy_location_override
        .as_ref()
        .map(|value| serde_json::to_string(value).expect("a location correction always serializes"))
}

/// A limit out of range (from a copy or a backup) is written as automatic rather than refused.
fn task_limit(instance: &Instance) -> Option<u32> {
    instance
        .task_limit
        .filter(|limit| cm_model::is_task_limit(*limit))
}

fn claude_version(instance: &Instance) -> Option<String> {
    instance.claude_version.map(|version| version.to_string())
}

/// The format alone: a pin chosen when the minimum was lower stays as it is. The column's
/// `CHECK` keeps anything else out; should something else be there, the account follows the
/// latest rather than failing as a whole.
fn decode_claude_version(text: Option<String>) -> Option<ClaudeVersion> {
    text.and_then(|text| ClaudeVersion::read(&text).ok())
}

/// Written tidy, so a list that came from a copy or a backup cannot hold junk.
fn encode_options(ids: &[String]) -> String {
    serde_json::to_string(&cm_model::tidy_launch_options(ids.iter().cloned()))
        .expect("a list of ids always serializes")
}

/// Entries that are not well-formed ids are dropped rather than failing the whole account.
fn decode_options(text: &str) -> Result<Vec<String>, StoreError> {
    let values: Vec<serde_json::Value> =
        serde_json::from_str(text).map_err(|_| StoreError::Corrupt("claude options"))?;
    Ok(cm_model::tidy_launch_options(
        values.into_iter().filter_map(|value| match value {
            serde_json::Value::String(id) => Some(id),
            _ => None,
        }),
    ))
}

fn next_slot(conn: &Connection) -> Result<Slot, StoreError> {
    let number = conn.query_row(
        "SELECT value FROM meta WHERE key = 'next_slot'",
        [],
        |row| parsed(row, "value", str::parse::<u32>),
    )?;
    Slot::new(number).ok_or(StoreError::Corrupt("meta.next_slot"))
}

fn ensure_name_free(
    conn: &Connection,
    name: &str,
    except: Option<InstanceId>,
) -> Result<(), StoreError> {
    let owner = conn
        .query_row("SELECT id FROM instances WHERE name = ?1", [name], |row| {
            parsed(row, "id", str::parse::<InstanceId>)
        })
        .optional()?;
    match owner {
        Some(owner) if Some(owner) != except => Err(StoreError::NameTaken(name.to_owned())),
        _ => Ok(()),
    }
}

/// The accounts that use the proxy, by slot: their slots and their commands.
pub(crate) fn using_proxy(
    conn: &Connection,
    id: ProxyId,
) -> Result<(Vec<Slot>, Vec<String>), StoreError> {
    let sql = format!("SELECT {COLUMNS} FROM instances WHERE proxy_id = ?1 ORDER BY slot");
    let mut statement = conn.prepare(&sql)?;
    let users = statement
        .query_map([id.to_string()], instance_from_row)?
        .map(|account| account.map(|account| (account.slot, account.command())))
        .collect::<Result<_, _>>()?;
    Ok(users)
}

pub(crate) fn not_found(id: InstanceId) -> StoreError {
    StoreError::NotFound {
        what: "account",
        id: id.to_string(),
    }
}

pub(crate) fn instance_from_row(row: &Row<'_>) -> rusqlite::Result<Instance> {
    let proxy_id = parsed_optional(row, "proxy_id", str::parse::<ProxyId>)?;
    let region = Region::from_row(row)?;
    Ok(Instance {
        id: parsed(row, "id", str::parse::<InstanceId>)?,
        slot: converted(row, "slot", <Slot as TryFrom<u32>>::try_from)?,
        name: parsed(row, "name", InstanceName::kept)?,
        color: parsed(row, "color", str::parse::<Color>)?,
        proxy_id,
        environment: Environment {
            timezone: parsed(row, "timezone", Timezone::parse)?,
            locale: parsed(row, "locale", Locale::parse)?,
        },
        resources: Resources {
            cpus: row.get("cpus")?,
            memory_mib: row.get("memory_mib")?,
            disk_gib: row.get("disk_gib")?,
        },
        hardware: crate::hardware::decode(&row.get::<_, String>("hardware")?)
            .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(16, 0))?,
        proxy_location_override: parsed_optional(row, "proxy_location_override", |json| {
            serde_json::from_str::<cm_model::ProxyLocationOverride>(json)
        })?,
        follow_proxy_region: region.follow.shown(),
        is_timezone_settled: region.settles(proxy_id),
        share_sessions: row.get("share_sessions")?,
        sync_host_sessions: row.get("sync_host_sessions")?,
        lan_access: row.get("lan_access")?,
        claude_options: decode_options(&row.get::<_, String>("claude_options")?)
            .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(19, 0))?,
        task_limit: row
            .get::<_, Option<u32>>("task_limit")?
            .filter(|limit| cm_model::is_task_limit(*limit)),
        build_place: parsed(row, "build_place", str::parse::<BuildPlace>)?,
        claude_version: decode_claude_version(row.get("claude_version")?),
        engine: parsed(row, "engine", str::parse::<ClaudeEngineSetting>)?,
        has_claude: row.get("has_claude")?,
        has_codex: row.get("has_codex")?,
        avatar: row.get("avatar")?,
        disk_location: parsed_optional(row, "disk_location_id", str::parse::<DiskLocationId>)?,
        sort_order: row.get("sort_order")?,
        created_at: timestamp(row, "created_at")?,
        updated_at: timestamp(row, "updated_at")?,
    })
}
