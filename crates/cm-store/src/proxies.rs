use std::num::NonZeroU16;

use cm_model::{Host, Proxy, ProxyId, ProxyName, ProxyProtocol, Slot};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::Store;
use crate::convert::{converted, millis, parsed, parsed_optional, timestamp};
use crate::error::StoreError;

pub(crate) const COLUMNS: &str =
    "id, name, host, port, has_credentials, protocol, detail, front_id, created_at, updated_at";

impl Store {
    /// All proxies but hidden ones, sorted by name.
    pub fn list_proxies(&self) -> Result<Vec<Proxy>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM proxies WHERE hidden = 0 ORDER BY name COLLATE NOCASE"
        ))?;
        let proxies = statement
            .query_map([], proxy_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(proxies)
    }

    /// A proxy that is not hidden; [`Store::any_proxy`] finds hidden ones too.
    pub fn proxy(&self, id: ProxyId) -> Result<Option<Proxy>, StoreError> {
        let proxy = self
            .conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM proxies WHERE id = ?1 AND hidden = 0"),
                [id.to_string()],
                proxy_from_row,
            )
            .optional()?;
        Ok(proxy)
    }

    /// Case-insensitive lookup among the proxies that are not hidden.
    pub fn proxy_by_name(&self, name: &str) -> Result<Option<Proxy>, StoreError> {
        let proxy = self
            .conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM proxies WHERE name = ?1 AND hidden = 0"),
                [name],
                proxy_from_row,
            )
            .optional()?;
        Ok(proxy)
    }

    pub fn create_proxy(&mut self, proxy: &Proxy) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        ensure_name_free(&tx, proxy.name.as_str(), None)?;
        insert(&tx, proxy)?;
        tx.commit()?;
        Ok(())
    }

    pub fn update_proxy(&mut self, proxy: &Proxy) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        ensure_name_free(&tx, proxy.name.as_str(), Some(proxy.id))?;
        if update(&tx, proxy)? == 0 {
            return Err(not_found(proxy.id));
        }
        tx.commit()?;
        Ok(())
    }

    /// Refused with [`StoreError::ProxyInUse`] while any account uses the proxy, with
    /// [`StoreError::ProxyInUseBySshServers`] while an SSH server connects through it, and with
    /// [`StoreError::ProxyInUseByProxies`] while another proxy goes through it.
    pub fn delete_proxy(&mut self, id: ProxyId) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        let (users, commands) = crate::instances::using_proxy(&tx, id)?;
        if !users.is_empty() {
            return Err(StoreError::ProxyInUse { users, commands });
        }
        let servers = crate::ssh_servers::using_proxy(&tx, id)?;
        if !servers.is_empty() {
            return Err(StoreError::ProxyInUseBySshServers { servers });
        }
        let proxies = going_through(&tx, id)?;
        if !proxies.is_empty() {
            return Err(StoreError::ProxyInUseByProxies { proxies });
        }
        if tx.execute(
            "DELETE FROM proxies WHERE id = ?1 AND hidden = 0",
            [id.to_string()],
        )? == 0
        {
            return Err(not_found(id));
        }
        tx.commit()?;
        Ok(())
    }

    /// Slots of the accounts that use the proxy.
    pub fn proxy_users(&self, id: ProxyId) -> Result<Vec<Slot>, StoreError> {
        crate::instances::using_proxy(&self.conn, id).map(|(users, _)| users)
    }
}

/// Saves `proxy` over the one with the same id, or adds it. Its creation time never changes.
/// The proxy it goes through must be there already.
pub(crate) fn upsert(conn: &Connection, proxy: &Proxy) -> Result<(), StoreError> {
    ensure_name_free(conn, proxy.name.as_str(), Some(proxy.id))?;
    // A hidden proxy is never overwritten: its id then fails to insert.
    if update(conn, proxy)? == 0 {
        insert(conn, proxy)?;
    }
    Ok(())
}

fn insert(conn: &Connection, proxy: &Proxy) -> Result<(), StoreError> {
    conn.execute(
        &format!(
            "INSERT INTO proxies ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)"
        ),
        params![
            proxy.id.to_string(),
            proxy.name.as_str(),
            proxy.host.to_string(),
            proxy.port.get(),
            proxy.has_credentials,
            proxy.protocol.as_str(),
            proxy.detail,
            proxy.front_id.map(|front| front.to_string()),
            millis(proxy.created_at),
            millis(proxy.updated_at),
        ],
    )?;
    Ok(())
}

/// Overwrites a proxy that is not hidden; returns how many rows changed.
fn update(conn: &Connection, proxy: &Proxy) -> Result<usize, StoreError> {
    Ok(conn.execute(
        "UPDATE proxies SET name = ?2, host = ?3, port = ?4, has_credentials = ?5, \
         protocol = ?6, detail = ?7, front_id = ?8, updated_at = ?9 \
         WHERE id = ?1 AND hidden = 0",
        params![
            proxy.id.to_string(),
            proxy.name.as_str(),
            proxy.host.to_string(),
            proxy.port.get(),
            proxy.has_credentials,
            proxy.protocol.as_str(),
            proxy.detail,
            proxy.front_id.map(|front| front.to_string()),
            millis(proxy.updated_at),
        ],
    )?)
}

/// Names of the proxies that go through this one first.
pub(crate) fn going_through(conn: &Connection, id: ProxyId) -> Result<Vec<String>, StoreError> {
    let mut statement =
        conn.prepare("SELECT name FROM proxies WHERE front_id = ?1 ORDER BY name COLLATE NOCASE")?;
    let names = statement
        .query_map([id.to_string()], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(names)
}

fn ensure_name_free(
    conn: &Connection,
    name: &str,
    except: Option<ProxyId>,
) -> Result<(), StoreError> {
    let owner = conn
        .query_row("SELECT id FROM proxies WHERE name = ?1", [name], |row| {
            parsed(row, "id", str::parse::<ProxyId>)
        })
        .optional()?;
    match owner {
        Some(owner) if Some(owner) != except => Err(StoreError::NameTaken(name.to_owned())),
        _ => Ok(()),
    }
}

fn not_found(id: ProxyId) -> StoreError {
    StoreError::NotFound {
        what: "proxy",
        id: id.to_string(),
    }
}

pub(crate) fn proxy_from_row(row: &Row<'_>) -> rusqlite::Result<Proxy> {
    Ok(Proxy {
        id: parsed(row, "id", str::parse::<ProxyId>)?,
        name: parsed(row, "name", ProxyName::parse)?,
        host: parsed(row, "host", Host::parse)?,
        port: converted(row, "port", |port: u16| NonZeroU16::try_from(port))?,
        has_credentials: row.get("has_credentials")?,
        protocol: parsed(row, "protocol", |text| {
            ProxyProtocol::parse(text).ok_or(UnknownProtocol)
        })?,
        detail: row.get("detail")?,
        front_id: parsed_optional(row, "front_id", str::parse::<ProxyId>)?,
        created_at: timestamp(row, "created_at")?,
        updated_at: timestamp(row, "updated_at")?,
    })
}

#[derive(Debug, thiserror::Error)]
#[error("unknown proxy protocol")]
struct UnknownProtocol;
