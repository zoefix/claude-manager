//! Gives only an uncommitted new disk its own filesystem and partition identities.

mod files;
mod worker;

use std::path::Path;

use cm_vm::Hypervisor;
use cm_vm::seed::GuestUser;
use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

use crate::error::{InstanceError, Result};
use crate::instance_dir::InstanceDir;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Proof {
    schema: u32,
    complete: bool,
    root_uuid: Uuid,
    efi_uuid: String,
    disk_guid: Uuid,
    previous_root_uuid: Uuid,
    previous_efi_uuid: String,
    previous_disk_guid: Uuid,
    partitions: Vec<PartitionProof>,
    boot_references_updated: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PartitionProof {
    number: u32,
    guid: Uuid,
    previous_guid: Uuid,
}

/// Initializes a freshly cloned disk before its account record is committed.
///
/// `dir.disk()` must belong to a private account with a `.creating` marker and no
/// `instance.json`. Existing VMs and restored disks are refused. A private maintenance VM uses
/// the base image's Linux filesystem tools; it has no network gateway, and is stopped before
/// its temporary files, which are always beside the account's folder, are removed.
pub async fn initialize_disk_identity(
    hypervisor: &dyn Hypervisor,
    base_image: &Path,
    dir: &InstanceDir,
    user: &GuestUser,
) -> Result<Value> {
    let bridge = hypervisor.guest_bridge_seed()?;
    let inputs = files::Inputs {
        base_image: base_image.to_owned(),
        dir: dir.clone(),
        user: user.clone(),
        bridge,
    };
    let mut plan = tokio::task::spawn_blocking(move || files::prepare(inputs))
        .await
        .map_err(InstanceError::join(
            "preparing the private disk initializer",
        ))??;
    let initialized = worker::initialize(hypervisor, &plan).await;
    // Reaping precedes cleanup, including every command, proof and startup error.
    plan.worker.finish().await;
    let output = initialized?;
    validate_proof(&output)?;
    let dir = dir.clone();
    tokio::task::spawn_blocking(move || {
        plan.target.verify(&dir)?;
        plan.base.verify()
    })
    .await
    .map_err(InstanceError::join("verifying the initialized disk"))??;
    serde_json::from_slice(&output).map_err(|_| failed("invalid disk identity report"))
}

fn validate_proof(bytes: &[u8]) -> Result<()> {
    let proof: Proof =
        serde_json::from_slice(bytes).map_err(|_| failed("invalid disk identity proof"))?;
    let valid_fat = |value: &str| {
        value.len() == 9
            && value.as_bytes()[4] == b'-'
            && value
                .bytes()
                .enumerate()
                .all(|(index, byte)| index == 4 || byte.is_ascii_hexdigit())
    };
    let mut numbers = Vec::new();
    let mut guids = vec![proof.root_uuid, proof.disk_guid];
    let previous: Vec<_> = [proof.previous_root_uuid, proof.previous_disk_guid]
        .into_iter()
        .chain(proof.partitions.iter().map(|part| part.previous_guid))
        .collect();
    let previous_valid = previous
        .iter()
        .enumerate()
        .all(|(index, guid)| !guid.is_nil() && !previous[..index].contains(guid));
    let partitions_valid = proof.partitions.iter().all(|part| {
        let valid = (1..=128).contains(&part.number)
            && !part.guid.is_nil()
            && part.guid != part.previous_guid
            && !guids.contains(&part.guid)
            && !numbers.contains(&part.number);
        numbers.push(part.number);
        guids.push(part.guid);
        valid
    });
    if proof.schema != 1
        || !proof.complete
        || proof.root_uuid.is_nil()
        || proof.disk_guid.is_nil()
        || proof.root_uuid == proof.disk_guid
        || proof.root_uuid == proof.previous_root_uuid
        || proof.disk_guid == proof.previous_disk_guid
        || !valid_fat(&proof.efi_uuid)
        || !valid_fat(&proof.previous_efi_uuid)
        || proof
            .efi_uuid
            .eq_ignore_ascii_case(&proof.previous_efi_uuid)
        || matches!(proof.efi_uuid.as_str(), "0000-0000" | "1234-5678")
        || !(2..=3).contains(&proof.partitions.len())
        || !previous_valid
        || !partitions_valid
        || guids.iter().any(|guid| previous.contains(guid))
        || proof.boot_references_updated > 4096
    {
        return Err(failed("incomplete disk identity proof"));
    }
    Ok(())
}

fn failed(reason: &'static str) -> InstanceError {
    InstanceError::GuestCommand {
        action: "initializing the new disk identity",
        detail: reason.into(),
    }
}

#[cfg(test)]
mod tests {
    use cm_vm::{HypervisorCaps, LaunchedVm, SeedFormat, VmError, VmSpec, disk};
    use serde_json::json;

    use super::*;

    fn valid_proof() -> Value {
        json!({
            "schema": 1, "complete": true,
            "rootUuid": Uuid::from_u128(11), "previousRootUuid": Uuid::from_u128(1),
            "efiUuid": "ABCD-9876", "previousEfiUuid": "8244-AC0B",
            "diskGuid": Uuid::from_u128(12), "previousDiskGuid": Uuid::from_u128(2),
            "partitions": [
                {"number": 1, "guid": Uuid::from_u128(13), "previousGuid": Uuid::from_u128(3)},
                {"number": 15, "guid": Uuid::from_u128(14), "previousGuid": Uuid::from_u128(4)}
            ], "bootReferencesUpdated": 8
        })
    }

    #[test]
    fn accepts_complete_distinct_filesystem_and_partition_identities() {
        assert!(validate_proof(&serde_json::to_vec(&valid_proof()).unwrap()).is_ok());
    }

    #[test]
    fn refuses_incomplete_reused_duplicate_and_malformed_proofs() {
        let changes = [
            ("schema", json!(2)),
            ("complete", json!(false)),
            ("rootUuid", json!(Uuid::from_u128(1))),
            ("rootUuid", json!(Uuid::from_u128(2))),
            ("rootUuid", json!(Uuid::nil())),
            ("diskGuid", json!(Uuid::from_u128(11))),
            ("diskGuid", json!(Uuid::from_u128(3))),
            ("previousDiskGuid", json!(Uuid::from_u128(1))),
            ("previousRootUuid", json!(Uuid::nil())),
            ("efiUuid", json!("8244-ac0b")),
            ("efiUuid", json!("0000-0000")),
            ("efiUuid", json!("1234-5678")),
            ("efiUuid", json!("not-an-id")),
            ("partitions", json!([])),
            ("bootReferencesUpdated", json!(4097)),
            ("unexpected", json!(true)),
        ];
        for (field, value) in changes {
            let mut proof = valid_proof();
            proof[field] = value;
            assert!(
                validate_proof(&serde_json::to_vec(&proof).unwrap()).is_err(),
                "{field}"
            );
        }
        for key in ["number", "guid", "previousGuid"] {
            let mut proof = valid_proof();
            proof["partitions"][1][key] = proof["partitions"][0][key].clone();
            if key == "previousGuid" {
                proof["partitions"][1]["guid"] = proof["partitions"][1][key].clone();
            }
            assert!(validate_proof(&serde_json::to_vec(&proof).unwrap()).is_err());
        }
    }

    struct FailingHypervisor {
        fail_prepare: bool,
    }

    #[async_trait::async_trait]
    impl Hypervisor for FailingHypervisor {
        fn caps(&self) -> HypervisorCaps {
            HypervisorCaps {
                runtime_share_updates: true,
                seed_format: SeedFormat::NoCloudFat,
                max_mtu: 1500,
                memory_return: cm_vm::MemoryReturn::Always,
                reporting_order: 2,
            }
        }

        async fn prepare(&self, _: &VmSpec) -> std::result::Result<(), VmError> {
            if self.fail_prepare {
                Err(VmError::Unsupported("initializer prepare fixture"))
            } else {
                Ok(())
            }
        }

        async fn launch(&self, _: VmSpec) -> std::result::Result<LaunchedVm, VmError> {
            assert!(!self.fail_prepare, "a rejected worker must never launch");
            Err(VmError::Unsupported("initializer launch fixture"))
        }
    }

    #[tokio::test]
    async fn startup_failures_remove_only_the_private_worker() {
        for (fail_prepare, is_elsewhere) in
            [(true, false), (false, false), (true, true), (false, true)]
        {
            let scratch = tempfile::tempdir().unwrap();
            let private = scratch.path().join("private");
            cm_platform::create_private_dir(&private).unwrap();
            let root = private.canonicalize().unwrap();
            let instances = root.join("instances");
            let location = is_elsewhere.then(|| crate::testing::disk_location(&root));
            let dir = InstanceDir::new(&instances, Uuid::new_v4()).at(location);
            dir.create_private_dirs().unwrap();
            std::fs::write(dir.creating_marker(), dir.creating_marker_text()).unwrap();
            let base = root.join("base.raw");
            disk::create_sparse_disk(&base, 4 << 20).unwrap();
            disk::create_instance_disk(&base, &dir.disk(), 4 << 20).unwrap();
            let user =
                GuestUser::from_host("fixture", 1000, 1000, Path::new("/home/fixture")).unwrap();
            let result =
                initialize_disk_identity(&FailingHypervisor { fail_prepare }, &base, &dir, &user)
                    .await;
            assert!(matches!(result, Err(InstanceError::Vm(_))));
            let remaining: Vec<_> = std::fs::read_dir(&instances)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .collect();
            assert_eq!(remaining, [dir.root()]);
            assert!(dir.creating_marker().is_file());
            assert!(!dir.record().exists());
            assert_eq!(
                std::fs::read(&base).unwrap(),
                std::fs::read(dir.disk()).unwrap()
            );
        }
    }
}
