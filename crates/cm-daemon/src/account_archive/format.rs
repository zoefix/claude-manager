use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use cm_model::{Instance, Proxy, ProxyCredentials};
use cm_proto::AccountArchiveSummary;
use cm_proxy_link::CoreSpec;
use jiff::Timestamp;
use serde::de::Deserializer;
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};

pub(super) use super::browser_metadata::ArchivedBrowser;
use super::browser_paths;
pub(super) use super::desktop_keyring::DesktopKeyring;
use super::error::{ArchiveError, Result, require};

pub(super) const MAGIC: &[u8; 8] = b"CMACCT1\0";
pub(super) const MAX_MANIFEST: usize = 16 * 1024 * 1024;
pub(super) const MAX_ENTRIES: usize = 100_000;
pub(super) const MAX_EXTENTS: usize = 1_000_000;
pub(super) const MAX_LOGICAL: u64 = 512 << 30;
pub(super) const MAX_STORED: u64 = 256 << 30;
pub(super) const BLOCK: usize = 1024 * 1024;

pub(super) struct Manifest {
    pub schema: u32,
    pub platform: String,
    pub architecture: String,
    pub created_at: Timestamp,
    pub app_version: String,
    pub instance: Instance,
    /// The account's picture, base64 of its PNG. It travels inside the account's record, which
    /// every App reads leniently, so Apps without pictures import the copy and leave it out;
    /// a new top-level field or entry would make them refuse the copy.
    pub avatar_image: Option<String>,
    /// The Claude address the copied Linux was signed in with when the copy was made
    /// (normalized), so the import can refuse a company-managed seat its user may not copy
    /// (`crate::seat_copies`). In the account's record like the picture; copies from before
    /// 0.1.38 and from Linux signed in to nobody leave it out, and a value that isn't a
    /// plausible address reads as left out.
    pub claude_email: Option<String>,
    /// The password of Claude Desktop's keyring in the copied Linux, so the copy stays signed
    /// in there. In the account's record like the picture: Apps that don't know it import the
    /// copy and Claude Desktop asks the person to sign in again. Left out when Claude Desktop
    /// was never opened, and anything but a well-formed password reads as left out.
    pub desktop_keyring: Option<DesktopKeyring>,
    pub proxy: Option<ArchivedProxy>,
    pub external_folders: Vec<String>,
    pub port_forwards: Vec<crate::port_forward::archive::SavedPortForward>,
    pub browser: Option<ArchivedBrowser>,
    pub entries: Vec<Entry>,
    pub(super) legacy_hardware_missing: bool,
}

impl Serialize for Manifest {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct InstanceOut<'a> {
            #[serde(flatten)]
            instance: &'a Instance,
            #[serde(rename = "avatarImage", skip_serializing_if = "Option::is_none")]
            avatar_image: Option<&'a str>,
            #[serde(rename = "claudeEmail", skip_serializing_if = "Option::is_none")]
            claude_email: Option<&'a str>,
            #[serde(rename = "desktopKeyring", skip_serializing_if = "Option::is_none")]
            desktop_keyring: Option<&'a str>,
        }

        #[derive(Serialize)]
        struct Wire<'a> {
            schema: u32,
            platform: &'a str,
            architecture: &'a str,
            created_at: Timestamp,
            app_version: &'a str,
            instance: InstanceOut<'a>,
            proxy: &'a Option<ArchivedProxy>,
            external_folders: &'a [String],
            port_forwards: &'a [crate::port_forward::archive::SavedPortForward],
            #[serde(skip_serializing_if = "Option::is_none")]
            browser: &'a Option<ArchivedBrowser>,
            entries: &'a [Entry],
        }

        Wire {
            schema: self.schema,
            platform: &self.platform,
            architecture: &self.architecture,
            created_at: self.created_at,
            app_version: &self.app_version,
            instance: InstanceOut {
                instance: &self.instance,
                avatar_image: self.avatar_image.as_deref(),
                claude_email: self.claude_email.as_deref(),
                desktop_keyring: self.desktop_keyring.as_ref().map(DesktopKeyring::as_str),
            },
            proxy: &self.proxy,
            external_folders: &self.external_folders,
            port_forwards: &self.port_forwards,
            browser: &self.browser,
            entries: &self.entries,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Manifest {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            schema: u32,
            platform: String,
            architecture: String,
            created_at: Timestamp,
            app_version: String,
            instance: Box<serde_json::value::RawValue>,
            proxy: Option<ArchivedProxy>,
            #[serde(default)]
            external_folders: Vec<String>,
            #[serde(default)]
            port_forwards: Vec<crate::port_forward::archive::SavedPortForward>,
            #[serde(default)]
            browser: Option<ArchivedBrowser>,
            entries: Vec<Entry>,
        }

        let wire = Wire::deserialize(deserializer)?;
        #[derive(Deserialize)]
        struct Extras {
            #[serde(default)]
            hardware: Option<IgnoredAny>,
            #[serde(default, rename = "avatarImage")]
            avatar_image: Option<String>,
            #[serde(default, rename = "claudeEmail")]
            claude_email: Option<serde_json::Value>,
            #[serde(default, rename = "desktopKeyring")]
            desktop_keyring: Option<serde_json::Value>,
        }

        // The record holds the keyring password; its text is wiped once read.
        let record = zeroize::Zeroizing::new(String::from(Box::<str>::from(wire.instance)));
        let extras: Extras = serde_json::from_str(&record).map_err(serde::de::Error::custom)?;
        let legacy_hardware_missing = extras.hardware.is_none();
        let instance = serde_json::from_str(&record).map_err(serde::de::Error::custom)?;
        Ok(Self {
            schema: wire.schema,
            platform: wire.platform,
            architecture: wire.architecture,
            created_at: wire.created_at,
            app_version: wire.app_version,
            instance,
            avatar_image: extras.avatar_image,
            claude_email: extras.claude_email.and_then(claude_email),
            desktop_keyring: DesktopKeyring::from_archived(extras.desktop_keyring),
            proxy: wire.proxy,
            external_folders: wire.external_folders,
            port_forwards: wire.port_forwards,
            browser: wire.browser,
            entries: wire.entries,
            legacy_hardware_missing,
        })
    }
}

/// The archived address, normalized, if it is a plausible one; any other value reads as none
/// rather than failing the copy.
fn claude_email(value: serde_json::Value) -> Option<String> {
    let text = crate::monitoring::normalize_seat(value.as_str()?);
    let (local, domain) = text.split_once('@')?;
    let is_plausible = text.len() <= 254
        && !local.is_empty()
        && domain.contains('.')
        && !domain.contains('@')
        && !text
            .chars()
            .any(|character| character.is_whitespace() || character.is_control());
    is_plausible.then_some(text)
}

#[cfg(test)]
#[path = "browser_archive_tests.rs"]
mod browser_archive_tests;

/// The first schema whose proxy is not SOCKS5.
const NODE_SCHEMA: u32 = 4;
/// The first schema whose proxy is a SOCKS5 server behind a front node; the newest one of an
/// account with Claude.
const FRONT_NODE_SCHEMA: u32 = 5;
/// The schema of an account with Codex alone, whatever its proxy. An older App reads the account's
/// record leniently and would make one with Claude of it, so it has to refuse the copy.
pub(super) const CODEX_ALONE_SCHEMA: u32 = 6;

/// The account's proxy. The node of one that runs in Xray travels inside the proxy record as
/// `core`: Apps before schema 4 read that record leniently, so they reach the schema check and
/// refuse the copy as unsupported rather than call it damaged, as Apps of schema 4 do with
/// schema 5.
pub(super) struct ArchivedProxy {
    pub proxy: Proxy,
    pub credentials: Option<ProxyCredentials>,
    /// The Xray node (compact JSON) of a proxy that is not SOCKS5 (schema 4), or of a SOCKS5
    /// server behind a front node (schema 5).
    pub core: Option<ArchivedCore>,
    /// The proxy was hidden where the copy was made (or its account was company-managed), so
    /// the import hides it too; any other proxy arrives as an ordinary one. Older copies leave
    /// it out.
    pub hidden: bool,
}

/// A node's JSON, wiped when dropped.
#[derive(Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct ArchivedCore(String);

impl ArchivedCore {
    pub fn new(json: &str) -> Self {
        Self(json.to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Drop for ArchivedCore {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.0);
    }
}

#[derive(Serialize)]
struct RecordOut<'a> {
    #[serde(flatten)]
    proxy: &'a Proxy,
    #[serde(skip_serializing_if = "Option::is_none")]
    core: Option<&'a ArchivedCore>,
}

#[derive(Serialize)]
struct ArchivedProxyOut<'a> {
    proxy: RecordOut<'a>,
    credentials: &'a Option<ProxyCredentials>,
    #[serde(skip_serializing_if = "is_false")]
    hidden: bool,
}

#[derive(Deserialize)]
struct RecordIn {
    #[serde(flatten)]
    proxy: Proxy,
    #[serde(default)]
    core: Option<ArchivedCore>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ArchivedProxyIn {
    proxy: RecordIn,
    credentials: Option<ProxyCredentials>,
    #[serde(default)]
    hidden: bool,
}

impl Serialize for ArchivedProxy {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        ArchivedProxyOut {
            proxy: RecordOut {
                proxy: &self.proxy,
                core: self.core.as_ref(),
            },
            credentials: &self.credentials,
            hidden: self.hidden,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ArchivedProxy {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let wire = ArchivedProxyIn::deserialize(deserializer)?;
        Ok(Self {
            proxy: wire.proxy.proxy,
            credentials: wire.credentials,
            core: wire.proxy.core,
            hidden: wire.hidden,
        })
    }
}

fn is_false(value: &bool) -> bool {
    !value
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Entry {
    pub path: String,
    pub directory: bool,
    pub executable: bool,
    pub size: u64,
    pub content_hash: String,
    pub extents: Vec<Extent>,
    #[serde(skip)]
    pub source: Option<SourceGuard>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SourceGuard {
    pub identity: super::files::Identity,
    pub modified: std::time::SystemTime,
    pub override_path: Option<PathBuf>,
    pub original_disk: Option<super::files::DiskSnapshot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Extent {
    pub offset: u64,
    pub length: u32,
}

pub(super) fn platform() -> Result<(&'static str, &'static str)> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Ok(("macos", "aarch64")),
        ("windows", "x86_64") => Ok(("windows", "x86_64")),
        // Only the tests run there.
        ("linux", architecture) => Ok(("linux", architecture)),
        _ => Err(ArchiveError::Platform),
    }
}

pub(super) fn safe_relative(value: &str) -> bool {
    !value.is_empty()
        && value.is_ascii()
        && value.len() <= 1024
        && !value.contains(['\\', ':', '<', '>', '"', '|', '?', '*'])
        && !value.chars().any(char::is_control)
        && value.split('/').all(|part| {
            !part.is_empty()
                && !part.ends_with(['.', ' '])
                && ![
                    "CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "COM1", "COM2", "COM3",
                    "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4",
                    "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
                ]
                .contains(
                    &part
                        .split('.')
                        .next()
                        .unwrap_or("")
                        .to_ascii_uppercase()
                        .as_str(),
                )
        })
        && Path::new(value)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

pub(super) fn persistent(value: &str) -> bool {
    if matches!(value, "instance.json" | "keys" | "vm") {
        return true;
    }
    if value.starts_with("keys/") {
        return true;
    }
    if let Some(name) = value.strip_prefix("vm/") {
        return matches!(
            name,
            "disk.img"
                | "disk.raw"
                | "seed.img"
                | "efi-vars.fd"
                | "uefi-vars.fd"
                | "machine-id.bin"
        );
    }
    false
}

/// How many releases apart an archive's App may be from this one, either way.
const APP_VERSION_SPAN: u32 = 10;

/// An archive from the same major and minor App version (`0.1` for `0.1.28`), at most
/// [`APP_VERSION_SPAN`] releases older or newer, imports here; the schema still decides the
/// format. A change that breaks an older App's import bumps the schema or the minor version.
fn compatible_app_version(archive: &str, current: &str) -> bool {
    fn parts(version: &str) -> Option<(u32, u32, u32)> {
        let mut numbers = version.split('.').map(|part| {
            (!part.is_empty() && part.len() <= 9 && part.bytes().all(|byte| byte.is_ascii_digit()))
                .then(|| part.parse::<u32>().ok())
                .flatten()
        });
        let parsed = (numbers.next()??, numbers.next()??, numbers.next()??);
        numbers.next().is_none().then_some(parsed)
    }
    match (parts(archive), parts(current)) {
        (Some((major, minor, patch)), Some((now_major, now_minor, now_patch))) => {
            major == now_major
                && minor == now_minor
                && patch.abs_diff(now_patch) <= APP_VERSION_SPAN
        }
        _ => false,
    }
}

impl ArchivedProxy {
    /// The schema of a copy with this proxy, when the proxy decides it: one that runs in Xray
    /// needs a schema of its own, so that older Apps refuse the copy.
    pub(super) fn needed_schema(&self) -> Option<u32> {
        let schema = if self.proxy.protocol.is_native() {
            FRONT_NODE_SCHEMA
        } else {
            NODE_SCHEMA
        };
        self.core.is_some().then_some(schema)
    }

    /// The node, checked again and against the record; `None` for a SOCKS5 server without one.
    pub(super) fn node(&self) -> Result<Option<CoreSpec>> {
        // An export makes the proxies this one goes through a part of its node. An id would name
        // none of this computer's, or the wrong one.
        require(
            self.proxy.front_id.is_none(),
            "the proxy goes through one that is not in the archive",
        )?;
        let Some(core) = &self.core else {
            require(
                self.proxy.protocol.is_native(),
                "inconsistent proxy protocol",
            )?;
            // An older App leaves out the front node that the description stands for. Nothing
            // keeps a hidden proxy's description, so it would be dialed directly from then on.
            require(
                !self.hidden || self.proxy.detail.is_none(),
                "a hidden proxy's front node is missing",
            )?;
            return Ok(None);
        };
        let spec = CoreSpec::from_json(core.as_str())
            .map_err(|_| ArchiveError::Invalid("invalid proxy node"))?;
        let summary = spec.summary();
        require(
            self.credentials.is_none() && summary.protocol == self.proxy.protocol,
            "inconsistent proxy protocol",
        )?;
        // Without a description, a SOCKS5 server would pass for one that is dialed directly.
        require(
            !summary.protocol.is_native()
                || summary
                    .detail
                    .as_deref()
                    .is_some_and(Proxy::is_valid_detail),
            "invalid proxy node",
        )?;
        Ok(Some(spec))
    }

    /// Only the schema made for its kind of node carries one, and it always does; that of an
    /// account with Codex alone carries any.
    fn validate_protocol(&self, schema: u32) -> Result<()> {
        self.node()?;
        require(
            schema == CODEX_ALONE_SCHEMA
                || self
                    .needed_schema()
                    .map_or(schema < NODE_SCHEMA, |needed| schema == needed),
            "proxy protocol does not match archive schema",
        )?;
        require(
            self.proxy
                .detail
                .as_deref()
                .is_none_or(Proxy::is_valid_detail),
            "invalid proxy detail",
        )
    }
}

impl Manifest {
    pub fn validate(&self) -> Result<()> {
        let (host, architecture) = platform()?;
        if self.platform != host || self.architecture != architecture {
            return Err(ArchiveError::Platform);
        }
        let has_claude = self.instance.has_claude;
        let newest = if has_claude {
            FRONT_NODE_SCHEMA
        } else {
            CODEX_ALONE_SCHEMA
        };
        if !(1..=newest).contains(&self.schema)
            || !compatible_app_version(&self.app_version, cm_proto::VERSION)
            || (self.schema == 1 && self.instance.share_sessions)
        {
            return Err(ArchiveError::Platform);
        }
        require(
            has_claude || (self.instance.has_codex && self.schema == CODEX_ALONE_SCHEMA),
            "what the account has does not match archive schema",
        )?;
        require(
            (self.schema >= 3) == self.browser.is_some(),
            "browser metadata does not match archive schema",
        )?;
        if let Some(browser) = &self.browser {
            browser.validate()?;
            let has_profile = self
                .entries
                .iter()
                .any(|entry| entry.path == "browser" && entry.directory);
            require(
                browser.profile_present == has_profile,
                "browser profile presence does not match metadata",
            )?;
        }
        require(!self.instance.id.as_uuid().is_nil(), "empty account UUID")?;
        self.instance.resources.validate()?;
        // A stored profile that fails validation keeps every account from loading.
        require(
            self.legacy_hardware_missing || self.instance.hardware.validate().is_ok(),
            "invalid hardware profile",
        )?;
        require(
            crate::port_forward::archive::valid(
                &self.port_forwards,
                &HashSet::from([self.instance.id]),
            ),
            "invalid TCP forwarding rules",
        )?;
        require(self.entries.len() <= MAX_ENTRIES, "invalid file count")?;
        require(
            self.external_folders.len() <= cm_model::MAX_FOLDERS
                && self
                    .external_folders
                    .iter()
                    .all(|path| path.len() <= 4096 && !path.chars().any(char::is_control)),
            "invalid external folder references",
        )?;
        if let Some(proxy) = &self.proxy {
            require(
                self.instance.proxy_id == Some(proxy.proxy.id)
                    && proxy.proxy.has_credentials == proxy.credentials.is_some(),
                "inconsistent proxy",
            )?;
            if let Some(credentials) = &proxy.credentials {
                credentials.validate()?;
            }
            proxy.validate_protocol(self.schema)?;
        } else {
            require(
                self.instance.proxy_id.is_none()
                    && (self.schema < NODE_SCHEMA || self.schema == CODEX_ALONE_SCHEMA),
                "missing proxy",
            )?;
        }
        let mut names = HashSet::new();
        let (mut logical, mut stored, mut extents) = (0_u64, 0_u64, 0_usize);
        for entry in &self.entries {
            require(
                ((safe_relative(&entry.path) && persistent(&entry.path))
                    || (self.schema >= 3
                        && self
                            .browser
                            .as_ref()
                            .is_some_and(|browser| browser.profile_present)
                        && browser_paths::persistent(&entry.path)))
                    && names.insert(entry.path.to_lowercase()),
                "unsafe or duplicate archive path",
            )?;
            require(
                self.schema < 2 || entry.path != "vm/disk.raw",
                "unsupported Linux disk layout",
            )?;
            if matches!(entry.path.as_str(), "keys" | "vm" | "browser") {
                require(entry.directory, "persistent root must be a directory")?;
            }
            if entry.path == "instance.json" {
                require(!entry.directory, "machine record must be a file")?;
            }
            if entry.directory {
                require(
                    entry.size == 0
                        && entry.extents.is_empty()
                        && entry.content_hash.is_empty()
                        && !entry.executable,
                    "invalid directory record",
                )?;
            } else {
                require(
                    entry.size <= MAX_LOGICAL
                        && entry.content_hash.len() == 64
                        && entry
                            .content_hash
                            .bytes()
                            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)),
                    "invalid file size or hash",
                )?;
                logical = logical
                    .checked_add(entry.size)
                    .ok_or(ArchiveError::Invalid("size overflow"))?;
                let mut end = 0;
                for extent in &entry.extents {
                    require(
                        extent.length > 0
                            && extent.length as usize <= BLOCK
                            && extent.offset >= end
                            && extent.offset % BLOCK as u64 == 0,
                        "invalid sparse extent",
                    )?;
                    end = extent
                        .offset
                        .checked_add(u64::from(extent.length))
                        .ok_or(ArchiveError::Invalid("extent overflow"))?;
                    require(
                        end <= entry.size && (extent.length as usize == BLOCK || end == entry.size),
                        "extent outside file",
                    )?;
                    stored = stored
                        .checked_add(u64::from(extent.length))
                        .ok_or(ArchiveError::Invalid("stored size overflow"))?;
                    extents += 1;
                }
            }
        }
        require(
            logical <= MAX_LOGICAL && stored <= MAX_STORED && extents <= MAX_EXTENTS,
            "archive exceeds size limits",
        )?;
        let paths: HashSet<&str> = self
            .entries
            .iter()
            .filter(|entry| entry.directory)
            .map(|entry| entry.path.as_str())
            .collect();
        for entry in &self.entries {
            if let Some((parent, _)) = entry.path.rsplit_once('/') {
                require(paths.contains(parent), "missing parent directory")?;
            }
        }
        Ok(())
    }

    /// Bytes of file data the stream carries, without the zeros it skips.
    pub fn stored_bytes(&self) -> u64 {
        self.entries
            .iter()
            .flat_map(|entry| &entry.extents)
            .map(|extent| u64::from(extent.length))
            .sum()
    }

    pub fn summary(&self) -> AccountArchiveSummary {
        AccountArchiveSummary {
            schema: self.schema,
            platform: self.platform.clone(),
            architecture: self.architecture.clone(),
            created_at: self.created_at,
            app_version: self.app_version.clone(),
            account_id: self.instance.id,
            name: self.instance.name.clone(),
            slot: self.instance.slot,
            file_count: self.entries.iter().filter(|entry| !entry.directory).count() as u32,
            logical_bytes: self.entries.iter().map(|entry| entry.size).sum(),
            stored_bytes: self.stored_bytes(),
            includes_linux: self
                .entries
                .iter()
                .any(|entry| entry.path == "vm/disk.img" || entry.path == "vm/disk.raw"),
            includes_browser: false,
            has_claude: self.instance.has_claude,
            has_codex: self.instance.has_codex,
            conversation_scope: if self.schema >= 2 {
                "excluded"
            } else {
                "guest-disk-only"
            }
            .into(),
            external_folders: Vec::new(),
        }
    }
}

#[cfg(test)]
mod version_tests {
    use super::compatible_app_version;

    #[test]
    fn archives_from_nearby_app_versions_import() {
        for archive in ["0.1.28", "0.1.18", "0.1.38", "0.1.29"] {
            assert!(compatible_app_version(archive, "0.1.28"), "{archive}");
        }
        for archive in [
            "0.1.17",
            "0.1.39",
            "0.2.28",
            "1.1.28",
            "0.0.28",
            "0.1",
            "0.1.28.1",
            "0.1.x",
            "",
            "0.1.-1",
            "0.1.0000000028",
        ] {
            assert!(!compatible_app_version(archive, "0.1.28"), "{archive}");
        }
        assert!(compatible_app_version("0.1.0", "0.1.10"));
        assert!(!compatible_app_version("0.1.0", "0.1.11"));
    }
}
