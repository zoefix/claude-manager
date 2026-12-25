use cm_model::{Environment, InstanceName, Locale, Resources, Timezone};
use pretty_assertions::assert_eq;

use super::*;
use crate::NewInstanceRecord;

fn account() -> (Store, InstanceId) {
    let mut store = Store::open_in_memory().unwrap();
    let id = InstanceId::generate();
    store
        .create_instance(NewInstanceRecord {
            id,
            name: InstanceName::parse("Work").unwrap(),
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
    (store, id)
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(seconds).unwrap()
}

fn alert(instance: InstanceId, kind: &str) -> QuotaAlertRecord {
    QuotaAlertRecord {
        instance,
        kind: kind.to_owned(),
        reached_at: at(1_800_000_000),
        until: Some(at(1_800_003_600)),
        restored_at: None,
    }
}

#[test]
fn keeps_one_limit_per_window_and_its_end() {
    let (mut store, work) = account();
    store.save_quota_alert(&alert(work, "five_hour")).unwrap();
    store.save_quota_alert(&alert(work, "seven_day")).unwrap();
    let mut back = alert(work, "five_hour");
    back.restored_at = Some(at(1_800_003_600));
    store.save_quota_alert(&back).unwrap();
    let kept = store.quota_alerts().unwrap();
    assert_eq!(kept, vec![back, alert(work, "seven_day")]);
}

#[test]
fn refuses_odd_kinds_and_goes_with_its_account() {
    let (mut store, work) = account();
    assert!(store.save_quota_alert(&alert(work, "")).is_err());
    assert!(
        store
            .save_quota_alert(&alert(work, &"k".repeat(65)))
            .is_err()
    );
    store.save_quota_alert(&alert(work, "five_hour")).unwrap();
    store.delete_instance(work, false).unwrap();
    assert!(store.quota_alerts().unwrap().is_empty());
}
