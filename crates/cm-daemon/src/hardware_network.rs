use std::path::Path;

use cm_store::{Store, StoreError};

use crate::errors::Chain;

/// A created Linux account's seed owns its NIC address, including older private copies.
/// Keep the stored profile consistent without rewriting the guest's network configuration.
pub(crate) fn reconcile(store: &mut Store, instances: &Path) -> Result<(), StoreError> {
    for mut instance in store.list_instances()? {
        let directory = instances.join(instance.id.to_string());
        let mac = match cm_instance::recorded_network_mac(&directory, instance.id.as_uuid()) {
            Ok(Some(mac)) => mac,
            Ok(None) => continue,
            Err(error) => {
                tracing::warn!(
                    instance = %instance.id,
                    error = %Chain(&error),
                    "could not reconcile the hardware profile with the Linux network record"
                );
                continue;
            }
        };
        if instance.hardware.nic.mac != mac {
            instance.hardware.nic.mac = mac;
            store.update_instance(&instance)?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn account(store: &mut Store) -> cm_model::Instance {
        store
            .create_instance(cm_store::NewInstanceRecord {
                id: cm_model::InstanceId::generate(),
                name: cm_model::InstanceName::parse("Migrated copy").unwrap(),
                color: None,
                proxy_id: None,
                environment: cm_model::Environment {
                    timezone: cm_model::Timezone::utc(),
                    locale: cm_model::Locale::parse(cm_model::Locale::DEFAULT).unwrap(),
                },
                resources: cm_model::Resources::DEFAULT,
                hardware: cm_model::HardwareProfile::default(),
                share_sessions: false,
                sync_host_sessions: false,
                claude_version: None,
                disk_location: None,
                has_claude: true,
                has_codex: false,
                created_at: jiff::Timestamp::UNIX_EPOCH,
            })
            .unwrap()
    }

    #[test]
    fn copied_account_keeps_seed_mac_in_profile_and_database() {
        let data = tempfile::tempdir().unwrap();
        let mut store = Store::open(&data.path().join("state.db")).unwrap();
        let instance = account(&mut store);
        let instances = data.path().join("instances");
        let directory = instances.join(instance.id.to_string());
        std::fs::create_dir_all(&directory).unwrap();
        let source = uuid::Uuid::from_u128(41);
        let record = serde_json::json!({
            "format": 1, "base_image": "fixture",
            "guest_user": {"name": "copy", "uid": 501, "gid": 20, "home": "/home/copy"},
            "first_boot_done": true, "network_identity": source,
        });
        let encoded = serde_json::to_vec(&record).unwrap();
        std::fs::write(directory.join("instance.json"), &encoded).unwrap();
        let mut expected = instance.hardware.clone();
        expected.nic.mac = cm_model::legacy_mac(&source.to_string());

        reconcile(&mut store, &instances).unwrap();

        let stored = store.instance(instance.id).unwrap().unwrap();
        assert_eq!(stored.hardware, expected);
        assert_eq!(stored.updated_at, instance.updated_at);
        assert_eq!(
            std::fs::read(directory.join("instance.json")).unwrap(),
            encoded
        );
        reconcile(&mut store, &instances).unwrap();
        assert_eq!(store.instance(instance.id).unwrap().unwrap(), stored);
    }

    #[test]
    fn an_explicit_recorded_mac_takes_precedence_and_absent_record_keeps_profile() {
        let data = tempfile::tempdir().unwrap();
        let mut store = Store::open(&data.path().join("state.db")).unwrap();
        let instance = account(&mut store);
        let instances = data.path().join("instances");
        reconcile(&mut store, &instances).unwrap();
        assert_eq!(store.instance(instance.id).unwrap().unwrap(), instance);

        let directory = instances.join(instance.id.to_string());
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(
            directory.join("instance.json"),
            serde_json::to_vec(&serde_json::json!({
                "format": 1, "base_image": "fixture",
                "guest_user": {"name": "copy", "uid": 501, "gid": 20, "home": "/home/copy"},
                "first_boot_done": true, "network_identity": uuid::Uuid::from_u128(41),
                "network_mac": "aa:bb:cc:00:00:01",
            }))
            .unwrap(),
        )
        .unwrap();
        reconcile(&mut store, &instances).unwrap();
        let stored = store.instance(instance.id).unwrap().unwrap();
        assert_eq!(stored.hardware.nic.mac, "aa:bb:cc:00:00:01");
    }
}
