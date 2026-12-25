//! Firefox (QUOTAS 9.10): every profile `profiles.ini` names, each with a `cookies.sqlite` whose
//! `moz_cookies` rows hold plain values.

use std::path::{Component, Path, PathBuf};

use rusqlite::Connection;
use zeroize::Zeroizing;

use super::Row;
use super::chromium::MAX_ROWS;

const MAX_INI_BYTES: u64 = 1024 * 1024;
const MAX_PROFILES: usize = 64;
/// Above this, `expiry` is in milliseconds (newer Firefox) rather than seconds.
const MILLISECOND_EXPIRY: i64 = 100_000_000_000;
const ROWS: &str = "SELECT host, name, value, expiry, lastAccessed FROM moz_cookies \
    WHERE host = ?1 OR host = ?2 OR host LIKE ?3 ESCAPE '\\'";

/// On Linux, where only the tests run, that of macOS.
#[cfg(not(windows))]
const ROOT: &[&str] = &["Library", "Application Support", "Firefox"];
#[cfg(windows)]
const ROOT: &[&str] = &["AppData", "Roaming", "Mozilla", "Firefox"];

fn root(home: &Path) -> PathBuf {
    ROOT.iter()
        .fold(home.to_path_buf(), |path, folder| path.join(folder))
}

/// Each profile's `cookies.sqlite` that is there, in `profiles.ini` order. Blocking.
pub(super) fn stores(home: &Path) -> Vec<PathBuf> {
    let root = root(home);
    let Ok(Some(text)) =
        super::super::credential::read_small(&root.join("profiles.ini"), MAX_INI_BYTES)
    else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&text);
    profiles(&text, &root)
        .into_iter()
        .map(|profile| profile.join("cookies.sqlite"))
        .filter(|store| store.is_file())
        .collect()
}

/// Every `[Profile…]` section's `Path`, once each: under `root` unless `IsRelative=0`. A
/// relative path that would leave `root` is ignored.
pub(super) fn profiles(text: &str, root: &Path) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = Vec::new();
    let mut in_profile = false;
    let mut path: Option<&str> = None;
    let mut is_relative = true;
    let mut flush = |in_profile: bool, path: &mut Option<&str>, is_relative: &mut bool| {
        if in_profile
            && let Some(folder) = path.and_then(|path| resolve(path, *is_relative, root))
            && !folders.contains(&folder)
            && folders.len() < MAX_PROFILES
        {
            folders.push(folder);
        }
        *path = None;
        *is_relative = true;
    };
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            flush(in_profile, &mut path, &mut is_relative);
            in_profile = line.starts_with("[Profile");
        } else if let Some((key, value)) = line.split_once('=') {
            match key.trim() {
                "Path" => path = Some(value.trim()),
                "IsRelative" => is_relative = value.trim() != "0",
                _ => {}
            }
        }
    }
    flush(in_profile, &mut path, &mut is_relative);
    folders
}

fn resolve(path: &str, is_relative: bool, root: &Path) -> Option<PathBuf> {
    if path.is_empty() || path.contains('\0') {
        return None;
    }
    if !is_relative {
        let path = PathBuf::from(path);
        return path.is_absolute().then_some(path);
    }
    let mut folder = root.to_path_buf();
    for part in path.split(['/', '\\']).filter(|part| !part.is_empty()) {
        let mut components = Path::new(part).components();
        match (components.next(), components.next()) {
            (Some(Component::Normal(name)), None) => folder.push(name),
            _ => return None,
        }
    }
    Some(folder)
}

pub(super) fn read(connection: &Connection, sites: &[&str]) -> rusqlite::Result<Vec<Vec<Row>>> {
    let mut statement = connection.prepare(ROWS)?;
    let mut by_site = Vec::with_capacity(sites.len());
    for site in sites {
        let mut rows = statement.query(super::host_arguments(site))?;
        let mut found = Vec::new();
        while found.len() < MAX_ROWS
            && let Some(row) = rows.next()?
        {
            let expiry = row.get::<_, Option<i64>>(3)?.unwrap_or(0);
            found.push(Row {
                host: row.get::<_, Option<String>>(0)?.unwrap_or_default(),
                name: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                value: Zeroizing::new(row.get::<_, Option<String>>(2)?.unwrap_or_default()),
                encrypted: Zeroizing::new(Vec::new()),
                expires: if expiry > MILLISECOND_EXPIRY {
                    expiry / 1000
                } else {
                    expiry.max(0)
                },
                last_access_ms: row.get::<_, Option<i64>>(4)?.unwrap_or(0).max(0) / 1000,
            });
        }
        by_site.push(found);
    }
    Ok(by_site)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_ini_names_relative_and_absolute_profiles_and_nothing_outside() {
        let root = Path::new("/home/firefox");
        let text = "[Install4F96D1932A9F858E]\nDefault=Profiles/abc.default-release\n\n\
            [Profile1]\nName=default\nIsRelative=1\nPath=Profiles/xyz.default\n\n\
            [Profile0]\nName=work\nIsRelative=1\nPath=Profiles/abc.default-release\nDefault=1\n\n\
            [Profile2]\nIsRelative=0\nPath=/elsewhere/profile\n\n\
            [Profile3]\nIsRelative=1\nPath=../escape\n\n\
            [Profile4]\nIsRelative=0\nPath=relative/but/says/absolute\n\n\
            [Profile5]\nPath=Profiles/xyz.default\n\n\
            [General]\nPath=Profiles/not-a-profile\n";
        assert_eq!(
            profiles(text, root),
            [
                root.join("Profiles").join("xyz.default"),
                root.join("Profiles").join("abc.default-release"),
                PathBuf::from("/elsewhere/profile"),
            ]
        );
    }
}
