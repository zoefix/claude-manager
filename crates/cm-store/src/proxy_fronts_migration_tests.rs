use std::num::NonZeroU16;

use cm_model::{
    Environment, Host, Instance, InstanceId, InstanceName, Locale, Proxy, ProxyId, ProxyName,
    ProxyProtocol, Resources, Timezone,
};
use jiff::Timestamp;
use pretty_assertions::assert_eq;

use super::crew_board_migration_tests::{contents, rows_by, schema, version_after};
use super::*;
use crate::{
    NewInstanceRecord, RestoreRecords, SshAuthRecord, SshRouteRecord, SshServerRecord,
    hidden_proxy_address,
};

const OFFERS: &str = include_str!("../migrations/0077_engine_offers.sql");
const FRONTS: &str = include_str!("../migrations/0078_proxy_fronts.sql");

fn proxy(name: &str, front_id: Option<ProxyId>) -> Proxy {
    Proxy {
        id: ProxyId::generate(),
        name: ProxyName::parse(name).unwrap(),
        host: Host::parse("proxy.example.com").unwrap(),
        port: NonZeroU16::new(1080).unwrap(),
        has_credentials: false,
        protocol: ProxyProtocol::Socks5,
        detail: None,
        front_id,
        created_at: Timestamp::UNIX_EPOCH,
        updated_at: Timestamp::UNIX_EPOCH,
    }
}

/// Saves proxies that each go through the one before.
fn route<const N: usize>(store: &mut Store, names: [&str; N]) -> [Proxy; N] {
    let mut front = None;
    names.map(|name| {
        let proxy = proxy(name, front);
        store.create_proxy(&proxy).unwrap();
        front = Some(proxy.id);
        proxy
    })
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

fn records(store: &Store, proxies: Vec<Proxy>) -> RestoreRecords {
    RestoreRecords {
        proxies,
        instances: Vec::new(),
        folders: Vec::new(),
        port_forwards: Vec::new(),
        next_slot: store.next_slot().unwrap(),
        preferences: store.load_preferences().unwrap(),
        restored_at: Timestamp::UNIX_EPOCH,
    }
}

fn restore(store: &mut Store, proxies: Vec<Proxy>) {
    let records = records(store, proxies);
    store.stage_restore(&records).unwrap().commit().unwrap();
}

/// Turns a proxy into a hidden one, as an import does.
fn hide(store: &mut Store, mut proxy: Proxy) -> Result<(), StoreError> {
    (proxy.host, proxy.port) = hidden_proxy_address();
    let id = proxy.id;
    let records = records(store, vec![proxy]);
    let mut staged = store.stage_restore(&records).unwrap();
    staged.hide_proxy(id)?;
    staged.commit()
}

fn is_refused_as_managed(result: Result<(), StoreError>) -> bool {
    format!("{:?}", result.unwrap_err()).contains("proxy_managed")
}

fn names(proxies: &[Proxy]) -> Vec<&str> {
    proxies.iter().map(|proxy| proxy.name.as_str()).collect()
}

/// Every proxy of an older database still connects from this computer, and nothing else changes.
#[test]
fn proxies_from_before_fronts_go_through_none() {
    let before = version_after(FRONTS) - 1;
    assert!(version_after(OFFERS) <= before, "the released ones first");
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..before]).unwrap();
    let visible = ProxyId::generate();
    for (id, name, host, port, hidden) in [
        (visible, "tokyo", "proxy.example.com", 1080, 0),
        (ProxyId::generate(), "managed-1", "hidden.invalid", 1, 1),
    ] {
        conn.execute(
            "INSERT INTO proxies (id, name, host, port, has_credentials, hidden, created_at, \
             updated_at) VALUES (?1, ?2, ?3, ?4, 1, ?5, 0, 0)",
            rusqlite::params![id.to_string(), name, host, port, hidden],
        )
        .unwrap();
    }
    let rows = contents(&conn);
    assert_eq!(rows["proxies"].1.len(), 2);
    drop(conn);

    let store = Store::open(&path).unwrap();
    assert!(backup_path(&path, MIGRATIONS.len()).exists());
    for (table, (columns, rows)) in &rows {
        assert_eq!(&rows_by(&store.conn, table, columns), rows, "{table}");
    }
    let saved = Proxy {
        id: visible,
        has_credentials: true,
        ..proxy("tokyo", None)
    };
    assert_eq!(store.list_proxies().unwrap(), [saved]);
    let fresh = Store::open_in_memory().unwrap();
    assert_eq!(schema(&store.conn), schema(&fresh.conn));
}

#[test]
fn a_proxy_keeps_the_one_it_goes_through() {
    let mut store = Store::open_in_memory().unwrap();
    let [tokyo, mut exit] = route(&mut store, ["Tokyo", "Exit"]);
    assert_eq!(store.proxy(exit.id).unwrap(), Some(exit.clone()));
    assert_eq!(store.proxy_by_name("exit").unwrap(), Some(exit.clone()));
    assert_eq!(store.list_proxies().unwrap(), [exit.clone(), tokyo.clone()]);

    exit.front_id = None;
    store.update_proxy(&exit).unwrap();
    assert_eq!(store.proxy(exit.id).unwrap().unwrap().front_id, None);
    for nonsense in [exit.id, ProxyId::generate()] {
        exit.front_id = Some(nonsense);
        assert!(matches!(
            store.update_proxy(&exit),
            Err(StoreError::Sqlite(_))
        ));
        assert_eq!(store.proxy(exit.id).unwrap().unwrap().front_id, None);
    }
    exit.front_id = Some(tokyo.id);
    store.update_proxy(&exit).unwrap();
    assert_eq!(store.proxy(exit.id).unwrap(), Some(exit));
}

#[test]
fn a_proxy_others_go_through_is_not_deleted() {
    let mut store = Store::open_in_memory().unwrap();
    let tokyo = proxy("Tokyo", None);
    store.create_proxy(&tokyo).unwrap();
    for name in ["osaka", "Kyoto"] {
        store.create_proxy(&proxy(name, Some(tokyo.id))).unwrap();
    }
    assert!(matches!(
        store.delete_proxy(tokyo.id),
        Err(StoreError::ProxyInUseByProxies { proxies }) if proxies == ["Kyoto", "osaka"]
    ));
    for proxy in store.list_proxies().unwrap() {
        if proxy.id != tokyo.id {
            store.delete_proxy(proxy.id).unwrap();
        }
    }
    store.delete_proxy(tokyo.id).unwrap();
}

/// Deleting an account never fails over its proxy, which stays while something else needs it.
#[test]
fn an_account_leaves_a_proxy_that_is_still_needed() {
    let mut store = Store::open_in_memory().unwrap();
    let [tokyo, exit] = route(&mut store, ["Tokyo", "Exit"]);
    let first = account(&mut store, "First", Some(tokyo.id));
    assert_eq!(store.delete_instance(first.id, true).unwrap(), None);
    assert!(store.proxy(tokyo.id).unwrap().is_some());

    let server = SshServerRecord {
        id: cm_model::SshServerId::generate(),
        name: "db".into(),
        host: "db.example.com".into(),
        port: 22,
        user: "deploy".into(),
        auth: SshAuthRecord::Password,
        route: SshRouteRecord::Proxy(exit.id),
        host_key: None,
        note: String::new(),
        created_at: Timestamp::UNIX_EPOCH,
        updated_at: Timestamp::UNIX_EPOCH,
    };
    store.create_ssh_server(&server, &[]).unwrap();
    let second = account(&mut store, "Second", Some(exit.id));
    assert_eq!(store.delete_instance(second.id, true).unwrap(), None);
    store.delete_ssh_server(server.id).unwrap();

    let third = account(&mut store, "Third", Some(exit.id));
    let deleted = store.delete_instance(third.id, true).unwrap();
    assert_eq!(deleted, Some(exit.id));
    let fourth = account(&mut store, "Fourth", Some(tokyo.id));
    let deleted = store.delete_instance(fourth.id, true).unwrap();
    assert_eq!(deleted, Some(tokyo.id));
}

#[test]
fn a_hidden_proxy_is_no_part_of_a_route() {
    let mut store = Store::open_in_memory().unwrap();
    let hidden = proxy("managed-1", None);
    hide(&mut store, hidden.clone()).unwrap();
    let mut exit = proxy("Exit", Some(hidden.id));
    assert!(is_refused_as_managed(store.create_proxy(&exit)));
    exit.front_id = None;
    store.create_proxy(&exit).unwrap();
    exit.front_id = Some(hidden.id);
    assert!(is_refused_as_managed(store.update_proxy(&exit)));

    let [front, _] = route(&mut store, ["managed-2", "Other"]);
    assert!(is_refused_as_managed(hide(&mut store, front.clone())));
    assert!(!store.is_proxy_hidden(front.id).unwrap());
    let sql = "UPDATE proxies SET front_id = ?2 WHERE id = ?1";
    let ids = [hidden.id.to_string(), exit.id.to_string()];
    assert!(store.conn.execute(sql, ids).is_err());
}

#[test]
fn a_restore_brings_routes_back_in_any_order() {
    let mut store = Store::open_in_memory().unwrap();
    let [tokyo, relay, exit] = route(&mut store, ["Tokyo", "Relay", "Exit"]);
    let saved = store.list_proxies().unwrap();
    for proxies in [
        vec![exit.clone(), relay.clone(), tokyo.clone()],
        vec![tokyo.clone(), relay.clone(), exit.clone()],
    ] {
        let mut fresh = Store::open_in_memory().unwrap();
        for store in [&mut fresh, &mut store] {
            restore(store, proxies.clone());
            assert_eq!(store.list_proxies().unwrap(), saved);
        }
    }

    // The other way round, on top of what is there.
    let turned = [
        Proxy {
            front_id: Some(exit.id),
            ..tokyo.clone()
        },
        Proxy {
            front_id: None,
            ..exit.clone()
        },
    ];
    restore(&mut store, turned.to_vec());
    assert_eq!(store.proxy(tokyo.id).unwrap(), Some(turned[0].clone()));
    assert_eq!(store.proxy(exit.id).unwrap(), Some(turned[1].clone()));
    assert_eq!(store.proxy(relay.id).unwrap(), Some(relay));

    let records = records(&store, vec![proxy("Lost", Some(ProxyId::generate()))]);
    assert!(store.stage_restore(&records).is_err());
    assert!(store.proxy_by_name("Lost").unwrap().is_none());
}

#[test]
fn a_reset_keeps_the_whole_route_of_an_account_that_stays() {
    let mut store = Store::open_in_memory().unwrap();
    let [_, relay, exit] = route(&mut store, ["Tokyo", "Relay", "Exit"]);
    let beside = proxy("Beside", Some(relay.id));
    store.create_proxy(&beside).unwrap();
    let unused = route(&mut store, ["Zagreb", "Athens", "Madrid"]);
    let kept = account(&mut store, "Kept", Some(exit.id));

    let erased = store.erase(&[], &[]).unwrap();
    let mut expected = [beside.id, unused[0].id, unused[1].id, unused[2].id];
    let mut found = erased.proxies;
    expected.sort_unstable();
    found.sort_unstable();
    assert_eq!(found, expected);
    let left = store.list_proxies().unwrap();
    assert_eq!(names(&left), ["Exit", "Relay", "Tokyo"]);
    assert_eq!(left[0], exit);
    assert_eq!(left[1], relay);

    assert_eq!(store.erase(&[kept.id], &[]).unwrap().proxies.len(), 3);
    assert!(store.list_proxies().unwrap().is_empty());
}
