use std::fs;
use std::io::{Read, Write};
use std::path::Path;

use cm_model::{Instance, InstanceId, InstanceName, Proxy, ProxyCredentials, ProxyId, ProxyName};
use cm_platform::SecretStore;
use cm_proxy_link::CoreSpec;
use cm_store::{RestoreRecords, Store};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::desktop_keyring;
use super::error::{ArchiveError, Result, require};
use super::files::{self, Identity};
use super::format::{ArchivedProxy, Manifest};
use crate::free_name::free_name;
use crate::hidden_proxy::{self, HiddenProxy};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    schema: u32,
    account: InstanceId,
    proxy: Option<ProxyId>,
    directory: Identity,
    /// Schema 2 journals of older versions name the account browser key they stored; it is no
    /// longer used, so recovery leaves it where it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    browser_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    browser_key_id: Option<uuid::Uuid>,
    #[serde(default)]
    browser_key_created: bool,
    /// The proxy's address went to the secret store as a hidden proxy. Older journals stored
    /// only its credentials.
    #[serde(default)]
    hidden_proxy: bool,
    /// The proxy is an ordinary one whose node went to the secret store.
    #[serde(default)]
    proxy_core: bool,
    /// The digest of the account keyring's password the copy brought, which goes to the
    /// secret store under the new account; older journals and copies without one leave it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    desktop_keyring: Option<String>,
    /// That password was stored; only then may a rollback remove it.
    #[serde(default, skip_serializing_if = "is_false")]
    desktop_keyring_created: bool,
}

fn is_false(value: &bool) -> bool {
    !value
}

pub(super) struct Applied {
    pub instance: Instance,
    /// The proxy the copy brought, now in the user's list; none when it stays hidden.
    pub proxy: Option<Proxy>,
    pub external_folders: Vec<String>,
}

/// The copy's proxy as it lands here: an ordinary one in the user's list, or, when it was
/// hidden where the copy was made, hidden again (an address once hidden is never shown).
enum Imported {
    Visible {
        row: Proxy,
        credentials: Option<ProxyCredentials>,
        core: Option<CoreSpec>,
    },
    Hidden {
        row: Proxy,
        proxy: HiddenProxy,
    },
}

impl Imported {
    fn row(&self) -> &Proxy {
        match self {
            Self::Visible { row, .. } | Self::Hidden { row, .. } => row,
        }
    }

    fn is_hidden(&self) -> bool {
        matches!(self, Self::Hidden { .. })
    }

    fn has_core(&self) -> bool {
        matches!(self, Self::Visible { core: Some(_), .. })
    }

    /// Writes its secret: credentials or node for a visible proxy, the hidden blob otherwise.
    fn save(&self, secrets: &dyn SecretStore) -> Result<()> {
        match self {
            Self::Visible {
                row,
                credentials,
                core,
            } => {
                if let Some(credentials) = credentials {
                    secrets.set_proxy_credentials(row.id, credentials)?;
                }
                if let Some(core) = core {
                    let json = zeroize::Zeroizing::new(core.as_json().as_bytes().to_vec());
                    secrets.set_proxy_core(row.id, &json)?;
                }
                Ok(())
            }
            Self::Hidden { row, proxy } => hidden_proxy::write(secrets, row.id, proxy)
                .map_err(|_| ArchiveError::Invalid("could not store the hidden proxy")),
        }
    }
}

/// Commits an extracted copy as a new account.
#[cfg(test)]
pub(super) fn apply(
    store: &mut Store,
    secrets: &dyn SecretStore,
    instances: &Path,
    stage: tempfile::TempDir,
    manifest: Manifest,
) -> Result<Applied> {
    apply_for(store, secrets, instances, stage, manifest, Marks::None)
}

/// What is recorded with an imported account, in the same transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Marks<'a> {
    None,
    /// The account came from the company delivery with this id.
    Delivery(&'a str),
    /// The copy came from a file and is watched for a seat its user may not copy
    /// (`crate::seat_copies`); the address the copy named, if any.
    Watch(Option<&'a str>),
}

/// As [`apply`], recording `marks` with the account.
pub(super) fn apply_for(
    store: &mut Store,
    secrets: &dyn SecretStore,
    instances: &Path,
    stage: tempfile::TempDir,
    mut manifest: Manifest,
    marks: Marks<'_>,
) -> Result<Applied> {
    files::directory(instances)?;
    let id = manifest.instance.id;
    let target = instances.join(id.to_string());
    if store.instance(id)?.is_some() || fs::symlink_metadata(&target).is_ok() {
        return Err(ArchiveError::Conflict);
    }
    if manifest.desktop_keyring.is_some() && secrets.desktop_keyring(&id.to_string())?.is_some() {
        return Err(ArchiveError::Conflict);
    }
    let names: Vec<_> = store
        .list_instances()?
        .into_iter()
        .map(|instance| instance.name.as_str().to_lowercase())
        .collect();
    manifest.instance.name =
        InstanceName::kept(&unique_name(manifest.instance.name.as_str(), &names)?)?;
    let slot = store.next_slot()?;
    manifest.instance.slot = slot;
    // Like its service ports, an imported account reaches the LAN only once turned on here.
    manifest.instance.lan_access = false;
    // Its disk is unpacked in the data folder.
    manifest.instance.disk_location = None;
    // What the proxy confirmed where the copy was made counts for nothing here.
    manifest.instance.is_timezone_settled = manifest.instance.follow_proxy_region == Some(false);
    let next_slot = slot
        .next()
        .ok_or(ArchiveError::Invalid("no account slots remain"))?;
    let proxy_names: Vec<_> = store
        .list_proxies()?
        .into_iter()
        .map(|proxy| proxy.name.as_str().to_lowercase())
        .collect();
    let imported = manifest
        .proxy
        .take()
        .map(|archived| imported_proxy(archived, &proxy_names))
        .transpose()?;
    manifest.instance.proxy_id = imported.as_ref().map(|proxy| proxy.row().id);
    if let Some(proxy) = &imported {
        let id = proxy.row().id;
        require(
            store.any_proxy(id)?.is_none()
                && secrets.proxy_credentials(id)?.is_none()
                && secrets.hidden_proxy(id)?.is_none()
                && (!proxy.has_core() || secrets.proxy_core(id)?.is_none()),
            "new proxy UUID already exists",
        )?;
    }
    let source = stage.path().join("account");
    let identity = files::directory_identity(&source)?;
    let mut journal = Journal {
        schema: 1,
        account: id,
        proxy: imported.as_ref().map(|proxy| proxy.row().id),
        directory: identity,
        browser_key: None,
        browser_key_id: None,
        browser_key_created: false,
        hidden_proxy: imported.as_ref().is_some_and(Imported::is_hidden),
        proxy_core: imported.as_ref().is_some_and(Imported::has_core),
        desktop_keyring: manifest
            .desktop_keyring
            .as_ref()
            .map(|password| desktop_keyring::digest(password.as_bytes())),
        desktop_keyring_created: false,
    };
    let existing_ports = store.port_forwards()?;
    require(
        existing_ports.len() + manifest.port_forwards.len() <= 64,
        "too many TCP forwarding rules",
    )?;
    require(
        !manifest
            .port_forwards
            .iter()
            .any(|rule| existing_ports.iter().any(|old| old.id == rule.id)),
        "TCP forwarding rule identity conflict",
    )?;
    let records = RestoreRecords {
        proxies: imported
            .as_ref()
            .map(|proxy| vec![proxy.row().clone()])
            .unwrap_or_default(),
        instances: vec![manifest.instance.clone()],
        folders: Vec::new(),
        port_forwards: manifest
            .port_forwards
            .iter()
            .map(|rule| rule.inactive())
            .collect(),
        next_slot,
        preferences: store.load_preferences()?,
        restored_at: Timestamp::now(),
    };
    let mut staged = store.stage_restore(&records)?;
    if let Some(Imported::Hidden { row, .. }) = &imported {
        staged.hide_proxy(row.id)?;
    }
    match marks {
        Marks::None => {}
        Marks::Delivery(delivery) => staged.manage_account(id, delivery, Timestamp::now())?,
        Marks::Watch(email) => staged.watch_copy(id, email, Timestamp::now())?,
    }
    if manifest.instance.has_codex {
        crate::codex::save_left_behind(&mut staged, id)?;
    }
    let stage = stage.keep();
    write_journal(&stage, &journal)?;
    let outcome = (|| {
        if let Some(password) = &manifest.desktop_keyring {
            secrets.set_desktop_keyring(&id.to_string(), password.as_bytes())?;
            journal.desktop_keyring_created = true;
            replace_journal(&stage, &journal)?;
        }
        if let Some(proxy) = &imported {
            proxy.save(secrets)?;
        }
        files::rename_exclusive(&source, &target)?;
        files::sync_directory(&stage)?;
        files::sync_directory(instances)?;
        staged.commit()?;
        Ok(())
    })();
    if let Err(error) = outcome {
        if store.instance(id)?.is_some() {
            owned_directory(&target, &journal.directory)?;
            return Ok(Applied {
                instance: manifest.instance,
                proxy: visible_row(imported),
                external_folders: Vec::new(),
            });
        }
        // The journal remains durable unless rollback completely succeeds.
        let restored = if fs::symlink_metadata(&target).is_ok() {
            owned_directory(&target, &journal.directory)
                .and_then(|()| files::rename_exclusive(&target, &source))
        } else {
            Ok(())
        };
        let secret = journal
            .proxy
            .map(|proxy| forget_proxy(secrets, proxy, &journal))
            .transpose();
        let desktop_secret = forget_desktop_keyring(secrets, &journal);
        if restored.is_ok() && secret.is_ok() && desktop_secret.is_ok() {
            fs::remove_dir_all(&stage)?;
        }
        return Err(error);
    }
    if let Err(error) = fs::remove_dir_all(&stage).and_then(|()| {
        files::sync_directory(
            stage
                .parent()
                .ok_or_else(|| std::io::Error::other("missing staging parent"))?,
        )
        .map_err(std::io::Error::other)
    }) {
        tracing::warn!(error=%error,"committed account import will finish journal cleanup on restart");
    }
    Ok(Applied {
        instance: manifest.instance,
        proxy: visible_row(imported),
        external_folders: Vec::new(),
    })
}

fn visible_row(imported: Option<Imported>) -> Option<Proxy> {
    match imported {
        Some(Imported::Visible { row, .. }) => Some(row),
        _ => None,
    }
}

/// The archived proxy under a fresh id: hidden when it was hidden where the copy was made,
/// otherwise an ordinary proxy named like it was (renumbered when the name is taken here).
fn imported_proxy(archived: ArchivedProxy, taken: &[String]) -> Result<Imported> {
    let id = ProxyId::generate();
    let core = archived.node()?;
    if archived.hidden {
        let proxy = hidden_of(archived, core)?;
        let row = hidden_proxy::row(id, proxy.credentials.is_some(), Timestamp::now());
        return Ok(Imported::Hidden { row, proxy });
    }
    let ArchivedProxy {
        mut proxy,
        credentials,
        ..
    } = archived;
    // As the store keeps it, so the row clients hear about is the one they read later.
    let now = Timestamp::now();
    let now = Timestamp::from_millisecond(now.as_millisecond()).unwrap_or(now);
    proxy.id = id;
    proxy.name = ProxyName::parse(&unique_name(proxy.name.as_str(), taken)?)?;
    proxy.created_at = now;
    proxy.updated_at = now;
    // Without a node the description stays as it is: an older App leaves out a SOCKS5 server's
    // front node, and with nothing to tell, the server would be dialed directly.
    if let Some(spec) = &core {
        // What runs is the node; the record only describes it.
        let summary = spec.summary();
        proxy.host = summary.host.clone();
        proxy.port = summary.port;
        proxy.detail = summary
            .detail
            .clone()
            .filter(|detail| Proxy::is_valid_detail(detail));
    }
    proxy.has_credentials = credentials.is_some();
    Ok(Imported::Visible {
        row: proxy,
        credentials,
        core,
    })
}

/// The archived proxy as a hidden one: its address and credentials, or its node.
fn hidden_of(archived: ArchivedProxy, core: Option<CoreSpec>) -> Result<HiddenProxy> {
    match core {
        None => Ok(HiddenProxy {
            host: archived.proxy.host,
            port: archived.proxy.port,
            credentials: archived.credentials,
            core: None,
        }),
        Some(spec) => {
            HiddenProxy::with_core(spec).map_err(|_| ArchiveError::Invalid("invalid proxy node"))
        }
    }
}

/// Removes the keyring password an unfinished import stored, if it did.
fn forget_desktop_keyring(secrets: &dyn SecretStore, journal: &Journal) -> Result<()> {
    match (&journal.desktop_keyring, journal.desktop_keyring_created) {
        (Some(expected), true) => desktop_keyring::rollback(secrets, journal.account, expected),
        _ => Ok(()),
    }
}

/// Removes the secrets an import wrote under its fresh proxy id.
fn forget_proxy(
    secrets: &dyn SecretStore,
    proxy: ProxyId,
    journal: &Journal,
) -> std::result::Result<(), cm_platform::SecretError> {
    secrets.delete_proxy_credentials(proxy)?;
    if journal.proxy_core {
        secrets.delete_proxy_core(proxy)?;
    }
    if journal.hidden_proxy {
        secrets.delete_hidden_proxy(proxy)?;
    }
    Ok(())
}

fn unique_name(original: &str, existing: &[String]) -> Result<String> {
    free_name(original, InstanceName::MAX_CHARS, |name| {
        existing.contains(&name.to_lowercase())
    })
    .ok_or(ArchiveError::Conflict)
}

fn write_journal(stage: &Path, journal: &Journal) -> Result<()> {
    let mut file = files::fresh(&stage.join("journal.json"), false)?;
    file.write_all(&serde_json::to_vec(journal)?)?;
    file.sync_all()?;
    files::sync_directory(stage)?;
    files::sync_directory(
        stage
            .parent()
            .ok_or(ArchiveError::Invalid("missing staging parent"))?,
    )
}

fn replace_journal(stage: &Path, journal: &Journal) -> Result<()> {
    files::directory(stage)?;
    let mut file = tempfile::NamedTempFile::new_in(stage)?;
    files::mode(file.as_file(), false)?;
    file.write_all(&serde_json::to_vec(journal)?)?;
    file.as_file().sync_all()?;
    file.persist(stage.join("journal.json"))
        .map_err(|error| error.error)?;
    files::sync_directory(stage)
}

fn owned_directory(path: &Path, expected: &Identity) -> Result<()> {
    files::directory(path)?;
    require(
        files::directory_identity(path)? == *expected,
        "import directory identity changed",
    )
}

pub(super) fn recover(store: &Store, secrets: &dyn SecretStore, data: &Path) -> Result<()> {
    let root = data.join("account-archive-staging");
    if !root.exists() {
        return Ok(());
    }
    files::directory(&root)?;
    files::directory(&data.join("instances"))?;
    let entries = fs::read_dir(&root)?
        .take(1001)
        .collect::<std::io::Result<Vec<_>>>()?;
    require(entries.len() <= 1000, "too many pending account imports")?;
    for entry in entries {
        let path = entry.path();
        files::directory(&path)?;
        require(
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("import-")),
            "unexpected staging directory",
        )?;
        let journal_path = path.join("journal.json");
        if !journal_path.exists() {
            // No publication is possible before a durable journal exists.
            fs::remove_dir_all(&path)?;
            continue;
        }
        let mut file = files::open(&journal_path)?;
        require(file.metadata()?.len() <= 4096, "import journal too large")?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        let journal: Journal = serde_json::from_slice(&bytes)?;
        require(
            (journal.schema == 1
                && journal.browser_key.is_none()
                && journal.browser_key_id.is_none()
                && !journal.browser_key_created)
                || (journal.schema == 2
                    && journal.browser_key.as_ref().is_some_and(|key| {
                        key.len() == 64 && key.bytes().all(|byte| byte.is_ascii_hexdigit())
                    })
                    && journal.browser_key_id.is_some_and(|id| !id.is_nil())),
            "unsupported import journal",
        )?;
        require(
            journal
                .desktop_keyring
                .as_deref()
                .map_or(!journal.desktop_keyring_created, desktop_keyring::is_digest),
            "unsupported import journal",
        )?;
        let target = data.join("instances").join(journal.account.to_string());
        if store.instance(journal.account)?.is_some() {
            owned_directory(&target, &journal.directory)?;
        } else {
            if fs::symlink_metadata(&target).is_ok() {
                owned_directory(&target, &journal.directory)?;
                files::rename_exclusive(&target, &path.join("account"))?;
            }
            if let Some(proxy) = journal.proxy {
                require(
                    store.any_proxy(proxy)?.is_none(),
                    "rollback proxy already exists",
                )?;
                forget_proxy(secrets, proxy, &journal)?;
            }
            forget_desktop_keyring(secrets, &journal)?;
        }
        fs::remove_dir_all(path)?;
    }
    files::sync_directory(&root)
}

#[cfg(test)]
mod tests {
    use cm_model::InstanceName;

    use super::unique_name;

    #[test]
    fn imported_names_renumber_copies_ignoring_case() {
        let existing = ["美国", "美国 (2)", "work (4)"].map(str::to_owned);
        assert_eq!(unique_name("美国 (2)", &existing).unwrap(), "美国 (3)");
        assert_eq!(unique_name("Work (4)", &existing).unwrap(), "Work (2)");
        assert_eq!(unique_name("Work (5)", &existing).unwrap(), "Work (5)");
    }

    #[test]
    fn imported_names_stay_within_the_length_limit() {
        let long = "Y".repeat(InstanceName::MAX_CHARS);
        let copy = format!("{} (2)", "Y".repeat(36));
        let existing = [long.to_lowercase(), copy.to_lowercase()];
        assert_eq!(
            unique_name(&copy, &existing).unwrap(),
            format!("{} (3)", "Y".repeat(36))
        );
    }
}
