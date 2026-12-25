use cm_model::{Environment, InstanceName, Locale, Resources, Timezone};

use super::*;
use crate::NewInstanceRecord;

fn account(store: &mut Store, name: &str) -> InstanceId {
    let id = InstanceId::generate();
    store
        .create_instance(NewInstanceRecord {
            id,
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
        .unwrap();
    id
}

fn catalog(instance: InstanceId, snapshot: &str, milliseconds: i64) -> VmMcpCatalog {
    VmMcpCatalog {
        instance,
        snapshot: snapshot.to_owned(),
        observed_at: Timestamp::from_millisecond(milliseconds).unwrap(),
    }
}

#[test]
fn catalogs_persist_and_replace_only_their_source_account() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.db");
    let mut store = Store::open(&path).unwrap();
    let first = account(&mut store, "First");
    let second = account(&mut store, "Second");
    let original = catalog(first, r#"[{"name":"same-tools","enabled":true}]"#, 1000);
    let other = catalog(second, &original.snapshot, 2000);
    store.save_vm_mcp_catalog(&original).unwrap();
    store.save_vm_mcp_catalog(&other).unwrap();
    let changed = catalog(first, r#"[{"name":"same-tools","enabled":false}]"#, 3000);
    store.save_vm_mcp_catalog(&changed).unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    let catalogs = store.vm_mcp_catalogs().unwrap();
    assert_eq!(catalogs.len(), 2);
    assert!(catalogs.contains(&changed));
    assert!(catalogs.contains(&other));
}

#[test]
fn account_deletion_cascades_and_a_late_scan_does_not_recreate_it() {
    let mut store = Store::open_in_memory().unwrap();
    let first = account(&mut store, "First");
    let second = account(&mut store, "Second");
    let removed = catalog(first, "[]", 1000);
    let kept = catalog(second, "[]", 1000);
    store.save_vm_mcp_catalog(&removed).unwrap();
    store.save_vm_mcp_catalog(&kept).unwrap();
    store.delete_instance(first, false).unwrap();
    assert_eq!(
        store.vm_mcp_catalogs().unwrap().as_slice(),
        std::slice::from_ref(&kept)
    );
    store.save_vm_mcp_catalog(&removed).unwrap();
    assert_eq!(store.vm_mcp_catalogs().unwrap(), [kept]);
}

#[test]
fn unchanged_scans_avoid_rewriting_and_reset_forgets_cached_metadata() {
    let mut store = Store::open_in_memory().unwrap();
    let instance = account(&mut store, "Kept");
    let original = catalog(instance, "[]", 1000);
    store.save_vm_mcp_catalog(&original).unwrap();
    store
        .save_vm_mcp_catalog(&catalog(instance, "[]", 2000))
        .unwrap();
    assert_eq!(store.vm_mcp_catalogs().unwrap(), [original]);
    store.erase(&[], &[]).unwrap();
    assert!(store.instance(instance).unwrap().is_some());
    assert!(store.vm_mcp_catalogs().unwrap().is_empty());
}

#[test]
fn storage_enforces_the_metadata_size_limit() {
    let mut store = Store::open_in_memory().unwrap();
    let instance = account(&mut store, "Bounded");
    let too_large = catalog(instance, &"x".repeat(4 * 1024 * 1024 + 1), 1000);
    assert!(store.save_vm_mcp_catalog(&too_large).is_err());
    assert!(store.vm_mcp_catalogs().unwrap().is_empty());
}
