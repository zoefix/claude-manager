//! What a backup holds: versioned JSON, encrypted as a whole.
//!
//! ```json
//! {"format":"cm-backup","version":1,"createdAt":"…","appVersion":"0.1.0",
//!  "instances":[…],"proxies":[…],"folders":[{"path":"…","accounts":["…"],"readOnly":["…"]}],
//!  "preferences":{…},"nextSlot":4}
//! ```
//!
//! Version 2 is version 1 with proxies that are not SOCKS5 (`protocol`, `detail` and the
//! Xray node as `core`). Version 3 is version 2 with SOCKS5 servers behind a front node, which
//! have a `detail` and a `core` too. Version 4 is version 3 with proxies that go through another
//! one of the backup first (`front`, its id). Version 5 is version 4 with accounts that have
//! Codex alone (`hasClaude`). A backup is the first version that can hold its proxies and
//! accounts, so older Apps read all they can run; they refuse a newer one rather than dial its
//! proxies the wrong way, or give an account with Codex alone a Claude nobody wants. A SOCKS5
//! server with a `detail` but no `core` comes from an older App that did not know its front node:
//! it is restored like that, and refused when it is used.

use std::collections::BTreeMap;
use std::num::NonZeroU16;

use cm_model::ProxyProtocol;
use cm_model::{
    Color, HardwareProfile, Host, Instance, InstanceId, InstanceName, Locale, Preferences, Proxy,
    ProxyCredentials, ProxyId, ProxyName, Resources, Slot, Timezone,
};
use cm_proto::{BackupAccount, BackupSummary};
use cm_proxy_link::CoreSpec;
use cm_store::FolderRecord;
use jiff::Timestamp;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};
use zeroize::Zeroizing;

use super::error::{BackupError, Damage};

pub(super) const FORMAT: &str = "cm-backup";
/// The newest version this App reads and writes.
pub(super) const VERSION: u32 = CODEX_ALONE_VERSION;
/// The first version with accounts that have Codex alone.
const CODEX_ALONE_VERSION: u32 = 5;
/// The first version with proxies that go through another one first.
const FRONT_PROXY_VERSION: u32 = 4;
/// The first version with SOCKS5 servers behind a front node.
const FRONT_NODE_VERSION: u32 = 3;
/// The first version with proxies that are not SOCKS5.
const NODE_VERSION: u32 = 2;
/// Holds only SOCKS5 servers that the network gateway dials itself.
const SOCKS_VERSION: u32 = 1;
/// Preferences that describe this Mac rather than the user's choices; never backed up. The
/// wallpaper's picture stays on this computer, and so does how it is shown; the folder for new
/// accounts' disks is on one of its disks.
pub(super) const MACHINE_PREFERENCES: &[&str] =
    &["shortcuts", "wallpaper", "newAccountDiskLocation"];
/// Room for any real backup, so encoding never reallocates and leaves copies of passwords.
const ENCODE_CAPACITY: usize = 256 * 1024;
/// Characters of an unknown format name kept for messages.
const MAX_FORMAT_CHARS: usize = 32;

/// The stored configuration, read in one go.
#[derive(Debug, Clone)]
pub(super) struct Settings {
    pub(super) instances: Vec<Instance>,
    pub(super) proxies: Vec<Proxy>,
    pub(super) folders: Vec<FolderRecord>,
    pub(super) port_forwards: Vec<cm_store::PortForwardRecord>,
    pub(super) next_slot: Slot,
    pub(super) preferences: Preferences,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Payload {
    pub(super) format: String,
    pub(super) version: u32,
    pub(super) created_at: Timestamp,
    pub(super) app_version: String,
    pub(super) instances: Vec<BackupInstance>,
    pub(super) proxies: Vec<BackupProxy>,
    pub(super) folders: Vec<BackupFolder>,
    #[serde(default)]
    pub(super) port_forwards: Vec<crate::port_forward::archive::SavedPortForward>,
    /// Top-level preference keys, as stored, without the machine-specific ones.
    pub(super) preferences: Map<String, Value>,
    pub(super) next_slot: Slot,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BackupInstance {
    pub(super) id: InstanceId,
    pub(super) slot: Slot,
    pub(super) name: InstanceName,
    pub(super) color: Color,
    pub(super) proxy_id: Option<ProxyId>,
    pub(super) timezone: Timezone,
    pub(super) locale: Locale,
    pub(super) resources: Resources,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) hardware: Option<HardwareProfile>,
    #[serde(default)]
    pub(super) proxy_location_override: Option<cm_model::ProxyLocationOverride>,
    /// Whether the time zone and the language follow the proxy, as the person said; left out when
    /// nobody did, so older backups read like that. What the proxy confirmed is never backed up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) follow_proxy_region: Option<bool>,
    pub(super) share_sessions: bool,
    #[serde(default)]
    pub(super) sync_host_sessions: bool,
    /// Left out when empty, so backups without any read as before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) claude_options: Vec<String>,
    /// Left out when automatic, so backups from before read as automatic.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) task_limit: Option<u32>,
    /// Left out for this computer, the default, so older backups read as before.
    #[serde(default, skip_serializing_if = "is_default_place")]
    pub(super) build_place: cm_model::BuildPlace,
    /// The Claude Code release the account is held to; left out for the latest, so older
    /// backups read as the latest. Text, so a malformed value restores as the latest rather than
    /// spoiling the backup; only the format is checked, never the minimum.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) claude_version: Option<String>,
    /// Left out for 自動, the default, so older backups read as before.
    #[serde(default, skip_serializing_if = "is_auto_engine")]
    pub(super) engine: cm_model::ClaudeEngineSetting,
    /// Whether the account has Claude; left out when it does, as all did in older backups.
    #[serde(default = "has_it", skip_serializing_if = "is_had")]
    pub(super) has_claude: bool,
    /// Whether the account has OpenAI's Codex; left out when it does not.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) has_codex: bool,
    /// The account's picture, base64 of its PNG; left out when it has none or it did not fit
    /// (`avatars::BUDGET`). Older Apps read past it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) avatar_image: Option<String>,
    pub(super) sort_order: u32,
    pub(super) created_at: Timestamp,
    pub(super) updated_at: Timestamp,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BackupProxy {
    pub(super) id: ProxyId,
    pub(super) name: ProxyName,
    pub(super) host: Host,
    pub(super) port: NonZeroU16,
    /// From the Keychain.
    pub(super) credentials: Option<ProxyCredentials>,
    #[serde(default, skip_serializing_if = "is_socks5")]
    pub(super) protocol: ProxyProtocol,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) detail: Option<String>,
    /// The Xray node of a proxy that is not SOCKS5 (version 2) or of a SOCKS5 server behind a
    /// front node (version 3), from the Keychain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) core: Option<BackupCore>,
    /// The proxy of this backup that connections go through first (version 4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) front: Option<ProxyId>,
    pub(super) created_at: Timestamp,
    pub(super) updated_at: Timestamp,
}

impl BackupProxy {
    /// The first version that can hold this proxy.
    pub(super) fn needed_version(&self) -> u32 {
        if self.front.is_some() {
            return FRONT_PROXY_VERSION;
        }
        match (self.protocol.is_native(), self.core.is_some()) {
            (true, false) => SOCKS_VERSION,
            (false, _) => NODE_VERSION,
            (true, true) => FRONT_NODE_VERSION,
        }
    }
}

impl BackupInstance {
    /// The first version that can hold this account.
    pub(super) fn needed_version(&self) -> u32 {
        if self.has_claude {
            SOCKS_VERSION
        } else {
            CODEX_ALONE_VERSION
        }
    }
}

fn has_it() -> bool {
    true
}

fn is_had(has: &bool) -> bool {
    *has
}

fn is_auto_engine(engine: &cm_model::ClaudeEngineSetting) -> bool {
    *engine == cm_model::ClaudeEngineSetting::Auto
}

fn is_default_place(place: &cm_model::BuildPlace) -> bool {
    *place == cm_model::BuildPlace::default()
}

fn is_socks5(protocol: &ProxyProtocol) -> bool {
    protocol.is_native()
}

/// A node's compact JSON, wiped when dropped.
#[derive(Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct BackupCore(String);

impl BackupCore {
    pub(super) fn new(spec: &CoreSpec) -> Self {
        Self(spec.as_json().to_owned())
    }

    /// The node, checked again as anything read from a file is.
    pub(super) fn spec(&self) -> Result<CoreSpec, BackupError> {
        CoreSpec::from_json(&self.0)
            .map_err(|_| BackupError::invalid("a proxy server's settings are invalid"))
    }

    /// Whether this is a node of `protocol`. One of SOCKS5 always describes itself, since
    /// without a description it would pass for a server that is dialed directly.
    pub(super) fn is_node_of(&self, protocol: ProxyProtocol) -> Result<bool, BackupError> {
        let spec = self.spec()?;
        let summary = spec.summary();
        Ok(summary.protocol == protocol && (!protocol.is_native() || summary.detail.is_some()))
    }
}

impl std::fmt::Debug for BackupCore {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("BackupCore(<redacted>)")
    }
}

impl Drop for BackupCore {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.0);
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BackupFolder {
    /// Canonical path on the Mac the backup was made on.
    pub(super) path: String,
    pub(super) accounts: Vec<InstanceId>,
    /// The accounts of `accounts` that only read the folder. Older backups leave it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) read_only: Option<Vec<InstanceId>>,
    /// From backups made while a folder could have only one writer: that account, or
    /// `Some(None)` when none could change the folder. `None` when the field is left out.
    #[serde(default, deserialize_with = "present", skip_serializing)]
    pub(super) writer: Option<Option<InstanceId>>,
}

impl BackupFolder {
    /// The accounts that only read the folder, however old the backup is.
    pub(super) fn read_only(&self) -> Vec<InstanceId> {
        match (&self.read_only, self.writer) {
            (Some(read_only), _) => read_only.clone(),
            (None, Some(writer)) => self
                .accounts
                .iter()
                .copied()
                .filter(|account| Some(*account) != writer)
                .collect(),
            // Backups from before folders had a single writer don't say: a folder of one
            // account lets it write, and one of several stays read-only for all until the user
            // decides, rather than guessing.
            (None, None) if self.accounts.len() == 1 => Vec::new(),
            (None, None) => self.accounts.clone(),
        }
    }
}

/// Tells a field set to `null` (`Some(None)`) from one left out (`None`).
fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

/// Just enough to tell which reader a backup needs.
#[derive(Deserialize)]
struct Header {
    format: String,
    version: u32,
}

impl Payload {
    /// A backup of `settings`, with the credentials of the proxies that have them and the
    /// nodes of those that run in Xray.
    pub(super) fn new(
        settings: Settings,
        mut credentials: BTreeMap<ProxyId, ProxyCredentials>,
        mut cores: BTreeMap<ProxyId, CoreSpec>,
        created_at: Timestamp,
    ) -> Result<Self, BackupError> {
        let Value::Object(mut preferences) =
            serde_json::to_value(&settings.preferences).map_err(BackupError::Encode)?
        else {
            return Err(BackupError::invalid("the preferences are not an object"));
        };
        preferences.retain(|key, _| !MACHINE_PREFERENCES.contains(&key.as_str()));
        let proxies: Vec<BackupProxy> = settings
            .proxies
            .into_iter()
            .map(|proxy| BackupProxy {
                credentials: credentials.remove(&proxy.id),
                core: cores.remove(&proxy.id).map(|spec| BackupCore::new(&spec)),
                id: proxy.id,
                name: proxy.name,
                host: proxy.host,
                port: proxy.port,
                protocol: proxy.protocol,
                detail: proxy.detail,
                front: proxy.front_id,
                created_at: proxy.created_at,
                updated_at: proxy.updated_at,
            })
            .collect();
        let instances: Vec<BackupInstance> =
            settings.instances.into_iter().map(Into::into).collect();
        let accounts = instances.iter().map(BackupInstance::needed_version);
        Ok(Self {
            format: FORMAT.to_owned(),
            version: proxies
                .iter()
                .map(BackupProxy::needed_version)
                .chain(accounts)
                .max()
                .unwrap_or(SOCKS_VERSION),
            created_at,
            app_version: cm_proto::VERSION.to_owned(),
            instances,
            proxies,
            folders: settings
                .folders
                .into_iter()
                .map(|record| BackupFolder {
                    path: record.folder.path,
                    accounts: record.instances,
                    read_only: Some(record.read_only),
                    writer: None,
                })
                .collect(),
            port_forwards: settings.port_forwards.into_iter().map(Into::into).collect(),
            preferences,
            next_slot: settings.next_slot,
        })
    }

    pub(super) fn summary(&self) -> BackupSummary {
        let mut accounts: Vec<BackupAccount> = self
            .instances
            .iter()
            .map(|instance| BackupAccount {
                name: instance.name.clone(),
                slot: instance.slot,
                proxy_name: instance
                    .proxy_id
                    .and_then(|id| self.proxies.iter().find(|proxy| proxy.id == id))
                    .map(|proxy| proxy.name.clone()),
                has_claude: instance.has_claude,
                has_codex: instance.has_codex,
            })
            .collect();
        accounts.sort_by_key(|account| account.slot);
        BackupSummary {
            created_at: self.created_at,
            app_version: self.app_version.clone(),
            accounts,
            proxies: count(self.proxies.len()),
            folders: count(self.folders.len()),
            has_credentials: self.proxies.iter().any(|proxy| proxy.credentials.is_some()),
        }
    }

    /// The backed-up preferences laid over `current`. What describes this Mac is kept.
    pub(super) fn preferences_over(
        &self,
        current: &Preferences,
    ) -> Result<Preferences, BackupError> {
        let Value::Object(mut merged) =
            serde_json::to_value(current).map_err(BackupError::Encode)?
        else {
            return Err(BackupError::invalid("the preferences are not an object"));
        };
        for (key, value) in &self.preferences {
            if !MACHINE_PREFERENCES.contains(&key.as_str()) {
                merged.insert(key.clone(), value.clone());
            }
        }
        let mut preferences: Preferences = serde_json::from_value(Value::Object(merged))
            .map_err(|error| BackupError::Corrupt(Damage::Preferences(error)))?;
        preferences.shortcuts = current.shortcuts.clone();
        preferences.wallpaper = current.wallpaper.clone();
        preferences.new_account_disk_location = current.new_account_disk_location;
        preferences
            .validate()
            .map_err(BackupError::rule("a preference is out of range"))?;
        Ok(preferences)
    }
}

impl From<Instance> for BackupInstance {
    fn from(instance: Instance) -> Self {
        Self {
            id: instance.id,
            slot: instance.slot,
            name: instance.name,
            color: instance.color,
            proxy_id: instance.proxy_id,
            timezone: instance.environment.timezone,
            locale: instance.environment.locale,
            resources: instance.resources,
            hardware: Some(instance.hardware),
            proxy_location_override: instance.proxy_location_override,
            follow_proxy_region: instance.follow_proxy_region,
            share_sessions: instance.share_sessions,
            sync_host_sessions: instance.sync_host_sessions,
            claude_options: instance.claude_options,
            task_limit: instance.task_limit,
            build_place: instance.build_place,
            claude_version: instance.claude_version.map(|version| version.to_string()),
            engine: instance.engine,
            has_claude: instance.has_claude,
            has_codex: instance.has_codex,
            avatar_image: None,
            sort_order: instance.sort_order,
            created_at: instance.created_at,
            updated_at: instance.updated_at,
        }
    }
}

/// The payload as JSON, in memory that is wiped when dropped.
pub(super) fn encode(payload: &Payload) -> Result<Zeroizing<Vec<u8>>, BackupError> {
    let mut json = Zeroizing::new(Vec::with_capacity(ENCODE_CAPACITY + payload.avatars_len()));
    serde_json::to_writer(&mut *json, payload).map_err(BackupError::Encode)?;
    Ok(json)
}

/// Reads decrypted JSON. A different format or a newer version is unsupported rather than
/// damaged, so the user learns to update instead of to look for another file.
pub(super) fn decode(json: &[u8]) -> Result<Payload, BackupError> {
    let header: Header = serde_json::from_slice(json).map_err(|error| BackupError::json(&error))?;
    if header.format != FORMAT || header.version > VERSION {
        return Err(BackupError::Unsupported {
            format: header.format.chars().take(MAX_FORMAT_CHARS).collect(),
            version: header.version,
        });
    }
    if header.version < SOCKS_VERSION {
        return Err(BackupError::invalid("the version is unknown"));
    }
    let payload: Payload =
        serde_json::from_slice(json).map_err(|error| BackupError::json(&error))?;
    payload.check()?;
    Ok(payload)
}

fn count(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

#[cfg(test)]
#[path = "codex_tests.rs"]
mod codex_tests;

#[cfg(test)]
#[path = "protocol_tests.rs"]
mod protocol_tests;

#[cfg(test)]
#[path = "region_tests.rs"]
mod region_tests;

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::backup::fixtures::{decode_value, json_of, payload, settings};

    #[test]
    fn round_trips_without_what_belongs_to_this_mac() {
        let mut original = payload();
        original.instances[0].hardware = Some(
            HardwareProfile::generate_new(
                cm_model::HardwareArch::host(),
                [0x76; 32],
                &[],
                original.instances[0].resources.memory_mib,
            )
            .unwrap(),
        );
        assert!(
            original.instances[0]
                .hardware
                .as_ref()
                .unwrap()
                .presentation
                .is_some()
        );
        let json = json_of(&original);
        assert_eq!(json["format"], "cm-backup");
        assert_eq!(json["version"], 1);
        assert_eq!(json["nextSlot"], 3);
        assert_eq!(
            json["proxies"][0]["credentials"]["password"],
            "proxy-secret-7319"
        );
        assert_eq!(json["folders"][0]["path"], "/Users/a/project");
        assert_eq!(
            json["folders"][0]["readOnly"],
            json!([]),
            "what each account may do is kept"
        );
        assert!(json["preferences"].get("shortcuts").is_none());
        assert!(json["preferences"].get("wallpaper").is_none());
        assert!(json["preferences"].get("newAccountDiskLocation").is_none());
        assert_eq!(json["preferences"]["idleStopMinutes"], 45);
        assert!(json["instances"][0]["hardware"]["presentation"].is_object());

        let decoded = decode_value(&json).unwrap();
        assert_eq!(decoded.summary(), original.summary());
        assert_eq!(
            decoded.instances[0].hardware,
            original.instances[0].hardware
        );
        let summary = decoded.summary();
        assert!(summary.has_credentials);
        assert_eq!(
            summary.accounts[0].proxy_name.as_ref().unwrap().as_str(),
            "tokyo"
        );
        assert_eq!(summary.folders, 1);

        let current = settings().preferences;
        let merged = decoded.preferences_over(&current).unwrap();
        assert_eq!(merged.idle_stop_minutes, 45);
        assert_eq!(
            merged.shortcuts, current.shortcuts,
            "this Mac's commands stay"
        );
        assert_eq!(
            merged.wallpaper, current.wallpaper,
            "this computer's wallpaper stays"
        );
        assert_eq!(
            merged.new_account_disk_location, current.new_account_disk_location,
            "new accounts' disks go on going to a disk of this computer"
        );
    }

    #[test]
    fn a_disk_folder_in_a_backup_is_left_out() {
        let mut settings = settings();
        settings.instances[0].disk_location = Some(cm_model::DiskLocationId::generate());
        let payload = Payload::new(
            settings,
            BTreeMap::new(),
            BTreeMap::new(),
            Timestamp::UNIX_EPOCH,
        )
        .unwrap();
        let mut json = json_of(&payload);
        assert!(json["instances"][0].get("diskLocation").is_none());

        json["preferences"]["newAccountDiskLocation"] = json!(cm_model::DiskLocationId::generate());
        let merged = decode_value(&json)
            .unwrap()
            .preferences_over(&Preferences::default())
            .unwrap();
        assert_eq!(merged.new_account_disk_location, None);
    }

    #[test]
    fn a_wallpaper_in_a_backup_is_left_out() {
        let mut json = json_of(&payload());
        json["preferences"]["wallpaper"] =
            json!({"version": "fedcba9876543210", "dim": 0, "blur": 0, "fit": "fit"});
        let decoded = decode_value(&json).unwrap();
        let current = Preferences::default();
        let merged = decoded.preferences_over(&current).unwrap();
        assert_eq!(merged.wallpaper, current.wallpaper);
        assert_eq!(merged.idle_stop_minutes, 45);
    }

    #[test]
    fn backups_name_the_accounts_that_only_read() {
        let payload = payload();
        let reader = payload.instances[0].id;
        let mut json = json_of(&payload);
        assert!(json["folders"][0].get("writer").is_none());
        assert_eq!(json["folders"][0]["readOnly"], json!([]));
        json["folders"][0]["readOnly"] = json!([reader]);
        assert_eq!(
            decode_value(&json).unwrap().folders[0].read_only(),
            [reader]
        );
    }

    #[test]
    fn older_backups_keep_their_one_writer_and_nobody_differs_from_missing() {
        let (one, two) = (InstanceId::generate(), InstanceId::generate());
        let folder = |accounts: Vec<InstanceId>, writer| BackupFolder {
            path: "/Users/a/project".to_owned(),
            accounts,
            read_only: None,
            writer,
        };
        assert_eq!(folder(vec![one, two], Some(Some(two))).read_only(), [one]);
        assert_eq!(folder(vec![one, two], Some(None)).read_only(), [one, two]);
        assert_eq!(folder(vec![one], Some(None)).read_only(), [one]);
        assert!(folder(vec![one], None).read_only().is_empty());
        assert_eq!(folder(vec![one, two], None).read_only(), [one, two]);

        let mut json = json_of(&payload());
        json["folders"][0]
            .as_object_mut()
            .unwrap()
            .remove("readOnly");
        json["folders"][0]["writer"] = json!(null);
        assert_eq!(decode_value(&json).unwrap().folders[0].writer, Some(None));
        json["folders"][0].as_object_mut().unwrap().remove("writer");
        assert_eq!(decode_value(&json).unwrap().folders[0].writer, None);
    }

    #[test]
    fn the_claude_code_release_travels_and_the_latest_is_left_out() {
        let mut original = payload();
        assert!(
            json_of(&original)["instances"][0]
                .get("claudeVersion")
                .is_none()
        );
        original.instances[0].claude_version = Some("2.1.330".into());
        let json = json_of(&original);
        assert_eq!(json["instances"][0]["claudeVersion"], "2.1.330");
        let decoded = decode_value(&json).unwrap();
        assert_eq!(
            decoded.instances[0].claude_version.as_deref(),
            Some("2.1.330")
        );
    }

    #[test]
    fn older_backups_leave_hardware_absent() {
        let mut json = json_of(&payload());
        assert!(
            json["instances"][0]["hardware"]
                .get("presentation")
                .is_none()
        );
        let decoded = decode_value(&json).unwrap();
        assert!(
            decoded.instances[0]
                .hardware
                .as_ref()
                .unwrap()
                .presentation
                .is_none()
        );
        assert!(
            json_of(&decoded)["instances"][0]["hardware"]
                .get("presentation")
                .is_none()
        );
        json["instances"][0]
            .as_object_mut()
            .unwrap()
            .remove("hardware");

        let decoded = decode_value(&json).unwrap();

        assert!(decoded.instances[0].hardware.is_none());
        assert!(json_of(&decoded)["instances"][0].get("hardware").is_none());
    }

    #[test]
    fn other_formats_and_newer_versions_are_unsupported() {
        let mut json = json_of(&payload());
        json["version"] = json!(6);
        assert!(matches!(
            decode_value(&json),
            Err(BackupError::Unsupported { version: 6, .. })
        ));
        json["version"] = json!(1);
        json["format"] = json!("something-else");
        assert!(matches!(
            decode_value(&json),
            Err(BackupError::Unsupported { .. })
        ));
        json["format"] = json!(FORMAT);
        json["version"] = json!(0);
        assert!(matches!(decode_value(&json), Err(BackupError::Corrupt(_))));
        assert!(matches!(decode(b"[1, 2]"), Err(BackupError::Corrupt(_))));
        assert!(matches!(
            decode(b"{\"format\""),
            Err(BackupError::Corrupt(_))
        ));
    }
}
