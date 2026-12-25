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

#[test]
fn numbers_are_sequential_per_main_account_and_never_repeat() {
    let mut store = Store::open_in_memory().unwrap();
    let (main, other) = (account(&mut store, "Main"), account(&mut store, "Other"));
    assert_eq!(store.take_team_numbers(main, 3).unwrap(), 1);
    assert_eq!(store.take_team_numbers(main, 1).unwrap(), 4);
    assert_eq!(
        store.take_team_numbers(other, 2).unwrap(),
        1,
        "its own count"
    );
    assert_eq!(store.take_team_numbers(main, 1).unwrap(), 5);
    assert!(store.take_team_numbers(InstanceId::generate(), 1).is_err());
    let settings = store.team_settings(main).unwrap();
    assert!(!settings.enabled, "taking numbers turns nothing on");
}
