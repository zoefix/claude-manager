#![allow(clippy::unwrap_used)]
use cm_model::{
    Environment, InstanceId, InstanceName, Locale, Preferences, Resources, Slot, Timezone,
};
use cm_store::{NewInstanceRecord, PortForwardRecord, RestoreRecords, Store, StoreError};
use jiff::Timestamp;

fn account(store: &mut Store) -> cm_model::Instance {
    store
        .create_instance(NewInstanceRecord {
            id: InstanceId::generate(),
            name: InstanceName::parse("Work").unwrap(),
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
fn rule(instance: InstanceId, number: u16) -> PortForwardRecord {
    PortForwardRecord {
        id: format!("test-{number}"),
        instance,
        bind_address: "127.0.0.1".into(),
        host_port: 3000 + number,
        guest_port: 3000,
        enabled: false,
    }
}
#[test]
fn store_rejects_rule_65_but_allows_updating_existing_rules() {
    let mut store = Store::open_in_memory().unwrap();
    let instance = account(&mut store);
    for number in 0..64 {
        store.save_port_forward(&rule(instance.id, number)).unwrap();
    }
    assert!(matches!(
        store.save_port_forward(&rule(instance.id, 64)),
        Err(StoreError::PortForwardLimit)
    ));
    let mut changed = rule(instance.id, 0);
    changed.guest_port = 4000;
    store.save_port_forward(&changed).unwrap();
    assert_eq!(store.port_forwards().unwrap().len(), 64);
    assert_eq!(
        store
            .port_forwards()
            .unwrap()
            .iter()
            .find(|rule| rule.id == changed.id)
            .unwrap()
            .guest_port,
        4000
    );
}
#[test]
fn oversized_bulk_restore_rolls_back_atomically() {
    let mut store = Store::open_in_memory().unwrap();
    let instance = account(&mut store);
    let records = RestoreRecords {
        proxies: Vec::new(),
        instances: vec![instance.clone()],
        folders: Vec::new(),
        port_forwards: (0..65).map(|number| rule(instance.id, number)).collect(),
        next_slot: Slot::new(2).unwrap(),
        preferences: Preferences::default(),
        restored_at: Timestamp::UNIX_EPOCH,
    };
    assert!(matches!(
        store.stage_restore(&records),
        Err(StoreError::PortForwardLimit)
    ));
    assert!(store.port_forwards().unwrap().is_empty());
    assert!(store.instance(instance.id).unwrap().is_some());
}
