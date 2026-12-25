//! Restoring a backup: rows replace those with the same id, folders merge by path, and the
//! whole restore is one transaction.
#![allow(clippy::unwrap_used)]

use std::num::NonZeroU16;

use cm_model::{
    Color, Environment, Folder, FolderId, FolderIdentity, Host, Instance, InstanceId, InstanceName,
    LanguagePreference, Locale, Preferences, Proxy, ProxyId, ProxyName, Resources, Slot, Timezone,
};
use cm_store::{FolderRecord, NewInstanceRecord, RestoreRecords, Store, StoreError};
use jiff::{SignedDuration, Timestamp};
use pretty_assertions::assert_eq;

fn then() -> Timestamp {
    Timestamp::from_millisecond(1_700_000_000_000).unwrap()
}

fn now() -> Timestamp {
    then() + SignedDuration::from_hours(24)
}

fn slot(number: u32) -> Slot {
    Slot::new(number).unwrap()
}

fn proxy(name: &str) -> Proxy {
    Proxy {
        id: ProxyId::generate(),
        name: ProxyName::parse(name).unwrap(),
        host: Host::parse("proxy.example.com").unwrap(),
        port: NonZeroU16::new(1080).unwrap(),
        has_credentials: true,
        protocol: cm_model::ProxyProtocol::Socks5,
        detail: None,
        front_id: None,
        created_at: then(),
        updated_at: then(),
    }
}

fn instance(name: &str, number: u32, proxy_id: Option<ProxyId>) -> Instance {
    Instance {
        id: InstanceId::generate(),
        slot: slot(number),
        name: InstanceName::parse(name).unwrap(),
        color: Color::Teal,
        proxy_id,
        environment: Environment {
            timezone: Timezone::parse("Asia/Taipei").unwrap(),
            locale: Locale::parse("zh_TW.UTF-8").unwrap(),
        },
        resources: Resources::DEFAULT,
        proxy_location_override: None,
        follow_proxy_region: Some(false),
        is_timezone_settled: true,
        hardware: cm_model::HardwareProfile::generate(
            cm_model::HardwareArch::host(),
            [0x22; 32],
            &[],
        )
        .expect("the catalog builds a profile"),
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
        sort_order: number,
        created_at: then(),
        updated_at: then(),
    }
}

fn folder(path: &str, instances: &[InstanceId]) -> FolderRecord {
    FolderRecord {
        folder: Folder {
            id: FolderId::generate(),
            path: path.to_owned(),
            identity: FolderIdentity {
                file_id: 42,
                birth_ns: 7,
            },
            created_at: now(),
        },
        instances: instances.to_vec(),
        read_only: Vec::new(),
    }
}

fn records(proxies: Vec<Proxy>, instances: Vec<Instance>, next_slot: u32) -> RestoreRecords {
    RestoreRecords {
        proxies,
        instances,
        folders: Vec::new(),
        port_forwards: Vec::new(),
        next_slot: slot(next_slot),
        preferences: Preferences::default(),
        restored_at: now(),
    }
}

fn restore(store: &mut Store, records: &RestoreRecords) -> Result<(), StoreError> {
    store.stage_restore(records)?.commit()
}

fn new_record(name: &str) -> NewInstanceRecord {
    NewInstanceRecord {
        id: InstanceId::generate(),
        name: InstanceName::parse(name).unwrap(),
        color: None,
        proxy_id: None,
        environment: Environment {
            timezone: Timezone::utc(),
            locale: Locale::parse("en_US.UTF-8").unwrap(),
        },
        resources: Resources::DEFAULT,
        hardware: cm_model::HardwareProfile::generate(
            cm_model::HardwareArch::host(),
            [0x22; 32],
            &[],
        )
        .expect("the catalog builds a profile"),
        share_sessions: true,
        sync_host_sessions: false,
        claude_version: None,
        disk_location: None,
        has_claude: true,
        has_codex: false,
        created_at: now(),
    }
}

#[test]
fn restores_everything_into_an_empty_store() {
    let mut store = Store::open_in_memory().unwrap();
    let tokyo = proxy("tokyo");
    let work = instance("Work", 1, Some(tokyo.id));
    let home = instance("Home", 3, None);
    let mut restored = records(vec![tokyo.clone()], vec![work.clone(), home.clone()], 4);
    restored.folders = vec![folder("/Users/me/project", &[work.id, home.id])];
    restored.preferences = Preferences {
        language: LanguagePreference::ZhTw,
        idle_stop_minutes: 5,
        ..Preferences::default()
    };
    restore(&mut store, &restored).unwrap();

    assert_eq!(store.list_proxies().unwrap(), vec![tokyo]);
    assert_eq!(
        store.list_instances().unwrap(),
        vec![work.clone(), home.clone()]
    );
    let folders = store.list_folders().unwrap();
    assert_eq!(folders.len(), 1);
    assert_eq!(folders[0].folder, restored.folders[0].folder);
    let mut both = vec![work.id, home.id];
    both.sort();
    assert_eq!(folders[0].instances, both);
    assert_eq!(store.next_slot().unwrap(), slot(4));
    assert_eq!(store.load_preferences().unwrap(), restored.preferences);
    let next = store.create_instance(new_record("Later")).unwrap();
    assert_eq!(
        next.slot,
        slot(4),
        "slots in the backup are never handed out again"
    );
}

#[test]
fn existing_accounts_keep_their_slot_creation_time_and_disk() {
    let mut store = Store::open_in_memory().unwrap();
    let created = store.create_instance(new_record("Work")).unwrap();
    let mut grown = created.clone();
    grown.resources.disk_gib = 64;
    store.update_instance(&grown).unwrap();

    let restored = Instance {
        id: created.id,
        slot: slot(9),
        name: InstanceName::parse("Office").unwrap(),
        resources: Resources {
            cpus: 2,
            memory_mib: 8192,
            disk_gib: 32,
        },
        hardware: cm_model::HardwareProfile::default(),
        created_at: then(),
        updated_at: then(),
        ..instance("Office", 9, None)
    };
    restore(&mut store, &records(Vec::new(), vec![restored], 10)).unwrap();

    let stored = store.instance(created.id).unwrap().unwrap();
    assert_eq!(stored.slot, created.slot);
    assert_eq!(stored.created_at, created.created_at);
    assert_eq!(stored.name.as_str(), "Office");
    assert_eq!(stored.resources.cpus, 2);
    assert_eq!(stored.resources.memory_mib, 8192);
    assert_eq!(stored.resources.disk_gib, 64, "disks never shrink");
    assert_eq!(stored.updated_at, then());
}

#[test]
fn restored_accounts_come_back_without_lan_access_and_others_keep_theirs() {
    let mut store = Store::open_in_memory().unwrap();
    let mut existing = store.create_instance(new_record("Work")).unwrap();
    let mut untouched = store.create_instance(new_record("Home")).unwrap();
    for instance in [&mut existing, &mut untouched] {
        instance.lan_access = true;
        store.update_instance(instance).unwrap();
    }
    let replaced = Instance {
        id: existing.id,
        lan_access: true,
        ..instance("Work", 1, None)
    };
    let added = Instance {
        lan_access: true,
        ..instance("Added", 5, None)
    };
    restore(
        &mut store,
        &records(Vec::new(), vec![replaced, added.clone()], 6),
    )
    .unwrap();

    assert!(!store.instance(existing.id).unwrap().unwrap().lan_access);
    assert!(!store.instance(added.id).unwrap().unwrap().lan_access);
    assert!(store.instance(untouched.id).unwrap().unwrap().lan_access);
}

#[test]
fn restored_accounts_keep_the_launch_options_the_backup_holds() {
    let mut store = Store::open_in_memory().unwrap();
    let mut existing = store.create_instance(new_record("Work")).unwrap();
    existing.claude_options = vec!["skip-permissions".into()];
    store.update_instance(&existing).unwrap();
    let replaced = Instance {
        id: existing.id,
        claude_options: vec!["chrome".into()],
        ..instance("Work", 1, None)
    };
    let added = Instance {
        claude_options: vec!["chrome".into(), "from-a-newer-version".into()],
        ..instance("Added", 5, None)
    };
    restore(
        &mut store,
        &records(Vec::new(), vec![replaced, added.clone()], 6),
    )
    .unwrap();

    let options = |id| store.instance(id).unwrap().unwrap().claude_options;
    assert_eq!(options(existing.id), ["chrome"]);
    assert_eq!(options(added.id), ["chrome", "from-a-newer-version"]);
}

#[test]
fn restored_rows_may_trade_names() {
    let mut store = Store::open_in_memory().unwrap();
    let first = proxy("first");
    let second = proxy("second");
    store.create_proxy(&first).unwrap();
    store.create_proxy(&second).unwrap();
    let swapped = vec![
        Proxy {
            name: ProxyName::parse("second").unwrap(),
            ..first.clone()
        },
        Proxy {
            name: ProxyName::parse("first").unwrap(),
            ..second.clone()
        },
    ];
    restore(&mut store, &records(swapped, Vec::new(), 1)).unwrap();
    assert_eq!(
        store.proxy(first.id).unwrap().unwrap().name.as_str(),
        "second"
    );
    assert_eq!(
        store.proxy(second.id).unwrap().unwrap().name.as_str(),
        "first"
    );
}

#[test]
fn a_name_held_by_another_row_fails_the_whole_restore() {
    let mut store = Store::open_in_memory().unwrap();
    store.create_proxy(&proxy("Tokyo")).unwrap();
    let fine = proxy("osaka");
    let clashing = proxy("TOKYO");
    let failed = restore(
        &mut store,
        &records(vec![fine.clone(), clashing], Vec::new(), 1),
    );
    assert!(matches!(failed, Err(StoreError::NameTaken(name)) if name == "TOKYO"));
    assert!(
        store.proxy(fine.id).unwrap().is_none(),
        "nothing was written"
    );
}

#[test]
fn folders_merge_by_path() {
    let mut store = Store::open_in_memory().unwrap();
    let one = store.create_instance(new_record("One")).unwrap();
    let two = instance("Two", 2, None);
    let existing = folder("/Users/me/project", &[one.id]);
    store
        .create_folder(&existing.folder, &existing.instances, &existing.read_only)
        .unwrap();

    let mut restored = records(Vec::new(), vec![two.clone()], 3);
    let mut same_path = folder("/Users/me/project", &[two.id]);
    same_path.folder.identity = FolderIdentity {
        file_id: 0,
        birth_ns: 0,
    };
    restored.folders = vec![same_path, folder("/Users/me/other", &[two.id])];
    restore(&mut store, &restored).unwrap();

    let folders = store.list_folders().unwrap();
    assert_eq!(folders.len(), 2);
    let project = store.folder_by_path("/Users/me/project").unwrap().unwrap();
    assert_eq!(project.folder, existing.folder, "the shared folder is kept");
    let mut both = vec![one.id, two.id];
    both.sort();
    assert_eq!(project.instances, both);
    let other = store.folder_by_path("/Users/me/other").unwrap().unwrap();
    assert_eq!(other.folder, restored.folders[1].folder);
    assert_eq!(other.instances, vec![two.id]);
}

#[test]
fn restored_accounts_only_read_as_the_backup_says_and_shared_ones_keep_theirs() {
    let mut store = Store::open_in_memory().unwrap();
    let one = store.create_instance(new_record("One")).unwrap();
    let two = instance("Two", 2, None);
    let existing = folder("/Users/me/project", &[one.id]);
    store
        .create_folder(&existing.folder, &existing.instances, &[one.id])
        .unwrap();

    let mut restored = records(Vec::new(), vec![two.clone()], 3);
    let mut kept = folder("/Users/me/project", &[one.id, two.id]);
    kept.read_only = vec![two.id];
    let fresh = folder("/Users/me/other", &[two.id]);
    restored.folders = vec![kept, fresh];
    restore(&mut store, &restored).unwrap();
    let read_only =
        |store: &Store, path: &str| store.folder_by_path(path).unwrap().unwrap().read_only;
    let mut both = vec![one.id, two.id];
    both.sort();
    assert_eq!(
        read_only(&store, "/Users/me/project"),
        both,
        "a restore never lets an account that only reads write"
    );
    assert!(read_only(&store, "/Users/me/other").is_empty());

    // Accounts that see a folder already keep what they may do.
    restored.folders[0].read_only.clear();
    restored.folders[1].read_only = vec![two.id];
    restore(&mut store, &restored).unwrap();
    assert_eq!(read_only(&store, "/Users/me/project"), both);
    assert!(read_only(&store, "/Users/me/other").is_empty());
}

#[test]
fn dropping_a_staged_restore_changes_nothing() {
    let mut store = Store::open_in_memory().unwrap();
    let tokyo = proxy("tokyo");
    let mut restored = records(
        vec![tokyo.clone()],
        vec![instance("Work", 1, Some(tokyo.id))],
        2,
    );
    restored.preferences.menu_bar = false;
    let staged = store.stage_restore(&restored).unwrap();
    drop(staged);

    assert!(store.list_proxies().unwrap().is_empty());
    assert!(store.list_instances().unwrap().is_empty());
    assert_eq!(store.next_slot().unwrap(), Slot::FIRST);
    assert_eq!(store.load_preferences().unwrap(), Preferences::default());
}

#[test]
fn the_next_slot_never_goes_down() {
    let mut store = Store::open_in_memory().unwrap();
    for name in ["One", "Two", "Three", "Four"] {
        store.create_instance(new_record(name)).unwrap();
    }
    restore(&mut store, &records(Vec::new(), Vec::new(), 2)).unwrap();
    assert_eq!(store.next_slot().unwrap(), slot(5));
}
