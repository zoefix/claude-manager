use std::num::NonZeroU16;

use cm_model::{
    Environment, Host, Instance, InstanceId, InstanceName, Locale, Proxy, ProxyId, ProxyName,
    Resources, Timezone,
};
use jiff::Timestamp;

use super::*;
use crate::{HIDDEN_PROXY_HOST, NewInstanceRecord, RestoreRecords, hidden_proxy_address};

fn proxy(name: &str, host: Host, port: u16) -> Proxy {
    Proxy {
        id: ProxyId::generate(),
        name: ProxyName::parse(name).unwrap(),
        host,
        port: NonZeroU16::new(port).unwrap(),
        has_credentials: true,
        protocol: cm_model::ProxyProtocol::Socks5,
        detail: None,
        front_id: None,
        created_at: Timestamp::UNIX_EPOCH,
        updated_at: Timestamp::UNIX_EPOCH,
    }
}

fn hidden_placeholder(name: &str) -> Proxy {
    let (host, port) = hidden_proxy_address();
    proxy(name, host, port.get())
}

fn account(store: &mut Store, name: &str, proxy_id: Option<ProxyId>) -> Instance {
    store
        .create_instance(NewInstanceRecord {
            id: InstanceId::generate(),
            name: InstanceName::parse(name).unwrap(),
            color: None,
            proxy_id,
            environment: Environment {
                timezone: Timezone::utc(),
                locale: Locale::parse("en_US.UTF-8").unwrap(),
            },
            resources: Resources::DEFAULT,
            hardware: crate::fixture_hardware(),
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

/// An imported account with a hidden proxy, as an import commits it; `delivery` makes it
/// managed.
fn imported(store: &mut Store, name: &str, delivery: Option<&str>) -> (Instance, Proxy) {
    let hidden = hidden_placeholder(&format!("managed-{name}"));
    let mut instance = account(store, &format!("seed-{name}"), None);
    store.delete_instance(instance.id, false).unwrap();
    instance.id = InstanceId::generate();
    instance.name = InstanceName::parse(name).unwrap();
    instance.proxy_id = Some(hidden.id);
    let records = RestoreRecords {
        proxies: vec![hidden.clone()],
        instances: vec![instance.clone()],
        folders: Vec::new(),
        port_forwards: Vec::new(),
        next_slot: store.next_slot().unwrap().next().unwrap(),
        preferences: store.load_preferences().unwrap(),
        restored_at: Timestamp::UNIX_EPOCH,
    };
    let mut staged = store.stage_restore(&records).unwrap();
    staged.hide_proxy(hidden.id).unwrap();
    if let Some(delivery) = delivery {
        staged
            .manage_account(instance.id, delivery, Timestamp::UNIX_EPOCH)
            .unwrap();
    }
    staged.commit().unwrap();
    (store.instance(instance.id).unwrap().unwrap(), hidden)
}

fn refused_as_managed(result: rusqlite::Result<usize>) {
    match result {
        Err(rusqlite::Error::SqliteFailure(_, Some(message))) => {
            assert_eq!(message, "proxy_managed");
        }
        other => panic!("expected proxy_managed, got {other:?}"),
    }
}

#[test]
fn proxies_from_before_hiding_stay_visible() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..28]).unwrap();
    // Version 28 as the released app left it, with a proxy an account uses.
    let proxy_id = ProxyId::generate();
    conn.execute(
        "INSERT INTO proxies (id, name, host, port, has_credentials, created_at, updated_at) \
         VALUES (?1, 'tokyo', 'proxy.example.com', 1080, 1, 0, 0)",
        [proxy_id.to_string()],
    )
    .unwrap();
    let id = InstanceId::generate();
    conn.execute(
        "INSERT INTO instances (id, slot, name, color, proxy_id, timezone, locale, cpus, \
         memory_mib, disk_gib, share_sessions, sort_order, created_at, updated_at, \
         sync_host_sessions, hardware, lan_access) \
         VALUES (?1, 1, 'Work', 'blue', ?2, 'UTC', 'C.UTF-8', 4, 4096, 32, 0, 0, 0, 0, 0, ?3, 0)",
        rusqlite::params![
            id.to_string(),
            proxy_id.to_string(),
            crate::hardware::encode(&crate::fixture_hardware())
        ],
    )
    .unwrap();
    drop(conn);

    let store = Store::open(&path).unwrap();
    assert!(backup_path(&path, MIGRATIONS.len()).exists());
    let proxies = store.list_proxies().unwrap();
    assert_eq!(proxies.len(), 1);
    assert_eq!(proxies[0].host.to_string(), "proxy.example.com");
    assert!(!store.is_proxy_hidden(proxy_id).unwrap());
    assert!(store.hidden_proxies().unwrap().is_empty());
    assert!(store.managed_accounts().unwrap().is_empty());
    assert_eq!(
        store.instance(id).unwrap().unwrap().proxy_id,
        Some(proxy_id)
    );
}

#[test]
fn hidden_proxies_are_left_out_of_every_lookup_for_people() {
    let mut store = Store::open_in_memory().unwrap();
    let visible = proxy("tokyo", Host::parse("proxy.example.com").unwrap(), 1080);
    store.create_proxy(&visible).unwrap();
    let (instance, hidden) = imported(&mut store, "Work", None);
    assert_eq!(store.list_proxies().unwrap(), vec![visible]);
    assert!(store.proxy(hidden.id).unwrap().is_none());
    assert!(store.proxy_by_name(hidden.name.as_str()).unwrap().is_none());
    let (found, is_hidden) = store.any_proxy(hidden.id).unwrap().unwrap();
    assert!(is_hidden);
    assert_eq!(found.host.to_string(), HIDDEN_PROXY_HOST);
    assert_eq!(store.hidden_proxies().unwrap().len(), 1);
    assert_eq!(instance.proxy_id, Some(hidden.id));
    assert!(store.update_proxy(&hidden).is_err());
    assert!(matches!(
        store.delete_proxy(hidden.id),
        Err(StoreError::ProxyInUse { .. } | StoreError::NotFound { .. })
    ));
}

#[test]
fn a_hidden_row_holds_only_the_placeholder_address() {
    let mut store = Store::open_in_memory().unwrap();
    let real = proxy("real", Host::parse("203.0.113.9").unwrap(), 1080);
    store.create_proxy(&real).unwrap();
    assert!(
        store
            .conn
            .execute(
                "UPDATE proxies SET hidden = 1 WHERE id = ?1",
                [real.id.to_string()]
            )
            .is_err()
    );
    let (_, hidden) = imported(&mut store, "Work", None);
    assert!(
        store
            .conn
            .execute(
                "UPDATE proxies SET host = '203.0.113.9' WHERE id = ?1",
                [hidden.id.to_string()]
            )
            .is_err()
    );
    refused_as_managed(store.conn.execute(
        "UPDATE proxies SET hidden = 0 WHERE id = ?1",
        [hidden.id.to_string()],
    ));
}

#[test]
fn a_hidden_proxy_stays_with_its_account_alone() {
    let mut store = Store::open_in_memory().unwrap();
    let visible = proxy("tokyo", Host::parse("proxy.example.com").unwrap(), 1080);
    store.create_proxy(&visible).unwrap();
    let (instance, hidden) = imported(&mut store, "Work", None);
    let other = account(&mut store, "Other", Some(visible.id));

    refused_as_managed(store.conn.execute(
        "UPDATE instances SET proxy_id = ?2 WHERE id = ?1",
        [other.id.to_string(), hidden.id.to_string()],
    ));
    refused_as_managed(store.conn.execute(
        "UPDATE instances SET proxy_id = ?2 WHERE id = ?1",
        [instance.id.to_string(), visible.id.to_string()],
    ));
    refused_as_managed(store.conn.execute(
        "UPDATE instances SET proxy_id = NULL WHERE id = ?1",
        [instance.id.to_string()],
    ));
    let mut copy = other.clone();
    copy.id = InstanceId::generate();
    copy.name = InstanceName::parse("Copy").unwrap();
    copy.proxy_id = Some(hidden.id);
    assert!(store.update_instance(&copy).is_err());
    let mut unchanged = instance.clone();
    unchanged.name = InstanceName::parse("Renamed").unwrap();
    store.update_instance(&unchanged).unwrap();
    refused_as_managed(store.conn.execute(
        "INSERT INTO ssh_servers (id, name, host, port, user, auth_kind, route_kind, proxy_id, \
         created_at, updated_at) VALUES ('s1', 'box', 'h', 22, 'u', 'password', 'proxy', ?1, 0, 0)",
        [hidden.id.to_string()],
    ));
}

#[test]
fn deleting_the_account_takes_its_hidden_proxy_and_managed_record() {
    let mut store = Store::open_in_memory().unwrap();
    let (instance, hidden) = imported(&mut store, "Work", Some("d-1"));
    assert_eq!(
        store
            .managed_account_for_delivery("d-1")
            .unwrap()
            .unwrap()
            .instance,
        instance.id
    );
    assert_eq!(
        store.delete_instance(instance.id, false).unwrap(),
        Some(hidden.id)
    );
    assert!(store.any_proxy(hidden.id).unwrap().is_none());
    assert!(store.managed_accounts().unwrap().is_empty());
}

#[test]
fn deliveries_manage_one_account_each() {
    let mut store = Store::open_in_memory().unwrap();
    let (first, _) = imported(&mut store, "Work", Some("d-1"));
    let (second, hidden) = imported(&mut store, "Home", None);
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
    assert!(
        staged
            .manage_account(second.id, "d-1", Timestamp::UNIX_EPOCH)
            .is_err()
    );
    drop(staged);

    let record = store.managed_accounts().unwrap().remove(0);
    assert_eq!(record.instance, first.id);
    assert_eq!(
        (record.proxy_revision, record.acknowledged_revision),
        (0, 0)
    );
    assert!(!record.is_reported);
    store.set_delivery_reported(first.id).unwrap();
    // The server is never told about a revision not applied here.
    store.set_acknowledged_revision(first.id, 2).unwrap();
    assert_eq!(
        store.managed_accounts().unwrap()[0].acknowledged_revision,
        0
    );
    assert!(store.is_proxy_hidden(hidden.id).unwrap());
}
