use std::num::NonZeroU16;

use cm_model::{
    Environment, Host, InstanceName, Locale, Proxy, ProxyName, ProxyProtocol, Resources,
};
use jiff::Timestamp;
use pretty_assertions::assert_eq;

use super::*;
use crate::{CompanyRevision, NewInstanceRecord, RestoreRecords, hidden_proxy_address};

fn zone(name: &str) -> Timezone {
    Timezone::parse(name).unwrap()
}

fn row(id: ProxyId, name: &str) -> Proxy {
    Proxy {
        id,
        name: ProxyName::parse(name).unwrap(),
        host: Host::parse("proxy.example.com").unwrap(),
        port: NonZeroU16::new(1080).unwrap(),
        has_credentials: false,
        protocol: ProxyProtocol::Socks5,
        detail: None,
        front_id: None,
        created_at: Timestamp::UNIX_EPOCH,
        updated_at: Timestamp::UNIX_EPOCH,
    }
}

fn proxy(store: &mut Store, name: &str, front: Option<&Proxy>) -> Proxy {
    let proxy = Proxy {
        front_id: front.map(|front| front.id),
        ..row(ProxyId::generate(), name)
    };
    store.create_proxy(&proxy).unwrap();
    proxy
}

/// The row of a hidden proxy still to be saved.
fn hidden() -> Proxy {
    let id = ProxyId::generate();
    let (host, port) = hidden_proxy_address();
    Proxy {
        host,
        port,
        ..row(id, &format!("managed-{}", id.as_uuid().simple()))
    }
}

fn account(store: &mut Store, name: &str, proxy: Option<&Proxy>) -> Instance {
    store
        .create_instance(NewInstanceRecord {
            id: InstanceId::generate(),
            name: InstanceName::parse(name).unwrap(),
            color: None,
            proxy_id: proxy.map(|proxy| proxy.id),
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

/// Has `by` confirm the account's time zone, which was Asia/Taipei before.
fn confirm(store: &mut Store, id: InstanceId, follow: RegionFollow, by: &Proxy) -> Instance {
    let account = store.instance(id).unwrap().unwrap();
    let region = Region {
        follow,
        confirmed_by: Some(by.id),
        before: Some(zone("Asia/Taipei")),
    };
    store.update_with_region(&account, &region).unwrap()
}

/// A new account on `proxy`, confirmed by it.
fn confirmed(store: &mut Store, name: &str, follow: RegionFollow, proxy: &Proxy) -> InstanceId {
    let id = account(store, name, Some(proxy)).id;
    assert!(confirm(store, id, follow, proxy).is_timezone_settled);
    id
}

fn region(store: &Store, id: InstanceId) -> Region {
    store.region(id).unwrap().unwrap().1
}

fn is_settled(store: &Store, id: InstanceId) -> bool {
    store.instance(id).unwrap().unwrap().is_timezone_settled
}

fn records(store: &Store, proxies: Vec<Proxy>, instances: Vec<Instance>) -> RestoreRecords {
    RestoreRecords {
        proxies,
        instances,
        folders: Vec::new(),
        port_forwards: Vec::new(),
        next_slot: store.next_slot().unwrap(),
        preferences: store.load_preferences().unwrap(),
        restored_at: Timestamp::UNIX_EPOCH,
    }
}

fn restore(store: &mut Store, proxies: Vec<Proxy>, instances: Vec<Instance>) {
    let records = records(store, proxies, instances);
    store.stage_restore(&records).unwrap().commit().unwrap();
}

#[test]
fn only_the_persons_choice_is_told() {
    for (follow, told) in [
        (RegionFollow::Undecided, None),
        (RegionFollow::Timezone, None),
        (RegionFollow::Both, Some(true)),
        (RegionFollow::Own, Some(false)),
    ] {
        assert_eq!(follow.shown(), told, "{follow:?}");
    }
    for (told, follow) in [
        (None, RegionFollow::Undecided),
        (Some(true), RegionFollow::Both),
        (Some(false), RegionFollow::Own),
    ] {
        assert_eq!(RegionFollow::said(told), follow);
    }
}

#[test]
fn a_new_account_is_undecided() {
    let mut store = Store::open_in_memory().unwrap();
    let tokyo = proxy(&mut store, "Tokyo", None);
    let work = account(&mut store, "Work", Some(&tokyo));
    assert_eq!(work.follow_proxy_region, None);
    assert!(!work.is_timezone_settled);
    assert_eq!(store.instance(work.id).unwrap(), Some(work.clone()));
    let found = store.region(work.id).unwrap();
    assert_eq!(found, Some((work, Region::default())));
    assert_eq!(store.region(InstanceId::generate()).unwrap(), None);
}

#[test]
fn an_account_and_its_region_are_saved_together() {
    let mut store = Store::open_in_memory().unwrap();
    let tokyo = proxy(&mut store, "Tokyo", None);
    let mut work = account(&mut store, "Work", Some(&tokyo));
    work.environment.timezone = zone("Asia/Tokyo");
    for (follow, confirmed_by, told, is_settled) in [
        (RegionFollow::Own, None, Some(false), true),
        (RegionFollow::Both, None, Some(true), false),
        (RegionFollow::Both, Some(tokyo.id), Some(true), true),
        (RegionFollow::Timezone, None, None, false),
        (RegionFollow::Timezone, Some(tokyo.id), None, true),
        (RegionFollow::Undecided, None, None, false),
    ] {
        let region = Region {
            follow,
            confirmed_by,
            before: confirmed_by.map(|_| zone("Asia/Taipei")),
        };
        let saved = store.update_with_region(&work, &region).unwrap();
        let expected = Instance {
            follow_proxy_region: told,
            is_timezone_settled: is_settled,
            ..work.clone()
        };
        assert_eq!(saved, expected, "{region:?}");
        assert_eq!(store.region(work.id).unwrap(), Some((saved, region)));
    }
}

#[test]
fn all_accounts_come_in_display_order() {
    let mut store = Store::open_in_memory().unwrap();
    let tokyo = proxy(&mut store, "Tokyo", None);
    let mut last = account(&mut store, "Last", None);
    let first = confirmed(&mut store, "First", RegionFollow::Both, &tokyo);
    last.sort_order = 5;
    store.update_instance(&last).unwrap();
    let expected = [first, last.id].map(|id| store.region(id).unwrap().unwrap());
    assert_eq!(store.regions().unwrap(), expected);
}

#[test]
fn a_save_that_is_refused_changes_nothing() {
    let mut store = Store::open_in_memory().unwrap();
    account(&mut store, "Taken", None);
    let work = account(&mut store, "Work", None);
    let own = Region {
        follow: RegionFollow::Own,
        ..Region::default()
    };
    let clashing = Instance {
        name: InstanceName::parse("taken").unwrap(),
        ..work.clone()
    };
    let refused = store.update_with_region(&clashing, &own);
    assert!(matches!(refused, Err(StoreError::NameTaken(_))));
    let missing = Instance {
        id: InstanceId::generate(),
        name: InstanceName::parse("Missing").unwrap(),
        ..work.clone()
    };
    let refused = store.update_with_region(&missing, &own);
    assert!(matches!(refused, Err(StoreError::NotFound { .. })));
    let found = store.region(work.id).unwrap();
    assert_eq!(found, Some((work, Region::default())));
}

#[test]
fn a_confirmation_counts_only_with_the_proxy_that_gave_it() {
    let mut store = Store::open_in_memory().unwrap();
    let [tokyo, osaka] = ["Tokyo", "Osaka"].map(|name| proxy(&mut store, name, None));
    let id = confirmed(&mut store, "Work", RegionFollow::Both, &tokyo);
    let mut work = store.instance(id).unwrap().unwrap();
    for (used, is_confirmed) in [
        (Some(osaka.id), false),
        (None, false),
        (Some(tokyo.id), true),
        (Some(osaka.id), false),
    ] {
        work.proxy_id = used;
        store.update_instance(&work).unwrap();
        assert_eq!(is_settled(&store, id), is_confirmed, "{used:?}");
        assert_eq!(region(&store, id).confirmed_by, Some(tokyo.id));
    }

    store.delete_proxy(tokyo.id).unwrap();
    let left = Region {
        follow: RegionFollow::Both,
        confirmed_by: None,
        before: Some(zone("Asia/Taipei")),
    };
    assert_eq!(region(&store, id), left);
}

#[test]
fn a_proxy_that_is_gone_confirms_nothing() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work", None);
    let both = Region {
        follow: RegionFollow::Both,
        ..Region::default()
    };
    let gone = Region {
        confirmed_by: Some(ProxyId::generate()),
        ..both.clone()
    };
    let saved = store.update_with_region(&work, &gone).unwrap();
    assert!(!saved.is_timezone_settled);
    assert_eq!(region(&store, work.id), both);
}

#[test]
fn saving_only_the_account_leaves_its_region_alone() {
    let mut store = Store::open_in_memory().unwrap();
    let tokyo = proxy(&mut store, "Tokyo", None);
    let id = confirmed(&mut store, "Work", RegionFollow::Timezone, &tokyo);
    let (work, kept) = store.region(id).unwrap().unwrap();
    for told in [Some(false), Some(true), None] {
        let mut edited = Instance {
            follow_proxy_region: told,
            is_timezone_settled: false,
            ..work.clone()
        };
        edited.environment.timezone = zone("Europe/Berlin");
        store.update_instance(&edited).unwrap();
        let (found, region) = store.region(id).unwrap().unwrap();
        assert_eq!(region, kept);
        assert_eq!(found.environment, edited.environment);
        assert!(found.follow_proxy_region.is_none() && found.is_timezone_settled);
    }
}

#[test]
fn a_changed_way_forgets_what_was_confirmed_through_it() {
    let mut store = Store::open_in_memory().unwrap();
    let tokyo = proxy(&mut store, "Tokyo", None);
    let relay = proxy(&mut store, "Relay", Some(&tokyo));
    let exit = proxy(&mut store, "Exit", Some(&relay));
    let other = proxy(&mut store, "Other", None);
    let direct = confirmed(&mut store, "Direct", RegionFollow::Timezone, &tokyo);
    let behind = confirmed(&mut store, "Behind", RegionFollow::Both, &exit);
    let own = confirmed(&mut store, "Own", RegionFollow::Own, &tokyo);
    let beside = confirmed(&mut store, "Beside", RegionFollow::Both, &other);
    let moved = account(&mut store, "Moved", Some(&other)).id;
    confirm(&mut store, moved, RegionFollow::Both, &tokyo);

    assert!(store.forget_confirmed(&BTreeSet::new()).unwrap().is_empty());
    let changed = BTreeSet::from([tokyo.id]);
    let unsettled = store.forget_confirmed(&changed).unwrap();
    assert_eq!(unsettled, [direct, behind], "of the others nothing shows");
    for (id, follow) in [
        (direct, RegionFollow::Timezone),
        (behind, RegionFollow::Both),
        (own, RegionFollow::Own),
        (moved, RegionFollow::Both),
    ] {
        let left = Region {
            follow,
            confirmed_by: None,
            before: Some(zone("Asia/Taipei")),
        };
        assert_eq!(region(&store, id), left);
        assert_eq!(is_settled(&store, id), id == own);
    }
    assert!(is_settled(&store, beside));
    assert!(store.forget_confirmed(&changed).unwrap().is_empty());

    confirm(&mut store, behind, RegionFollow::Both, &exit);
    let route = BTreeSet::from([tokyo.id, relay.id, exit.id]);
    let unsettled = store.forget_confirmed(&route).unwrap();
    assert_eq!(unsettled, [behind], "once, however many of them changed");
}

#[test]
fn a_hidden_copy_keeps_what_its_proxy_confirmed() {
    let mut store = Store::open_in_memory().unwrap();
    let [mine, other] = ["Mine", "Other"].map(|name| proxy(&mut store, name, None));
    let work = confirmed(&mut store, "Work", RegionFollow::Both, &mine);
    let home = confirmed(&mut store, "Home", RegionFollow::Both, &mine);
    let moved = account(&mut store, "Moved", Some(&mine)).id;
    confirm(&mut store, moved, RegionFollow::Both, &other);
    let now = Timestamp::UNIX_EPOCH;
    let copy = hidden();
    store.manage_company_proxy(work, Some(&copy), now).unwrap();
    store.manage_company_proxy(home, None, now).unwrap();
    store
        .manage_company_proxy(moved, Some(&hidden()), now)
        .unwrap();

    assert_eq!(region(&store, work).confirmed_by, Some(copy.id));
    assert_eq!(region(&store, home).confirmed_by, Some(mine.id));
    assert!(is_settled(&store, work) && is_settled(&store, home));
    assert_eq!(region(&store, moved).confirmed_by, Some(other.id));
    assert!(!is_settled(&store, moved), "not by its own proxy");
}

#[test]
fn a_proxy_from_the_company_has_to_confirm_anew() {
    let mut store = Store::open_in_memory().unwrap();
    let mine = proxy(&mut store, "Mine", None);
    let work = confirmed(&mut store, "Work", RegionFollow::Both, &mine);
    let revision = CompanyRevision {
        seat: "0".repeat(64),
        revision: 1,
    };
    let theirs = hidden();
    store
        .attach_company_proxy(work, &theirs, &revision)
        .unwrap();
    let account = store.instance(work).unwrap().unwrap();
    assert_eq!(account.proxy_id, Some(theirs.id));
    assert_eq!(account.follow_proxy_region, Some(true));
    assert!(!account.is_timezone_settled);
}

#[test]
fn a_restore_brings_the_choice_but_no_confirmation() {
    let mut store = Store::open_in_memory().unwrap();
    let tokyo = proxy(&mut store, "Tokyo", None);
    let id = account(&mut store, "Work", Some(&tokyo)).id;
    for (told, follow) in [
        (Some(true), RegionFollow::Both),
        (Some(false), RegionFollow::Own),
        (None, RegionFollow::Undecided),
    ] {
        let restored = Instance {
            follow_proxy_region: told,
            ..confirm(&mut store, id, RegionFollow::Timezone, &tokyo)
        };
        assert!(restored.is_timezone_settled);
        restore(&mut store, Vec::new(), vec![restored.clone()]);
        let mut fresh = Store::open_in_memory().unwrap();
        restore(&mut fresh, vec![tokyo.clone()], vec![restored]);
        let expected = Region {
            follow,
            ..Region::default()
        };
        for store in [&store, &fresh] {
            let (account, region) = store.region(id).unwrap().unwrap();
            assert_eq!(region, expected);
            assert_eq!(account.follow_proxy_region, told);
            assert_eq!(account.is_timezone_settled, told == Some(false));
        }
    }
}

/// Its address, its secret or what it goes through may be another one than before.
#[test]
fn a_restored_proxy_has_to_confirm_anew_for_every_account() {
    let mut store = Store::open_in_memory().unwrap();
    let tokyo = proxy(&mut store, "Tokyo", None);
    let relay = proxy(&mut store, "Relay", Some(&tokyo));
    let exit = proxy(&mut store, "Exit", Some(&relay));
    let other = proxy(&mut store, "Other", None);
    let direct = confirmed(&mut store, "Direct", RegionFollow::Both, &tokyo);
    let behind = confirmed(&mut store, "Behind", RegionFollow::Both, &exit);
    let beside = confirmed(&mut store, "Beside", RegionFollow::Both, &other);
    let elsewhere = Proxy {
        host: Host::parse("elsewhere.example.com").unwrap(),
        ..tokyo
    };
    let records = records(&store, vec![elsewhere], Vec::new());
    drop(store.stage_restore(&records).unwrap());
    for id in [direct, behind, beside] {
        assert!(is_settled(&store, id), "nothing was written");
    }

    store.stage_restore(&records).unwrap().commit().unwrap();
    for id in [direct, behind] {
        assert!(!is_settled(&store, id));
        assert_eq!(region(&store, id).confirmed_by, None);
        assert_eq!(region(&store, id).follow, RegionFollow::Both);
    }
    assert!(is_settled(&store, beside));
}

#[test]
fn a_value_that_cannot_be_read_does_not_fail_the_account() {
    let mut store = Store::open_in_memory().unwrap();
    let tokyo = proxy(&mut store, "Tokyo", None);
    let id = confirmed(&mut store, "Work", RegionFollow::Both, &tokyo);
    store
        .conn
        .execute_batch(
            "PRAGMA foreign_keys = OFF; PRAGMA ignore_check_constraints = ON; \
             UPDATE instances SET region_follow = 'sometimes', region_proxy_id = 'tokyo', \
             region_before = 'Nowhere/Land';",
        )
        .unwrap();
    let (account, region) = store.region(id).unwrap().unwrap();
    assert_eq!(region, Region::default());
    assert_eq!(account.follow_proxy_region, None);
    assert!(!account.is_timezone_settled);
    assert_eq!(store.list_instances().unwrap(), [account]);
}
