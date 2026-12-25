//! NoCloud `CIDATA`: FAT12 normally, FAT16 when carrying pinned bridge dependencies.

mod bridge;
pub use bridge::{GuestBridge, GuestPackage};
mod fat;
pub mod hostname;
mod identity;
#[cfg(not(windows))]
mod mac_bootstrap;
#[cfg(not(windows))]
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub(crate) mod mac_seed;
pub mod names;
mod network;
mod user_data;
mod windows_bootstrap;
#[cfg(any(windows, test))]
pub(crate) mod windows_seed;
#[cfg(not(windows))]
pub use mac_seed::rebind_copy;
#[cfg(windows)]
pub use windows_seed::{cloud_init_findings, rebind_copy};

/// Windows' warn-only cloud-init seed checks (docs/vm.md); the Mac has none.
#[cfg(not(windows))]
pub fn cloud_init_findings() -> Vec<(&'static str, u64)> {
    Vec::new()
}

use std::io;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

use uuid::Uuid;
use zeroize::Zeroizing;

use crate::spec::MacAddress;

pub const SEED_SIZE: u64 = 2 << 20;
/// Where every boot keeps the journal small (`cm_instance::provision`, the first boot's seed).
pub const JOURNALD_DROP_IN_PATH: &str = "/etc/systemd/journald.conf.d/50-cm.conf";
/// A small journal: fewer and smaller files for journald to map, no debug messages.
pub const JOURNALD_DROP_IN: &str =
    "[Journal]\nSystemMaxUse=50M\nSystemMaxFileSize=8M\nRuntimeMaxUse=8M\nMaxLevelStore=info\n";
/// A seed that carries only the bridge program.
const BRIDGE_ONLY_SEED_SIZE: u64 = 32 << 20;
const VOLUME_LABEL: [u8; 11] = *b"CIDATA     ";
const MAX_USER_NAME_LEN: usize = 32;
const RESERVED_USER_NAMES: &[&str] = &[
    "root",
    "daemon",
    "bin",
    "sys",
    "sync",
    "games",
    "man",
    "lp",
    "mail",
    "news",
    "uucp",
    "proxy",
    "www-data",
    "backup",
    "list",
    "irc",
    "_apt",
    "nobody",
    "messagebus",
    "sshd",
    "polkitd",
    "systemd-network",
    "systemd-timesync",
    "systemd-resolve",
    "tss",
    "debian",
];

#[derive(Debug, thiserror::Error)]
pub enum SeedError {
    #[error("invalid seed setting: {0}")]
    Invalid(String),
    #[error("I/O error while {context}")]
    Io {
        context: &'static str,
        #[source]
        source: io::Error,
    },
}

/// Everything baked into an instance's first boot.
#[derive(Debug, Clone)]
pub struct SeedConfig {
    pub instance_id: Uuid,
    /// The guest's host name, such as `zoe-laptop`; see [`hostname`].
    pub hostname: String,
    pub user: GuestUser,
    pub mac: MacAddress,
    pub network: GuestNetwork,
    pub keys: SeedKeys,
    /// IANA name; the locale is not part of the seed (see `user_data`).
    pub timezone: String,
}

/// The Linux account that owns the guest. Its uid and gid mirror the host account so shared
/// files keep their owner; accounts created before [`GuestUser::named`] also took the host
/// account's name and home.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestUser {
    pub name: String,
    pub uid: u32,
    pub gid: u32,
    pub home: String,
}

impl GuestUser {
    pub fn from_host(name: &str, uid: u32, gid: u32, home: &Path) -> Result<Self, SeedError> {
        check_ids(uid, gid)?;
        let name = sanitize_user_name(name);
        let home = match home.to_str() {
            Some(path) if is_users_home(path) => path.to_owned(),
            _ => format!("/home/{name}"),
        };
        Ok(Self {
            name,
            uid,
            gid,
            home,
        })
    }

    /// A new account's user: `name` (see [`names::pick`]) with its own `/home`, so neither the
    /// prompt nor `$HOME` carries the host account's name. Shared folders still appear at
    /// their host paths.
    pub fn named(name: &str, uid: u32, gid: u32) -> Result<Self, SeedError> {
        check_ids(uid, gid)?;
        let name = sanitize_user_name(name);
        Ok(Self {
            home: format!("/home/{name}"),
            name,
            uid,
            gid,
        })
    }
}

fn check_ids(uid: u32, gid: u32) -> Result<(), SeedError> {
    if uid == 0 || gid == 0 || uid >= 60_000 || gid >= 60_000 {
        return Err(SeedError::Invalid(format!(
            "unsupported uid {uid} / gid {gid}"
        )));
    }
    Ok(())
}

/// Static addressing on the gateway's private link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestNetwork {
    pub address: Ipv4Addr,
    pub prefix_len: u8,
    pub gateway: Ipv4Addr,
    pub dns: Ipv4Addr,
    pub ntp: Ipv4Addr,
    pub mtu: u16,
}

impl Default for GuestNetwork {
    fn default() -> Self {
        Self {
            address: Ipv4Addr::new(10, 98, 0, 2),
            prefix_len: 24,
            gateway: Ipv4Addr::new(10, 98, 0, 1),
            dns: Ipv4Addr::new(10, 98, 0, 1),
            ntp: Ipv4Addr::new(10, 98, 0, 1),
            mtu: 1500,
        }
    }
}

/// SSH key material generated on the Mac, so the host key is pinned from the first boot.
#[derive(Clone)]
pub struct SeedKeys {
    /// The client's public key, as an `authorized_keys` line.
    pub authorized_key: String,
    /// OpenSSH-format ed25519 host private key.
    pub host_private_key: Zeroizing<String>,
    pub host_public_key: String,
}

impl std::fmt::Debug for SeedKeys {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SeedKeys")
            .field("authorized_key", &self.authorized_key)
            .field("host_public_key", &self.host_public_key)
            .finish_non_exhaustive()
    }
}

impl SeedConfig {
    fn validate(&self) -> Result<(), SeedError> {
        if !hostname::is_valid(&self.hostname) {
            return Err(SeedError::Invalid(format!("host name {:?}", self.hostname)));
        }
        if !is_safe_token(&self.timezone, b"_+-/") || self.timezone.contains("..") {
            return Err(SeedError::Invalid(format!("time zone {:?}", self.timezone)));
        }
        for key in [&self.keys.authorized_key, &self.keys.host_public_key] {
            if !key.starts_with("ssh-ed25519 ") || key.contains('\n') {
                return Err(SeedError::Invalid(
                    "public keys must be single ed25519 lines".into(),
                ));
            }
        }
        if !self
            .keys
            .host_private_key
            .starts_with("-----BEGIN OPENSSH PRIVATE KEY-----")
        {
            return Err(SeedError::Invalid(
                "host key is not in OpenSSH format".into(),
            ));
        }
        if !(1..=32).contains(&self.network.prefix_len) || self.network.mtu < 1280 {
            return Err(SeedError::Invalid("guest network settings".into()));
        }
        Ok(())
    }

    fn instance_name(&self) -> String {
        format!("cm-{}", self.instance_id)
    }

    fn hostname(&self) -> String {
        self.hostname.clone()
    }
}

/// Writes the seed image to `path` (mode 0600, it holds the host private key),
/// replacing any previous one atomically.
pub fn write_seed(config: &SeedConfig, path: &Path) -> Result<(), SeedError> {
    write_seed_with_bridge(config, path, None)
}

pub fn write_seed_with_bridge(
    config: &SeedConfig,
    path: &Path,
    bridge: Option<&GuestBridge>,
) -> Result<(), SeedError> {
    config.validate()?;
    if let Some(bridge) = bridge {
        bridge.validate()?;
    }
    let meta_data = serde_json::to_vec_pretty(&serde_json::json!({
        "instance-id": config.instance_name(),
        "local-hostname": config.hostname(),
    }))
    .map_err(|error| SeedError::Io {
        context: "encoding meta-data",
        source: error.into(),
    })?;
    let user_data = match bridge {
        Some(bridge) => user_data::render_bridge(config, bridge)?,
        None => user_data::render(config)?,
    };
    let network_config = network::render(config.mac, &config.network)?;

    let partial = partial_path(path);
    let mut files = vec![
        ("meta-data", meta_data.as_slice()),
        ("user-data", user_data.as_slice()),
        ("network-config", network_config.as_slice()),
    ];
    let checksums = bridge.map(GuestBridge::checksum_file);
    if let Some(bridge) = bridge {
        files.push(("cm-bridge", bridge.helper.as_slice()));
        if let Some(checksums) = &checksums {
            files.push(("cm-checksums", checksums.as_bytes()));
        }
        for package in &bridge.packages {
            files.push((package.name.as_str(), package.bytes.as_slice()));
        }
    }
    let size = match bridge {
        // Exactly the size Windows' seed migration expects.
        Some(bridge) if !bridge.packages.is_empty() => 128 << 20,
        Some(_) => BRIDGE_ONLY_SEED_SIZE,
        None => SEED_SIZE,
    };
    let result = fat::write_volume(
        &partial,
        size,
        VOLUME_LABEL,
        identity::volume_id(config.instance_id),
        &files,
    )
    .and_then(|()| std::fs::rename(&partial, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    result.map_err(|source| SeedError::Io {
        context: "writing the seed image",
        source,
    })
}

fn partial_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".partial");
    path.with_file_name(name)
}

/// Maps a macOS short name onto `^[a-z][-a-z0-9_]*$`, avoiding the image's system accounts.
fn sanitize_user_name(name: &str) -> String {
    let mut sanitized: String = name
        .chars()
        .map(|character| match character.to_ascii_lowercase() {
            lower @ ('a'..='z' | '0'..='9' | '_' | '-') => lower,
            _ => '-',
        })
        .collect();
    if !sanitized.starts_with(|character: char| character.is_ascii_lowercase()) {
        sanitized.insert(0, 'u');
    }
    sanitized.truncate(MAX_USER_NAME_LEN - 3);
    if RESERVED_USER_NAMES.contains(&sanitized.as_str()) {
        sanitized.push_str("-cm");
    }
    sanitized
}

fn is_users_home(path: &str) -> bool {
    path.strip_prefix("/Users/").is_some_and(|rest| {
        !rest.is_empty()
            && !rest.contains('/')
            && rest != "."
            && rest != ".."
            && is_safe_token(rest, b"._-")
    })
}

fn is_safe_token(value: &str, extra: &[u8]) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || extra.contains(&byte))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Enough of an aarch64 ELF for validation.
    #[cfg(not(windows))]
    pub(crate) fn sample_bridge_for_arm() -> GuestBridge {
        use sha2::{Digest, Sha256};

        let mut helper = vec![0u8; 256];
        helper[..6].copy_from_slice(b"\x7fELF\x02\x01");
        helper[18..20].copy_from_slice(&183u16.to_le_bytes());
        let helper_sha256 = Sha256::digest(&helper).into();
        GuestBridge {
            helper,
            helper_sha256,
            packages: Vec::new(),
            previous_helpers: Vec::new(),
        }
    }

    pub(crate) fn sample_config() -> SeedConfig {
        SeedConfig {
            instance_id: Uuid::parse_str("7d939e43-15f4-4f7d-84a3-53f180ca9f15").unwrap(),
            hostname: "zoe-laptop".into(),
            user: GuestUser::from_host("zoe", 501, 20, Path::new("/Users/me")).unwrap(),
            mac: MacAddress::for_instance("7d939e43"),
            network: GuestNetwork::default(),
            keys: SeedKeys {
                authorized_key: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIClient cm-client".into(),
                host_private_key: Zeroizing::new(
                    "-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n-----END OPENSSH PRIVATE KEY-----\n"
                        .into(),
                ),
                host_public_key: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHost cm-host".into(),
            },
            timezone: "Asia/Taipei".into(),
        }
    }

    #[test]
    fn a_named_user_keeps_the_host_ids_but_not_its_name_or_home() {
        let user = GuestUser::named("emma", 501, 20).unwrap();
        assert_eq!(
            user,
            GuestUser {
                name: "emma".into(),
                uid: 501,
                gid: 20,
                home: "/home/emma".into()
            }
        );
        assert!(GuestUser::named("emma", 0, 20).is_err());
        assert_eq!(GuestUser::named("root", 501, 20).unwrap().name, "root-cm");
    }

    #[test]
    fn mirrors_the_mac_account() {
        let user = GuestUser::from_host("zoe", 501, 20, Path::new("/Users/me")).unwrap();
        assert_eq!(
            user,
            GuestUser {
                name: "zoe".into(),
                uid: 501,
                gid: 20,
                home: "/Users/me".into()
            }
        );
    }

    #[test]
    fn sanitizes_unusual_account_names() {
        assert_eq!(sanitize_user_name("Zoe.Lin"), "zoe-lin");
        assert_eq!(sanitize_user_name("1st"), "u1st");
        assert_eq!(sanitize_user_name("daemon"), "daemon-cm");
        assert_eq!(sanitize_user_name("張"), "u-");
        assert!(sanitize_user_name(&"a".repeat(80)).len() < MAX_USER_NAME_LEN);
    }

    #[test]
    fn falls_back_to_home_when_mac_home_is_unusual() {
        let user = GuestUser::from_host("zoe", 501, 20, Path::new("/Volumes/x/zoe")).unwrap();
        assert_eq!(user.home, "/home/zoe");
        let user = GuestUser::from_host("zoe", 501, 20, Path::new("/Users/me lin")).unwrap();
        assert_eq!(user.home, "/home/zoe");
        assert!(GuestUser::from_host("root", 0, 0, Path::new("/var/root")).is_err());
    }

    #[test]
    fn seed_image_reads_back_as_a_cidata_volume() {
        use std::io::Read;
        #[cfg(unix)]
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("seed.img");
        write_seed(&sample_config(), &path).unwrap();
        // Replacing an existing seed works too.
        write_seed(&sample_config(), &path).unwrap();

        let metadata = std::fs::metadata(&path).unwrap();
        assert_eq!(metadata.len(), SEED_SIZE);
        #[cfg(unix)]
        assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
        let volume =
            fatfs::FileSystem::new(std::fs::File::open(&path).unwrap(), fatfs::FsOptions::new())
                .unwrap();
        assert_eq!(volume.volume_label(), "CIDATA");
        let read = |name: &str| {
            let mut text = String::new();
            volume
                .root_dir()
                .open_file(name)
                .unwrap()
                .read_to_string(&mut text)
                .unwrap();
            text
        };
        let meta: serde_json::Value = serde_json::from_str(&read("meta-data")).unwrap();
        assert_eq!(
            meta["instance-id"],
            "cm-7d939e43-15f4-4f7d-84a3-53f180ca9f15"
        );
        assert_eq!(meta["local-hostname"], "zoe-laptop");
        let user_data = read("user-data");
        let body = user_data.strip_prefix("#cloud-config\n").unwrap();
        let user_data: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(user_data["hostname"], "zoe-laptop");
        let network: serde_json::Value = serde_json::from_str(&read("network-config")).unwrap();
        assert_eq!(network["network"]["version"], 2);
        assert!(!directory.path().join("seed.img.partial").exists());
    }

    #[test]
    fn rejects_unsafe_settings() {
        let mut config = sample_config();
        config.timezone = "../../etc/shadow".into();
        assert!(config.validate().is_err());
        let mut config = sample_config();
        config.hostname = "Bad_Name".into();
        assert!(config.validate().is_err());
        let mut config = sample_config();
        config.keys.authorized_key = "ssh-ed25519 AAAA\nssh-rsa BBBB".into();
        assert!(config.validate().is_err());
    }
}
