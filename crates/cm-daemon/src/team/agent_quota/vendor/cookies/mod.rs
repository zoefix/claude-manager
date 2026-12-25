//! A site's session as the user's browsers keep it (QUOTAS 9.10): Chrome, Edge, Brave, Arc
//! (macOS), Vivaldi, Chromium (each profile), then Firefox (each profile of `profiles.ini`).
//! Safari is left out: its cookies need Full Disk Access. Only the site's rows are read, from
//! private copies. Among the profiles with an unexpired cookie for the site, the most recently
//! used one wins, chosen before anything is decrypted, so only that browser's key is asked
//! for. The resulting `Cookie` header is a secret like a token.

mod chromium;
mod copy;
#[cfg_attr(target_os = "linux", allow(dead_code))]
mod crypto;
#[cfg(all(windows, not(test)))]
mod dpapi;
mod firefox;
#[cfg(test)]
pub(super) mod fixtures;
#[cfg(all(target_os = "macos", not(test)))]
mod keychain;
#[cfg(test)]
mod tests;
#[cfg_attr(target_os = "linux", allow(dead_code))]
mod unlock;

use std::cmp::Reverse;
use std::path::Path;

use jiff::Timestamp;
use secrecy::SecretString;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

pub(super) use self::chromium::Chromium;
pub(super) use self::unlock::{CookieKey, Unlock, system as system_unlock};
use super::super::window::Fingerprint;

/// One cookie row: `value` is plain; a Chromium row may carry `encrypted` instead.
pub(super) struct Row {
    host: String,
    name: String,
    value: Zeroizing<String>,
    encrypted: Zeroizing<Vec<u8>>,
    /// Unix seconds; 0 for a session cookie.
    expires: i64,
    /// Unix milliseconds; 0 when unknown.
    last_access_ms: i64,
}

impl Row {
    fn needs_decryption(&self) -> bool {
        self.value.is_empty() && !self.encrypted.is_empty()
    }

    fn is_live(&self, now: i64) -> bool {
        self.expires == 0 || self.expires > now
    }
}

/// A site's `Cookie` header from one browser profile.
pub(super) struct Session {
    /// Its index in the sites asked for.
    pub(super) site: usize,
    pub(super) cookie: SecretString,
}

enum Browser<'a> {
    Chromium(&'a Chromium),
    Firefox,
}

/// One profile's live rows of one site.
struct Candidate<'a> {
    browser: Browser<'a>,
    site: usize,
    rows: Vec<Row>,
    meta_version: i64,
    newest_access_ms: i64,
}

/// The session of the first of `sites` any profile has; `unlock` is asked only for the key of
/// the browser whose values need it. Blocking.
pub(super) fn session(home: &Path, sites: &[&str], unlock: &dyn Unlock) -> Option<Session> {
    let now = Timestamp::now().as_second();
    let browsers = chromium::browsers(home);
    let mut candidates = Vec::new();
    for browser in &browsers {
        for store in browser.stores() {
            let Some(read) =
                copy::read_copy(&store, |connection| chromium::read(connection, sites))
            else {
                continue;
            };
            for (site, rows) in read.by_site.into_iter().enumerate() {
                add(
                    &mut candidates,
                    Browser::Chromium(browser),
                    site,
                    sites[site],
                    rows,
                    read.meta_version,
                    now,
                );
            }
        }
    }
    for store in firefox::stores(home) {
        let Some(by_site) = copy::read_copy(&store, |connection| firefox::read(connection, sites))
        else {
            continue;
        };
        for (site, rows) in by_site.into_iter().enumerate() {
            add(
                &mut candidates,
                Browser::Firefox,
                site,
                sites[site],
                rows,
                0,
                now,
            );
        }
    }
    let mut keys: Vec<(&'static str, Option<CookieKey>)> = Vec::new();
    for site in 0..sites.len() {
        let mut ofsite: Vec<&Candidate<'_>> = candidates
            .iter()
            .filter(|candidate| candidate.site == site)
            .collect();
        // Stable: equal times keep the browser order.
        ofsite.sort_by_key(|candidate| Reverse(candidate.newest_access_ms));
        for candidate in ofsite {
            if let Some(cookie) = header(candidate, unlock, &mut keys) {
                return Some(Session { site, cookie });
            }
        }
    }
    None
}

fn add<'a>(
    candidates: &mut Vec<Candidate<'a>>,
    browser: Browser<'a>,
    site: usize,
    site_name: &str,
    rows: Vec<Row>,
    meta_version: i64,
    now: i64,
) {
    let rows: Vec<Row> = rows
        .into_iter()
        .filter(|row| matches(&row.host, site_name) && row.is_live(now))
        .collect();
    let Some(newest_access_ms) = rows.iter().map(|row| row.last_access_ms).max() else {
        return;
    };
    candidates.push(Candidate {
        browser,
        site,
        rows,
        meta_version,
        newest_access_ms,
    });
}

/// The candidate's header with every value in plain text; `None` when any value cannot be
/// decrypted (`v20`, a refused key), since the session would then be incomplete.
fn header(
    candidate: &Candidate<'_>,
    unlock: &dyn Unlock,
    keys: &mut Vec<(&'static str, Option<CookieKey>)>,
) -> Option<SecretString> {
    let mut key = None;
    if candidate.rows.iter().any(Row::needs_decryption) {
        let Browser::Chromium(browser) = candidate.browser else {
            return None;
        };
        if candidate
            .rows
            .iter()
            .any(|row| row.needs_decryption() && !crypto::is_readable_version(&row.encrypted))
        {
            return None;
        }
        if !keys.iter().any(|(name, _)| *name == browser.name) {
            keys.push((browser.name, unlock.key(browser)));
        }
        key = Some(
            keys.iter()
                .find(|(name, _)| *name == browser.name)?
                .1
                .as_ref()?,
        );
    }
    let mut parts: Vec<(&str, Zeroizing<String>)> = Vec::with_capacity(candidate.rows.len());
    for row in &candidate.rows {
        let value = match key {
            Some(key) if row.needs_decryption() => {
                decrypt(&row.encrypted, key, candidate.meta_version)?
            }
            _ => row.value.clone(),
        };
        if is_sendable(&row.name, &value) {
            parts.push((&row.name, value));
        }
    }
    if parts.is_empty() {
        return None;
    }
    let length = parts
        .iter()
        .map(|(name, value)| name.len() + 1 + value.len())
        .sum::<usize>()
        + 2 * (parts.len() - 1);
    // Sized exactly, so building it leaves no stray copies behind.
    let mut text = String::with_capacity(length);
    for (name, value) in &parts {
        if !text.is_empty() {
            text.push_str("; ");
        }
        text.push_str(name);
        text.push('=');
        text.push_str(value);
    }
    Some(SecretString::from(text))
}

fn decrypt(blob: &[u8], key: &CookieKey, meta_version: i64) -> Option<Zeroizing<String>> {
    match key {
        #[cfg(any(not(windows), test))]
        CookieKey::Cbc(key) => crypto::decrypt_cbc(blob, key, meta_version),
        #[cfg(any(windows, test))]
        CookieKey::Gcm(key) => crypto::decrypt_gcm(blob, key, meta_version),
    }
}

/// `host_key` is the site or one of its subdomains, with or without a leading dot.
fn matches(host: &str, site: &str) -> bool {
    let bare = host.strip_prefix('.').unwrap_or(host);
    bare == site
        || bare
            .strip_suffix(site)
            .is_some_and(|rest| rest.ends_with('.'))
}

/// A name or value that could break the header (a control character, `;`, `=` in a name) is
/// never sent.
fn is_sendable(name: &str, value: &str) -> bool {
    let is_unsafe = |character: char| character.is_control() || character == ';';
    !name.is_empty()
        && !name.contains(|character| is_unsafe(character) || character == '=' || character == ' ')
        && !value.contains(is_unsafe)
}

/// The `WHERE` arguments of a site's rows: the site, `.site`, and any subdomain.
fn host_arguments(site: &str) -> [String; 3] {
    let escaped = site
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    [site.to_owned(), format!(".{site}"), format!("%.{escaped}")]
}

/// What tells the sites' sessions apart: the live rows of `sites` in every store (host, name,
/// expiry and the value as stored, encrypted or not), read from private copies without
/// decrypting anything or asking for a key; `None` when no store has any. Browsers rewrite their
/// stores all the time (last access, other sites' cookies): only these rows count. Blocking.
pub(super) fn fingerprint(home: &Path, sites: &[&str]) -> Option<Fingerprint> {
    let now = Timestamp::now().as_second();
    let mut rows: Vec<Row> = Vec::new();
    for browser in chromium::browsers(home) {
        for store in browser.stores() {
            if let Some(read) =
                copy::read_copy(&store, |connection| chromium::read(connection, sites))
            {
                rows.extend(read.by_site.into_iter().flatten());
            }
        }
    }
    for store in firefox::stores(home) {
        if let Some(by_site) =
            copy::read_copy(&store, |connection| firefox::read(connection, sites))
        {
            rows.extend(by_site.into_iter().flatten());
        }
    }
    // Each row's digest, sorted: the stores' own row order does not matter.
    let mut digests: Vec<[u8; 32]> = rows
        .iter()
        .filter(|row| row.is_live(now) && sites.iter().any(|site| matches(&row.host, site)))
        .map(|row| {
            let mut digest = Sha256::new();
            for part in [row.host.as_bytes(), row.name.as_bytes()] {
                digest.update(part);
                digest.update([0]);
            }
            digest.update(row.expires.to_le_bytes());
            digest.update(row.value.as_bytes());
            digest.update([0]);
            digest.update(row.encrypted.as_slice());
            digest.finalize().into()
        })
        .collect();
    if digests.is_empty() {
        return None;
    }
    digests.sort_unstable();
    Some(Fingerprint::of(&digests.concat()))
}

/// Lets browsers whose keychain item the user refused be asked again.
pub(super) fn forget_refusals() {
    #[cfg(all(target_os = "macos", not(test)))]
    keychain::forget_refusals();
}
