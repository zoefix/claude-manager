use std::num::NonZeroU16;

use cm_model::{
    Environment, Host, InstanceName, Locale, Preferences, Proxy, ProxyName, Resources, Slot,
    Timezone,
};
use pretty_assertions::assert_eq;

use super::*;
use crate::{NewInstanceRecord, RestoreRecords};

fn at(milliseconds: i64) -> Timestamp {
    Timestamp::from_millisecond(milliseconds).unwrap()
}

fn server(name: &str) -> SshServerRecord {
    SshServerRecord {
        id: SshServerId::generate(),
        name: name.to_owned(),
        host: format!("{}.example.com", name.to_lowercase()),
        port: 22,
        user: "deploy".into(),
        auth: SshAuthRecord::Password,
        route: SshRouteRecord::Direct,
        host_key: None,
        note: String::new(),
        created_at: at(1_000),
        updated_at: at(1_000),
    }
}

fn key() -> SshAuthRecord {
    SshAuthRecord::Key {
        algorithm: "ssh-ed25519".into(),
        fingerprint: "SHA256:abc".into(),
        public_key: "ssh-ed25519 AAAA cm".into(),
        origin: "generated".into(),
        has_passphrase: false,
    }
}

fn account(store: &mut Store, name: &str) -> InstanceId {
    store
        .create_instance(NewInstanceRecord {
            id: InstanceId::generate(),
            name: InstanceName::parse(name).unwrap(),
            color: None,
            proxy_id: None,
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
        .id
}

fn proxy(store: &mut Store, name: &str) -> ProxyId {
    let proxy = Proxy {
        id: ProxyId::generate(),
        name: ProxyName::parse(name).unwrap(),
        host: Host::parse("proxy.example.com").unwrap(),
        port: NonZeroU16::new(1080).unwrap(),
        has_credentials: false,
        protocol: cm_model::ProxyProtocol::Socks5,
        detail: None,
        front_id: None,
        created_at: at(1),
        updated_at: at(1),
    };
    store.create_proxy(&proxy).unwrap();
    proxy.id
}

fn names(store: &Store) -> Vec<String> {
    store
        .list_ssh_servers()
        .unwrap()
        .into_iter()
        .map(|server| server.name)
        .collect()
}

#[test]
fn servers_round_trip_every_kind_of_sign_in_and_route() {
    let mut store = Store::open_in_memory().unwrap();
    let tokyo = proxy(&mut store, "Tokyo");
    let bastion = server("bastion");
    let mut web = SshServerRecord {
        auth: key(),
        route: SshRouteRecord::Jump(bastion.id),
        host_key: Some("ssh-ed25519 AAAAhost".into()),
        note: "Production web".into(),
        ..server("Web")
    };
    web.port = 2222;
    let db = SshServerRecord {
        route: SshRouteRecord::Proxy(tokyo),
        ..server("db")
    };
    store.create_ssh_server(&bastion, &[]).unwrap();
    store.create_ssh_server(&web, &[]).unwrap();
    store.create_ssh_server(&db, &[]).unwrap();

    assert_eq!(names(&store), ["bastion", "db", "Web"]);
    assert_eq!(store.ssh_server(web.id).unwrap(), Some(web));
    assert_eq!(store.ssh_server(db.id).unwrap(), Some(db));
    assert_eq!(store.ssh_server(SshServerId::generate()).unwrap(), None);
}

#[test]
fn names_are_unique_ignoring_case() {
    let mut store = Store::open_in_memory().unwrap();
    let mut web = server("Web");
    store.create_ssh_server(&web, &[]).unwrap();
    assert!(matches!(
        store.create_ssh_server(&server("WEB"), &[]),
        Err(StoreError::NameTaken(name)) if name == "WEB"
    ));
    let other = server("Other");
    store.create_ssh_server(&other, &[]).unwrap();
    let renamed = SshServerRecord {
        name: "web".into(),
        ..other.clone()
    };
    assert!(matches!(
        store.update_ssh_server(&renamed),
        Err(StoreError::NameTaken(_))
    ));
    web.name = "wEB".into();
    store.update_ssh_server(&web).unwrap();
    assert_eq!(names(&store), ["Other", "wEB"]);
}

#[test]
fn updates_replace_settings_but_keep_creation_time_and_accounts() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let original = SshServerRecord {
        auth: key(),
        host_key: Some("ssh-ed25519 AAAAold".into()),
        ..server("Web")
    };
    store.create_ssh_server(&original, &[work]).unwrap();
    let changed = SshServerRecord {
        host: "10.0.0.5".into(),
        port: 2200,
        user: "root".into(),
        auth: SshAuthRecord::Password,
        host_key: None,
        note: "moved".into(),
        created_at: at(5),
        updated_at: at(9_000),
        ..original.clone()
    };
    store.update_ssh_server(&changed).unwrap();
    let stored = store.ssh_server(original.id).unwrap().unwrap();
    assert_eq!(
        stored,
        SshServerRecord {
            created_at: original.created_at,
            ..changed
        }
    );
    assert_eq!(store.ssh_server_access().unwrap(), [(original.id, work)]);
    assert!(matches!(
        store.update_ssh_server(&server("Missing")),
        Err(StoreError::NotFound {
            what: "SSH server",
            ..
        })
    ));
}

#[test]
fn missing_references_are_refused_and_nothing_is_written() {
    let mut store = Store::open_in_memory().unwrap();
    let jump = SshServerRecord {
        route: SshRouteRecord::Jump(SshServerId::generate()),
        ..server("a")
    };
    let proxied = SshServerRecord {
        route: SshRouteRecord::Proxy(ProxyId::generate()),
        ..server("b")
    };
    assert!(matches!(
        store.create_ssh_server(&jump, &[]),
        Err(StoreError::NotFound {
            what: "SSH server",
            ..
        })
    ));
    assert!(matches!(
        store.create_ssh_server(&proxied, &[]),
        Err(StoreError::NotFound { what: "proxy", .. })
    ));
    assert!(matches!(
        store.create_ssh_server(&server("c"), &[InstanceId::generate()]),
        Err(StoreError::NotFound {
            what: "account",
            ..
        })
    ));
    assert!(store.list_ssh_servers().unwrap().is_empty());
}

#[test]
fn a_server_others_jump_through_is_not_deleted() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let bastion = server("bastion");
    store.create_ssh_server(&bastion, &[work]).unwrap();
    for name in ["web", "Api"] {
        let hop = SshServerRecord {
            route: SshRouteRecord::Jump(bastion.id),
            ..server(name)
        };
        store.create_ssh_server(&hop, &[]).unwrap();
    }
    assert_eq!(
        store.ssh_servers_jumping_through(bastion.id).unwrap(),
        ["Api", "web"]
    );
    assert!(matches!(
        store.delete_ssh_server(bastion.id),
        Err(StoreError::SshServerInUse { servers }) if servers == ["Api", "web"]
    ));

    for server in store.list_ssh_servers().unwrap() {
        if server.id != bastion.id {
            store.delete_ssh_server(server.id).unwrap();
        }
    }
    store.delete_ssh_server(bastion.id).unwrap();
    assert!(store.list_ssh_servers().unwrap().is_empty());
    assert!(store.ssh_server_access().unwrap().is_empty());
    assert!(matches!(
        store.delete_ssh_server(bastion.id),
        Err(StoreError::NotFound { .. })
    ));
}

#[test]
fn access_is_replaced_whole_in_account_order_and_goes_with_the_account() {
    let mut store = Store::open_in_memory().unwrap();
    let first = account(&mut store, "First");
    let second = account(&mut store, "Second");
    let web = server("web");
    let db = server("db");
    store.create_ssh_server(&web, &[]).unwrap();
    store.create_ssh_server(&db, &[first]).unwrap();
    assert_eq!(store.ssh_server_access().unwrap(), [(db.id, first)]);

    store
        .set_ssh_server_access(web.id, &[second, first, second])
        .unwrap();
    let rows_for = |store: &Store, id: SshServerId| -> Vec<InstanceId> {
        store
            .ssh_server_access()
            .unwrap()
            .into_iter()
            .filter(|(server, _)| *server == id)
            .map(|(_, account)| account)
            .collect()
    };
    assert_eq!(rows_for(&store, web.id), [first, second]);

    assert!(matches!(
        store.set_ssh_server_access(web.id, &[first, InstanceId::generate()]),
        Err(StoreError::NotFound {
            what: "account",
            ..
        })
    ));
    assert_eq!(rows_for(&store, web.id), [first, second], "nothing changed");
    assert!(matches!(
        store.set_ssh_server_access(SshServerId::generate(), &[]),
        Err(StoreError::NotFound { .. })
    ));

    store.delete_instance(first, false).unwrap();
    assert_eq!(rows_for(&store, web.id), [second]);
    assert!(rows_for(&store, db.id).is_empty());
    store.set_ssh_server_access(web.id, &[]).unwrap();
    assert!(store.ssh_server_access().unwrap().is_empty());
}

#[test]
fn a_proxy_ssh_servers_use_is_not_deleted() {
    let mut store = Store::open_in_memory().unwrap();
    let tokyo = proxy(&mut store, "Tokyo");
    let db = SshServerRecord {
        route: SshRouteRecord::Proxy(tokyo),
        ..server("db")
    };
    store.create_ssh_server(&db, &[]).unwrap();
    assert_eq!(store.ssh_servers_using_proxy(tokyo).unwrap(), ["db"]);
    assert!(matches!(
        store.delete_proxy(tokyo),
        Err(StoreError::ProxyInUseBySshServers { servers }) if servers == ["db"]
    ));
    store
        .update_ssh_server(&SshServerRecord {
            route: SshRouteRecord::Direct,
            ..db
        })
        .unwrap();
    assert!(store.ssh_servers_using_proxy(tokyo).unwrap().is_empty());
    store.delete_proxy(tokyo).unwrap();
}

#[test]
fn a_reset_erases_every_server_even_chained_ones() {
    let mut store = Store::open_in_memory().unwrap();
    let kept = account(&mut store, "Kept");
    let tokyo = proxy(&mut store, "Tokyo");
    let bastion = SshServerRecord {
        route: SshRouteRecord::Proxy(tokyo),
        ..server("bastion")
    };
    let web = SshServerRecord {
        route: SshRouteRecord::Jump(bastion.id),
        ..server("web")
    };
    store.create_ssh_server(&bastion, &[kept]).unwrap();
    store.create_ssh_server(&web, &[kept]).unwrap();

    let erased = store.erase(&[], &[]).unwrap();
    assert_eq!(erased.ssh_servers, [bastion.id, web.id]);
    assert_eq!(erased.proxies, [tokyo]);
    assert!(store.list_ssh_servers().unwrap().is_empty());
    assert!(store.ssh_server_access().unwrap().is_empty());
    assert_eq!(store.erase(&[], &[]).unwrap().ssh_servers, []);
}

#[test]
fn restored_accounts_come_back_without_ssh_servers() {
    let mut store = Store::open_in_memory().unwrap();
    let restored = account(&mut store, "Restored");
    let untouched = account(&mut store, "Untouched");
    let web = server("web");
    store
        .create_ssh_server(&web, &[restored, untouched])
        .unwrap();
    let instance = store.instance(restored).unwrap().unwrap();
    let records = RestoreRecords {
        proxies: Vec::new(),
        instances: vec![instance],
        folders: Vec::new(),
        port_forwards: Vec::new(),
        next_slot: Slot::new(1).unwrap(),
        preferences: Preferences::default(),
        restored_at: at(1),
    };
    store.stage_restore(&records).unwrap().commit().unwrap();
    assert_eq!(store.ssh_server_access().unwrap(), [(web.id, untouched)]);
    assert_eq!(names(&store), ["web"], "the servers themselves stay");
}
