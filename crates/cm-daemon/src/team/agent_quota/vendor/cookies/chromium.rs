//! The Chromium-family browsers (QUOTAS 9.10): where each keeps its profiles, and the rows of a
//! profile's `Cookies` database for the asked sites.

use std::path::{Path, PathBuf};

use rusqlite::Connection;
use zeroize::Zeroizing;

use super::Row;

/// Microseconds from 1601-01-01 to 1970-01-01.
const WINDOWS_EPOCH_OFFSET_MICROS: i64 = 11_644_473_600_000_000;
/// Rows kept per site and store; a site sets a handful.
pub(super) const MAX_ROWS: usize = 256;
const MAX_PROFILES: usize = 64;
const ROWS: &str = "SELECT host_key, name, value, encrypted_value, expires_utc, last_access_utc \
    FROM cookies WHERE host_key = ?1 OR host_key = ?2 OR host_key LIKE ?3 ESCAPE '\\'";

/// In the order they are tried, each by the name of its keychain item (`<name> Safe Storage`,
/// account `<name>`) and its user data folder under the home folder. On Linux, where only the
/// tests run, those of macOS.
#[cfg(not(windows))]
const BROWSERS: &[(&str, &[&str])] = &[
    (
        "Chrome",
        &["Library", "Application Support", "Google", "Chrome"],
    ),
    (
        "Microsoft Edge",
        &["Library", "Application Support", "Microsoft Edge"],
    ),
    (
        "Brave",
        &[
            "Library",
            "Application Support",
            "BraveSoftware",
            "Brave-Browser",
        ],
    ),
    (
        "Arc",
        &["Library", "Application Support", "Arc", "User Data"],
    ),
    ("Vivaldi", &["Library", "Application Support", "Vivaldi"]),
    ("Chromium", &["Library", "Application Support", "Chromium"]),
];
#[cfg(windows)]
const BROWSERS: &[(&str, &[&str])] = &[
    (
        "Chrome",
        &["AppData", "Local", "Google", "Chrome", "User Data"],
    ),
    (
        "Microsoft Edge",
        &["AppData", "Local", "Microsoft", "Edge", "User Data"],
    ),
    (
        "Brave",
        &[
            "AppData",
            "Local",
            "BraveSoftware",
            "Brave-Browser",
            "User Data",
        ],
    ),
    ("Vivaldi", &["AppData", "Local", "Vivaldi", "User Data"]),
    ("Chromium", &["AppData", "Local", "Chromium", "User Data"]),
];

/// A profile's database: Chrome 96 and later keep it under `Network`; macOS long kept the
/// older place.
#[cfg(windows)]
const STORES: [&[&str]; 2] = [&["Network", "Cookies"], &["Cookies"]];
#[cfg(not(windows))]
const STORES: [&[&str]; 2] = [&["Cookies"], &["Network", "Cookies"]];

/// A Chromium-family browser: its name, which also names its keychain item, and its user data
/// folder (`Local State` and the profiles).
#[derive(Debug)]
pub(in super::super) struct Chromium {
    pub(in super::super) name: &'static str,
    pub(in super::super) user_data: PathBuf,
}

pub(super) fn browsers(home: &Path) -> Vec<Chromium> {
    BROWSERS
        .iter()
        .map(|(name, folders)| Chromium {
            name,
            user_data: folders
                .iter()
                .fold(home.to_path_buf(), |path, folder| path.join(folder)),
        })
        .collect()
}

impl Chromium {
    /// `Default`, then `Profile 1`, `Profile 2` … in number order, each with its database.
    pub(super) fn stores(&self) -> Vec<PathBuf> {
        let mut profiles: Vec<(u32, String)> = std::fs::read_dir(&self.user_data)
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter_map(|name| {
                let number = name.strip_prefix("Profile ")?.parse().unwrap_or(u32::MAX);
                Some((number, name))
            })
            .collect();
        profiles.sort();
        profiles.truncate(MAX_PROFILES);
        std::iter::once("Default".to_owned())
            .chain(profiles.into_iter().map(|(_, name)| name))
            .filter_map(|profile| {
                let folder = self.user_data.join(profile);
                STORES
                    .iter()
                    .map(|parts| {
                        parts
                            .iter()
                            .fold(folder.clone(), |path, part| path.join(part))
                    })
                    .find(|store| store.is_file())
            })
            .collect()
    }
}

/// One store's rows of each site, in the order of `sites`, and its `meta` version.
pub(super) struct Rows {
    pub(super) meta_version: i64,
    pub(super) by_site: Vec<Vec<Row>>,
}

pub(super) fn read(connection: &Connection, sites: &[&str]) -> rusqlite::Result<Rows> {
    let meta_version = connection
        .query_row("SELECT value FROM meta WHERE key = 'version'", [], |row| {
            row.get::<_, rusqlite::types::Value>(0)
        })
        .ok()
        .and_then(|value| match value {
            rusqlite::types::Value::Integer(version) => Some(version),
            rusqlite::types::Value::Text(text) => text.trim().parse().ok(),
            _ => None,
        })
        .unwrap_or(0);
    let mut statement = connection.prepare(ROWS)?;
    let mut by_site = Vec::with_capacity(sites.len());
    for site in sites {
        let mut rows = statement.query(super::host_arguments(site))?;
        let mut found = Vec::new();
        while found.len() < MAX_ROWS
            && let Some(row) = rows.next()?
        {
            found.push(Row {
                host: row.get::<_, Option<String>>(0)?.unwrap_or_default(),
                name: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                value: Zeroizing::new(row.get::<_, Option<String>>(2)?.unwrap_or_default()),
                encrypted: Zeroizing::new(row.get::<_, Option<Vec<u8>>>(3)?.unwrap_or_default()),
                expires: seconds(row.get::<_, Option<i64>>(4)?.unwrap_or(0)),
                last_access_ms: milliseconds(row.get::<_, Option<i64>>(5)?.unwrap_or(0)),
            });
        }
        by_site.push(found);
    }
    Ok(Rows {
        meta_version,
        by_site,
    })
}

/// `expires_utc` (µs since 1601, 0 for a session cookie) in Unix seconds.
fn seconds(chrome_micros: i64) -> i64 {
    if chrome_micros <= 0 {
        return 0;
    }
    ((chrome_micros - WINDOWS_EPOCH_OFFSET_MICROS) / 1_000_000).max(1)
}

fn milliseconds(chrome_micros: i64) -> i64 {
    if chrome_micros <= 0 {
        return 0;
    }
    (chrome_micros - WINDOWS_EPOCH_OFFSET_MICROS) / 1000
}

/// Unix seconds as Chrome stores them; for tests that make databases.
#[cfg(test)]
pub(super) fn chrome_time(unix_seconds: i64) -> i64 {
    unix_seconds * 1_000_000 + WINDOWS_EPOCH_OFFSET_MICROS
}
