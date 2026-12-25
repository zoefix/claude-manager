use std::num::NonZeroU16;

use cm_model::{
    Environment, Host, Instance, InstanceId, InstanceName, Locale, Proxy, ProxyId, ProxyName,
    Resources, Timezone,
};
use jiff::Timestamp;

use super::*;
use crate::{CompanyRevision, NewInstanceRecord, StoreError, hidden_proxy_address};

const SEAT: &str = "5d41402abc4b2a76b9719d911017c592ae7f0e1b3d7b8b4c3f0f1e2d3c4b5a69";
const OTHER_SEAT: &str = "0000000000000000000000000000000000000000000000000000000000000001";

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

fn visible(name: &str) -> Proxy {
    proxy(name, Host::parse("proxy.example.com").unwrap(), 1080)
}

fn placeholder() -> Proxy {
    let (host, port) = hidden_proxy_address();
    let id = ProxyId::generate();
    let mut row = proxy(
        &format!("managed-{}", id.as_uuid().simple()),
        host,
        port.get(),
    );
    row.id = id;
    row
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

fn revision(seat: &str, number: u64) -> CompanyRevision {
    CompanyRevision {
        seat: seat.to_owned(),
        revision: number,
    }
}

fn is_refused_as_managed(error: &StoreError) -> bool {
    format!("{error:?}").contains("proxy_managed")
}

#[test]
fn databases_from_before_keep_their_hidden_proxies_and_manage_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..31]).unwrap();
    drop(conn);
    let mut store = Store::open(&path).unwrap();
    let plain = visible("tokyo");
    store.create_proxy(&plain).unwrap();
    let work = account(&mut store, "Work", Some(plain.id));
    assert!(store.company_managed().unwrap().is_empty());
    assert!(!store.is_company_managed(work.id).unwrap());
    assert_eq!(store.company_revision(work.id).unwrap(), None);
}

#[test]
fn a_managed_account_keeps_its_proxy_and_stays_managed() {
    let mut store = Store::open_in_memory().unwrap();
    let mine = visible("mine");
    store.create_proxy(&mine).unwrap();
    let work = account(&mut store, "Work", None);
    assert!(
        store
            .manage_company_proxy(work.id, None, Timestamp::UNIX_EPOCH)
            .unwrap()
    );
    assert!(
        !store
            .manage_company_proxy(work.id, None, Timestamp::UNIX_EPOCH)
            .unwrap(),
        "already managed"
    );
    assert!(store.is_company_managed(work.id).unwrap());
    assert_eq!(store.company_managed().unwrap().len(), 1);

    // Neither a visible proxy nor none at all, even as a restore writes it.
    let mut switched = store.instance(work.id).unwrap().unwrap();
    switched.proxy_id = Some(mine.id);
    let error = store.update_instance(&switched).unwrap_err();
    assert!(is_refused_as_managed(&error), "{error:?}");

    let other = account(&mut store, "Other", Some(mine.id));
    assert!(!store.is_company_managed(other.id).unwrap());
    store.delete_instance(work.id, false).unwrap();
    assert!(store.company_managed().unwrap().is_empty(), "goes with it");
}

#[test]
fn a_visible_proxy_is_copied_and_hidden_for_the_managed_account_alone() {
    let mut store = Store::open_in_memory().unwrap();
    let mine = visible("mine");
    store.create_proxy(&mine).unwrap();
    let work = account(&mut store, "Work", Some(mine.id));
    let home = account(&mut store, "Home", Some(mine.id));
    let copy = placeholder();
    store
        .manage_company_proxy(work.id, Some(&copy), Timestamp::UNIX_EPOCH)
        .unwrap();
    assert_eq!(
        store.instance(work.id).unwrap().unwrap().proxy_id,
        Some(copy.id)
    );
    assert!(store.is_proxy_hidden(copy.id).unwrap());
    assert_eq!(
        store.instance(home.id).unwrap().unwrap().proxy_id,
        Some(mine.id),
        "the user's proxy stays with the other accounts"
    );
    assert_eq!(store.list_proxies().unwrap(), vec![mine.clone()]);

    // A hidden proxy is never copied again.
    assert!(
        store
            .manage_company_proxy(work.id, Some(&placeholder()), Timestamp::UNIX_EPOCH)
            .is_err()
    );
    let error = store
        .manage_company_proxy(home.id, Some(&mine), Timestamp::UNIX_EPOCH)
        .unwrap_err();
    assert!(!format!("{error:?}").contains("proxy.example.com"));
    assert!(
        !store.is_company_managed(home.id).unwrap(),
        "nothing changes when it fails"
    );
}

#[test]
fn company_revisions_replace_or_attach_and_count_per_seat() {
    let mut store = Store::open_in_memory().unwrap();
    let mine = visible("mine");
    store.create_proxy(&mine).unwrap();
    let work = account(&mut store, "Work", None);
    let first = placeholder();
    store
        .attach_company_proxy(work.id, &first, &revision(SEAT, 2))
        .unwrap();
    assert!(store.is_company_managed(work.id).unwrap());
    assert!(store.is_proxy_hidden(first.id).unwrap());
    assert_eq!(
        store.company_revision(work.id).unwrap(),
        Some(revision(SEAT, 2))
    );
    assert!(
        store
            .attach_company_proxy(work.id, &placeholder(), &revision(SEAT, 3))
            .is_err(),
        "a hidden proxy keeps its id"
    );
    store
        .record_company_proxy(
            work.id,
            first.id,
            false,
            &revision(OTHER_SEAT, 1),
            Timestamp::UNIX_EPOCH,
        )
        .unwrap();
    assert_eq!(
        store.company_revision(work.id).unwrap(),
        Some(revision(OTHER_SEAT, 1))
    );
    let (row, is_hidden) = store.any_proxy(first.id).unwrap().unwrap();
    assert!(is_hidden && !row.has_credentials);

    // Another account's hidden proxy, or a visible one, is never recorded as its own.
    let home = account(&mut store, "Home", Some(mine.id));
    assert!(
        store
            .record_company_proxy(
                home.id,
                first.id,
                true,
                &revision(SEAT, 4),
                Timestamp::UNIX_EPOCH
            )
            .is_err()
    );
    assert!(
        store
            .record_company_proxy(
                home.id,
                mine.id,
                true,
                &revision(SEAT, 4),
                Timestamp::UNIX_EPOCH
            )
            .is_err()
    );
    // An account on a visible proxy takes the company's in its place; the user's stays listed.
    let attached = placeholder();
    store
        .attach_company_proxy(home.id, &attached, &revision(SEAT, 4))
        .unwrap();
    assert_eq!(
        store.instance(home.id).unwrap().unwrap().proxy_id,
        Some(attached.id)
    );
    assert_eq!(store.list_proxies().unwrap(), vec![mine]);
}

#[test]
fn seats_and_revisions_are_checked() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work", None);
    assert!(
        store
            .attach_company_proxy(work.id, &placeholder(), &revision("not-a-seat", 1))
            .is_err()
    );
    assert!(
        store
            .attach_company_proxy(work.id, &placeholder(), &revision(SEAT, u64::MAX))
            .is_err()
    );
    assert!(!store.is_company_managed(work.id).unwrap());
    assert!(
        store
            .attach_company_proxy(InstanceId::generate(), &placeholder(), &revision(SEAT, 1))
            .is_err()
    );
}
