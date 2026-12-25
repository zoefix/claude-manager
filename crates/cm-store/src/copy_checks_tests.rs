use cm_model::{Environment, Instance, InstanceId, InstanceName, Locale, Resources, Timezone};
use jiff::Timestamp;

use super::*;
use crate::{CopyCheckRecord, CopyRestrictionsRecord, NewInstanceRecord, RestoreRecords};

fn account(store: &mut Store, name: &str) -> Instance {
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
}

fn records(store: &Store, instance: &Instance) -> RestoreRecords {
    RestoreRecords {
        proxies: Vec::new(),
        instances: vec![instance.clone()],
        folders: Vec::new(),
        port_forwards: Vec::new(),
        next_slot: instance.slot.next().unwrap(),
        preferences: store.load_preferences().unwrap(),
        restored_at: Timestamp::UNIX_EPOCH,
    }
}

/// An account imported from a copy file, as an import commits it.
fn imported(store: &mut Store, name: &str, email: Option<&str>) -> Instance {
    let mut instance = account(store, &format!("seed-{name}"));
    store.delete_instance(instance.id, false).unwrap();
    instance.id = InstanceId::generate();
    instance.name = InstanceName::parse(name).unwrap();
    let records = records(store, &instance);
    let mut staged = store.stage_restore(&records).unwrap();
    staged
        .watch_copy(instance.id, email, Timestamp::now())
        .unwrap();
    staged.commit().unwrap();
    instance
}

fn watching(instance: &Instance, email: Option<&str>) -> CopyCheckRecord {
    CopyCheckRecord::Watching {
        instance: instance.id,
        email: email.map(str::to_owned),
    }
}

fn blocked(instance: &Instance, email: &str) -> CopyCheckRecord {
    CopyCheckRecord::Blocked {
        instance: instance.id,
        email: email.into(),
    }
}

#[test]
fn an_imported_copy_is_watched_blocked_and_watched_again_but_never_forgotten() {
    let mut store = Store::open_in_memory().unwrap();
    let old = imported(&mut store, "old", None);
    let stamped = imported(&mut store, "stamped", Some("seat@example.com"));
    assert_eq!(
        store.copy_checks().unwrap(),
        [
            watching(&old, None),
            watching(&stamped, Some("seat@example.com"))
        ]
    );
    store
        .save_copy_check(&blocked(&old, "seat@example.com"))
        .unwrap();
    store
        .save_copy_check(&watching(&stamped, Some("own@example.com")))
        .unwrap();
    store.save_copy_check(&watching(&stamped, None)).unwrap();
    assert_eq!(
        store.copy_checks().unwrap(),
        [blocked(&old, "seat@example.com"), watching(&stamped, None)]
    );
    store
        .save_copy_check(&watching(&old, Some("seat@example.com")))
        .unwrap();
    assert_eq!(store.copy_checks().unwrap().len(), 2, "nothing goes away");

    let local = account(&mut store, "local");
    store
        .save_copy_check(&blocked(&local, "seat@example.com"))
        .unwrap();
    assert_eq!(
        store.copy_checks().unwrap().len(),
        2,
        "an account made here is never watched"
    );
}

#[test]
fn importing_over_a_watched_account_keeps_its_check() {
    let mut store = Store::open_in_memory().unwrap();
    let copy = imported(&mut store, "copy", None);
    store
        .save_copy_check(&blocked(&copy, "seat@example.com"))
        .unwrap();
    let records = records(&store, &copy);
    let mut staged = store.stage_restore(&records).unwrap();
    staged
        .watch_copy(copy.id, Some("own@example.com"), Timestamp::now())
        .unwrap();
    staged.commit().unwrap();
    assert_eq!(
        store.copy_checks().unwrap(),
        [blocked(&copy, "seat@example.com")]
    );
}

#[test]
fn a_check_goes_with_its_account_and_a_blocked_one_names_its_seat() {
    let mut store = Store::open_in_memory().unwrap();
    let copy = imported(&mut store, "copy", None);
    let refused = store.conn.execute(
        "UPDATE copy_checks SET state = 'blocked' WHERE instance_id = ?1",
        [copy.id.to_string()],
    );
    assert!(refused.is_err());
    let refused = store.conn.execute(
        "UPDATE copy_checks SET state = 'pending' WHERE instance_id = ?1",
        [copy.id.to_string()],
    );
    assert!(refused.is_err(), "only watching or blocked");
    store
        .save_copy_check(&blocked(&copy, "seat@example.com"))
        .unwrap();
    store.delete_instance(copy.id, false).unwrap();
    assert!(store.copy_checks().unwrap().is_empty());
}

#[test]
fn keeps_the_last_list_of_restricted_seats() {
    let mut store = Store::open_in_memory().unwrap();
    assert_eq!(store.copy_restrictions().unwrap(), None, "never fetched");
    let salt = "ab".repeat(32);
    let list = CopyRestrictionsRecord {
        salt: salt.clone(),
        hashes: vec!["01".repeat(32), "ef".repeat(32)],
    };
    store.save_copy_restrictions(&list).unwrap();
    assert_eq!(store.copy_restrictions().unwrap(), Some(list));
    let whitelisted = CopyRestrictionsRecord {
        salt,
        hashes: Vec::new(),
    };
    store.save_copy_restrictions(&whitelisted).unwrap();
    assert_eq!(store.copy_restrictions().unwrap(), Some(whitelisted));
    for bad in [
        CopyRestrictionsRecord {
            salt: "short".into(),
            hashes: Vec::new(),
        },
        CopyRestrictionsRecord {
            salt: "ab".repeat(32),
            hashes: vec!["AB".repeat(32)],
        },
    ] {
        assert!(store.save_copy_restrictions(&bad).is_err());
    }
    store
        .conn
        .execute(
            "UPDATE copy_restrictions SET hashes = ?1",
            [&"zz".repeat(32)],
        )
        .unwrap();
    assert!(store.copy_restrictions().is_err(), "damaged");
}

#[test]
fn a_database_at_0045_watches_its_pending_copies() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = rusqlite::Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    // Through 0045: the migrations before 0046_copy_watch.
    migrate(&mut conn, Some(&path), &MIGRATIONS[..44]).unwrap();
    let ids: Vec<InstanceId> = (0..3).map(|_| InstanceId::generate()).collect();
    for (slot, id) in ids.iter().enumerate() {
        conn.execute(
            "INSERT INTO instances (id, slot, name, color, proxy_id, timezone, locale, cpus, \
             memory_mib, disk_gib, share_sessions, sort_order, created_at, updated_at, \
             sync_host_sessions, hardware) \
             VALUES (?1, ?2, ?3, 'blue', NULL, 'UTC', 'C.UTF-8', 4, 4096, 32, 0, 0, 0, 0, 1, ?4)",
            rusqlite::params![
                id.to_string(),
                i64::try_from(slot).unwrap() + 1,
                format!("Copy {slot}"),
                crate::hardware::encode(&crate::fixture_hardware())
            ],
        )
        .unwrap();
    }
    for (id, state, email, at) in [
        (ids[0], "pending", None, 1),
        (ids[1], "pending", Some("named@example.com"), 2),
        (ids[2], "blocked", Some("seat@example.com"), 3),
    ] {
        conn.execute(
            "INSERT INTO copy_checks (instance_id, state, email, created_at) \
             VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![id.to_string(), state, email, at],
        )
        .unwrap();
    }
    drop(conn);

    let mut store = Store::open(&path).unwrap();
    assert_eq!(
        store.copy_checks().unwrap(),
        [
            CopyCheckRecord::Watching {
                instance: ids[0],
                email: None
            },
            CopyCheckRecord::Watching {
                instance: ids[1],
                email: Some("named@example.com".into())
            },
            CopyCheckRecord::Blocked {
                instance: ids[2],
                email: "seat@example.com".into()
            },
        ]
    );
    assert_eq!(store.copy_restrictions().unwrap(), None);
    store.delete_instance(ids[2], false).unwrap();
    assert_eq!(
        store.copy_checks().unwrap().len(),
        2,
        "the rows still go with their accounts"
    );
    let refused = store.conn.execute(
        "UPDATE copy_checks SET state = 'pending' WHERE instance_id = ?1",
        [ids[0].to_string()],
    );
    assert!(refused.is_err());
}
