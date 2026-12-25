//! Backups and accounts with a hidden proxy: left out of new backups, never touched by a
//! restore.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::num::NonZeroU16;

use cm_model::{
    Environment, Host, Instance, InstanceId, InstanceName, Locale, Proxy, ProxyId, ProxyName,
    Resources, Timezone,
};
use cm_proto::ErrorCode;
use cm_store::{NewInstanceRecord, RestoreRecords, Store};
use jiff::Timestamp;

use super::*;

fn account(store: &mut Store, name: &str, proxy: Option<ProxyId>) -> Instance {
    store
        .create_instance(NewInstanceRecord {
            id: InstanceId::generate(),
            name: InstanceName::parse(name).unwrap(),
            color: None,
            proxy_id: proxy,
            environment: Environment {
                timezone: Timezone::utc(),
                locale: Locale::parse("en_US.UTF-8").unwrap(),
            },
            resources: Resources::DEFAULT,
            hardware: cm_model::HardwareProfile::default(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            disk_location: None,
            has_claude: true,
            has_codex: false,
            created_at: Timestamp::UNIX_EPOCH,
        })
        .unwrap()
}

/// A store with an ordinary account and one whose proxy is hidden.
pub(super) fn store() -> (Store, Instance, Instance) {
    let mut store = Store::open_in_memory().unwrap();
    let visible = Proxy {
        id: ProxyId::generate(),
        name: ProxyName::parse("tokyo").unwrap(),
        host: Host::parse("proxy.example.com").unwrap(),
        port: NonZeroU16::new(1080).unwrap(),
        has_credentials: false,
        protocol: cm_model::ProxyProtocol::Socks5,
        detail: None,
        front_id: None,
        created_at: Timestamp::UNIX_EPOCH,
        updated_at: Timestamp::UNIX_EPOCH,
    };
    store.create_proxy(&visible).unwrap();
    let plain = account(&mut store, "Plain", Some(visible.id));
    let hidden = crate::hidden_proxy::row(ProxyId::generate(), false, Timestamp::UNIX_EPOCH);
    store.create_proxy(&hidden).unwrap();
    let delivered = account(&mut store, "Delivered", Some(hidden.id));
    let records = RestoreRecords {
        proxies: Vec::new(),
        instances: Vec::new(),
        folders: Vec::new(),
        port_forwards: Vec::new(),
        next_slot: store.next_slot().unwrap(),
        preferences: store.load_preferences().unwrap(),
        restored_at: Timestamp::UNIX_EPOCH,
    };
    let mut staged = store.stage_restore(&records).unwrap();
    staged.hide_proxy(hidden.id).unwrap();
    staged.commit().unwrap();
    (store, plain, delivered)
}

#[test]
fn new_backups_leave_out_accounts_with_a_hidden_proxy() {
    let (store, plain, delivered) = store();
    let settings = backup_settings(&store).unwrap();
    let ids: Vec<_> = settings
        .instances
        .iter()
        .map(|instance| instance.id)
        .collect();
    assert_eq!(ids, vec![plain.id]);
    assert!(!ids.contains(&delivered.id));
    assert_eq!(settings.proxies.len(), 1);
    let payload = Payload::new(
        settings,
        BTreeMap::new(),
        BTreeMap::new(),
        Timestamp::UNIX_EPOCH,
    )
    .unwrap();
    let text = String::from_utf8(super::super::format::encode(&payload).unwrap().to_vec()).unwrap();
    assert!(!text.contains(cm_store::HIDDEN_PROXY_HOST) && !text.contains("managed-"));
    assert!(leaves_hidden_proxies_alone(&store, &payload).is_ok());
}

#[test]
fn a_restore_naming_a_hidden_proxy_or_its_account_is_refused() {
    let (store, _, delivered) = store();
    let hidden = delivered.proxy_id.unwrap();
    // Everything stored, as a backup made by hand might hold it.
    let mut everything = settings(&store).unwrap();
    everything
        .proxies
        .push(store.any_proxy(hidden).unwrap().unwrap().0);
    let payload = Payload::new(
        everything,
        BTreeMap::new(),
        BTreeMap::new(),
        Timestamp::UNIX_EPOCH,
    )
    .unwrap();
    assert_eq!(
        leaves_hidden_proxies_alone(&store, &payload)
            .unwrap_err()
            .code,
        ErrorCode::ProxyManaged
    );
    let mut account_only = backup_settings(&store).unwrap();
    let mut borrower = account_only.instances[0].clone();
    borrower.proxy_id = Some(hidden);
    account_only.instances = vec![borrower];
    let payload = Payload::new(
        account_only,
        BTreeMap::new(),
        BTreeMap::new(),
        Timestamp::UNIX_EPOCH,
    )
    .unwrap();
    assert!(leaves_hidden_proxies_alone(&store, &payload).is_err());
}
