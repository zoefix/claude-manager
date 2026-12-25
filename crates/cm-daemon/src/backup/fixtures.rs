//! A small backup for unit tests: one proxy server with credentials, one account, one
//! shared folder, and preferences including where the terminal commands are installed and a
//! wallpaper. Beside it, a SOCKS5 server behind a front node.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::num::NonZeroU16;

use cm_model::{
    Color, DiskLocationId, Environment, Folder, FolderId, FolderIdentity, Host, Instance,
    InstanceId, InstanceName, Locale, ManagerName, Preferences, Proxy, ProxyCredentials, ProxyId,
    ProxyName, Resources, ShortcutPreferences, Slot, Timezone, WallpaperFit, WallpaperPreferences,
};
use cm_proxy_link::{CoreSpec, LinkSecret};
use cm_store::FolderRecord;
use jiff::Timestamp;

use super::error::BackupError;
use super::format::{Payload, Settings, decode, encode};

/// A SOCKS5 server behind a front node, as Xray JSON.
const FRONTED: &str = r#"{"outbounds":[
  {"tag":"exit","protocol":"socks","settings":{"address":"203.0.113.9","port":1080,
    "user":"static-user","pass":"static-secret-pass"},
    "streamSettings":{"sockopt":{"dialerProxy":"front"}}},
  {"tag":"front","protocol":"shadowsocks","settings":{"address":"front.example.com",
    "port":8388,"method":"aes-256-gcm","password":"front-secret-pass"}}]}"#;

/// The node of a share link or of pasted Xray JSON.
pub(super) fn node_of(link: &str) -> CoreSpec {
    match cm_proxy_link::parse(link).unwrap().secret {
        LinkSecret::Core(spec) => spec,
        LinkSecret::Socks(_) => panic!("expected a node"),
    }
}

/// The node of [`FRONTED`].
pub(super) fn fronted_socks() -> CoreSpec {
    node_of(FRONTED)
}

/// The record of a proxy that runs `node`.
pub(super) fn proxy_of(name: &str, node: &CoreSpec) -> Proxy {
    let summary = node.summary();
    Proxy {
        id: ProxyId::generate(),
        name: ProxyName::parse(name).unwrap(),
        host: summary.host.clone(),
        port: summary.port,
        has_credentials: false,
        protocol: summary.protocol,
        detail: summary.detail.clone(),
        front_id: None,
        created_at: Timestamp::UNIX_EPOCH,
        updated_at: Timestamp::UNIX_EPOCH,
    }
}

pub(super) fn settings() -> Settings {
    let tokyo = Proxy {
        id: ProxyId::generate(),
        name: ProxyName::parse("tokyo").unwrap(),
        host: Host::parse("proxy.example.com").unwrap(),
        port: NonZeroU16::new(1080).unwrap(),
        has_credentials: true,
        protocol: cm_model::ProxyProtocol::Socks5,
        detail: None,
        front_id: None,
        created_at: Timestamp::UNIX_EPOCH,
        updated_at: Timestamp::UNIX_EPOCH,
    };
    let work = Instance {
        id: InstanceId::generate(),
        slot: Slot::new(2).unwrap(),
        name: InstanceName::parse("Work").unwrap(),
        color: Color::Blue,
        proxy_id: Some(tokyo.id),
        environment: Environment {
            timezone: Timezone::utc(),
            locale: Locale::parse("en_US.UTF-8").unwrap(),
        },
        resources: Resources::DEFAULT,
        proxy_location_override: None,
        follow_proxy_region: Some(false),
        is_timezone_settled: true,
        hardware: cm_model::HardwareProfile::default(),
        share_sessions: true,
        sync_host_sessions: false,
        lan_access: false,
        claude_options: Vec::new(),
        task_limit: None,
        build_place: Default::default(),
        engine: Default::default(),
        has_claude: true,
        has_codex: false,
        claude_version: None,
        avatar: None,
        disk_location: None,
        sort_order: 0,
        created_at: Timestamp::UNIX_EPOCH,
        updated_at: Timestamp::UNIX_EPOCH,
    };
    let folder = FolderRecord {
        folder: Folder {
            id: FolderId::generate(),
            path: "/Users/a/project".to_owned(),
            identity: FolderIdentity {
                file_id: 1,
                birth_ns: 2,
            },
            created_at: Timestamp::UNIX_EPOCH,
        },
        instances: vec![work.id],
        read_only: Vec::new(),
    };
    let preferences = Preferences {
        idle_stop_minutes: 45,
        shortcuts: Some(ShortcutPreferences {
            dir: "/Users/a/.local/bin".to_owned(),
            name_for_cm: ManagerName::Cm,
            rc_file: None,
            rc_file_created: false,
            program: None,
        }),
        wallpaper: WallpaperPreferences {
            version: Some("0123456789abcdef".to_owned()),
            dim: 60,
            blur: 5,
            fit: WallpaperFit::Center,
        },
        new_account_disk_location: Some(DiskLocationId::generate()),
        ..Preferences::default()
    };
    Settings {
        instances: vec![work],
        proxies: vec![tokyo],
        folders: vec![folder],
        port_forwards: Vec::new(),
        next_slot: Slot::new(3).unwrap(),
        preferences,
    }
}

pub(super) fn payload() -> Payload {
    let settings = settings();
    let credentials = BTreeMap::from([(
        settings.proxies[0].id,
        ProxyCredentials {
            username: "user".to_owned(),
            password: "proxy-secret-7319".into(),
        },
    )]);
    Payload::new(
        settings,
        credentials,
        BTreeMap::new(),
        Timestamp::UNIX_EPOCH,
    )
    .unwrap()
}

pub(super) fn json_of(payload: &Payload) -> serde_json::Value {
    serde_json::from_slice(&encode(payload).unwrap()).unwrap()
}

pub(super) fn decode_value(value: &serde_json::Value) -> Result<Payload, BackupError> {
    decode(&serde_json::to_vec(value).unwrap())
}
