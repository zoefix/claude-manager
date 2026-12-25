//! Each account's own folder on this computer.
#![allow(clippy::unwrap_used)]

use cm_model::{Environment, Instance, InstanceId, InstanceName, Locale, Resources, Timezone};
use cm_store::{NewInstanceRecord, Store, StoreError, WorkspaceRecord};
use jiff::Timestamp;
use pretty_assertions::assert_eq;

fn at(milliseconds: i64) -> Timestamp {
    Timestamp::from_millisecond(milliseconds).unwrap()
}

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
            hardware: cm_model::HardwareProfile::generate(
                cm_model::HardwareArch::host(),
                [0x33; 32],
                &[],
            )
            .unwrap(),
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

#[test]
fn an_account_keeps_its_first_folder_for_good() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    assert_eq!(store.workspace(work.id).unwrap(), None);

    let (first, is_new) = store
        .record_workspace(work.id, "/Users/me/Claude Manager/Work", at(1_000))
        .unwrap();
    assert!(is_new);
    let expected = WorkspaceRecord {
        instance: work.id,
        path: "/Users/me/Claude Manager/Work".into(),
        created_at: at(1_000),
    };
    assert_eq!(first, expected);
    let (again, is_new) = store
        .record_workspace(work.id, "/Users/me/Claude Manager/Other", at(2_000))
        .unwrap();
    assert!(!is_new);
    assert_eq!(again, expected, "the first path stays");
    assert_eq!(store.workspace(work.id).unwrap(), Some(expected.clone()));
    assert_eq!(store.list_workspaces().unwrap(), [expected]);
}

#[test]
fn two_accounts_never_share_a_folder() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let home = account(&mut store, "Home");
    store
        .record_workspace(work.id, "/Users/me/Claude Manager/Work", at(1_000))
        .unwrap();
    assert!(
        store
            .record_workspace(home.id, "/Users/me/Claude Manager/Work", at(2_000))
            .is_err()
    );
    assert_eq!(store.workspace(home.id).unwrap(), None);
    assert!(matches!(
        store.record_workspace(InstanceId::generate(), "/Users/me/x", at(3_000)),
        Err(StoreError::NotFound {
            what: "account",
            ..
        })
    ));
}

#[test]
fn the_record_goes_with_the_account() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let home = account(&mut store, "Home");
    store
        .record_workspace(work.id, "/Users/me/Claude Manager/Work", at(1_000))
        .unwrap();
    store
        .record_workspace(home.id, "/Users/me/Claude Manager/Home", at(1_000))
        .unwrap();

    let mut renamed = work.clone();
    renamed.name = InstanceName::parse("Office").unwrap();
    store.update_instance(&renamed).unwrap();
    assert_eq!(
        store.workspace(work.id).unwrap().unwrap().path,
        "/Users/me/Claude Manager/Work",
        "renaming keeps the path"
    );

    store.delete_instance(work.id, false).unwrap();
    assert_eq!(store.workspace(work.id).unwrap(), None);
    let left: Vec<InstanceId> = store
        .list_workspaces()
        .unwrap()
        .into_iter()
        .map(|record| record.instance)
        .collect();
    assert_eq!(left, [home.id]);
}
