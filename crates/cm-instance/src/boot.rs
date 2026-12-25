//! One boot: launch the helper, attach the gateway, start, reach SSH, wait
//! for cloud-init on the first boot, prepare.

use std::future::Future;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cm_guest::GuestAuth;
use cm_model::{HardwareArch, HardwareProfile};
use cm_netstack::{FrameLink, LinkSpec};
use cm_vm::{GuestOwner, LaunchedVm, MacAddress, NicSpec, ShareSet, VmSpec};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::boot_limit::{self, BootLimit};
use crate::error::{InstanceError, Result, chain};
use crate::instance_dir::InstanceDir;
use crate::machine::{self, Machine, MachineParts, VmRun};
use crate::runtime::{Inner, VM_LINK};
use crate::shares::{self, SharePlan};
use crate::spec::{Resources, StopMode};
use crate::state::{BootPhase, Failure, FailureKind, InstanceState, Provisioning};
use crate::store::{InstanceRecord, UserRecord};
use crate::{cloud_init, connect, late_folders, prepare, provision, upkeep};

const MTU: u16 = NicSpec::DEFAULT_MTU;
/// Reading the record and keys, and checking shared folders (each folder has its
/// own shorter limit), before the boot clock starts.
const INPUTS_LIMIT: Duration = Duration::from_secs(30);

pub(crate) async fn is_created(inner: &Inner) -> Result<bool> {
    tokio::fs::try_exists(inner.dir().record())
        .await
        .map_err(InstanceError::io("looking for the account record"))
}

pub(crate) fn vm_spec(
    id: Uuid,
    resources: &Resources,
    dir: &InstanceDir,
    shares: ShareSet,
    user: &UserRecord,
    hardware: &HardwareProfile,
) -> VmSpec {
    vm_spec_with_network_identity(id, id, None, resources, dir, shares, user, hardware)
}

/// `network_mac` is the address the seed already pins; accounts created before it was
/// recorded fall back to the address derived from their network identity. The profile only
/// reaches QEMU when it matches this host's architecture.
#[allow(clippy::too_many_arguments)]
fn vm_spec_with_network_identity(
    id: Uuid,
    network_identity: Uuid,
    network_mac: Option<&str>,
    resources: &Resources,
    dir: &InstanceDir,
    shares: ShareSet,
    user: &UserRecord,
    hardware: &HardwareProfile,
) -> VmSpec {
    let mac = network_mac
        .and_then(MacAddress::parse)
        .unwrap_or_else(|| MacAddress::for_instance(&network_identity.to_string()));
    let profile = (hardware.arch == HardwareArch::host()).then(|| {
        let mut profile = hardware.clone();
        profile.nic.mac = mac.to_string();
        profile
    });
    VmSpec {
        id: id.to_string(),
        cpus: resources.cpus,
        memory_mib: resources.memory_mib,
        root_disk: dir.disk(),
        seed_disk: dir.seed(),
        nics: vec![NicSpec { mac, mtu: MTU }],
        shares,
        state_dir: dir.vm(),
        guest_owner: GuestOwner {
            uid: user.uid,
            gid: user.gid,
        },
        hardware: profile,
        hidden: Vec::new(),
        seed_identity: (network_identity != id).then_some(network_identity),
    }
}

/// Stable per account and distinct from the guest's own address.
fn gateway_mac(id: Uuid) -> [u8; 6] {
    MacAddress::for_instance(&format!("{id}/gateway")).octets()
}

/// The boot task. Holds the lifecycle lock until Linux is ready or the boot
/// failed; when cancelled, `stop` takes over whatever was launched.
pub(crate) async fn run(inner: Arc<Inner>, token: CancellationToken) {
    let _lifecycle = tokio::select! {
        () = token.cancelled() => return,
        guard = inner.lifecycle.lock() => guard,
    };
    let started = Instant::now();
    let Some(outcome) = token.run_until_cancelled(boot(&inner)).await else {
        tracing::info!(instance = %inner.spec.id, "boot cancelled");
        return;
    };
    match outcome {
        Ok((machine, provisioning)) => {
            let needs_provisioning = provisioning == Provisioning::Pending;
            let is_ready = inner.state.send_if_modified(|state| {
                let is_booting = matches!(state, InstanceState::Booting(_));
                if is_booting {
                    *state = InstanceState::Ready { provisioning };
                }
                is_booting
            });
            if is_ready {
                tracing::info!(
                    instance = %inner.spec.id,
                    elapsed_ms = elapsed_ms(started),
                    "Linux is ready"
                );
                upkeep::spawn(&inner, &machine);
                crate::guest_browser::spawn(&inner, &machine);
                crate::codex::spawn(&inner, &machine);
                crate::desktop::spawn_update(&inner, &machine);
                late_folders::spawn(&inner, &machine);
                provision::spawn(&inner, &machine, needs_provisioning);
                if !needs_provisioning {
                    crate::claude_code::spawn_report(&inner, &machine);
                }
            }
        }
        Err(failure) => {
            tracing::warn!(instance = %inner.spec.id, %failure, "boot failed");
            let machine = inner.machine.lock().take();
            if let Some(machine) = machine {
                machine
                    .shut_down(StopMode::Force, &CancellationToken::new())
                    .await;
            }
            inner.state.send_if_modified(|state| {
                // A stop that arrived meanwhile settles the state itself.
                let is_booting =
                    matches!(state, InstanceState::Starting | InstanceState::Booting(_));
                if is_booting {
                    *state = InstanceState::Failed(failure);
                }
                is_booting
            });
        }
    }
}

async fn boot(inner: &Arc<Inner>) -> Result<(Arc<Machine>, Provisioning), Failure> {
    let inputs = tokio::time::timeout(INPUTS_LIMIT, launch_inputs(inner))
        .await
        .map_err(|_| {
            Failure::new(
                FailureKind::Launch,
                "reading the account's files and shared folders took too long",
            )
        })?
        .map_err(|error| Failure::new(FailureKind::Launch, chain(&error)))?;
    let BootLimit {
        duration,
        is_tidying_firmware,
    } = boot_limit::boot_limit(
        inputs.record.first_boot_done,
        inputs.store_free,
        cfg!(windows),
    );
    if is_tidying_firmware {
        tracing::info!(
            instance = %inner.spec.id,
            store_free_bytes = inputs.store_free,
            limit_secs = duration.as_secs(),
            "the firmware's variable store is nearly full; allowing a longer boot"
        );
    }
    tokio::time::timeout(duration, boot_vm(inner, inputs, is_tidying_firmware))
        .await
        .unwrap_or_else(|_| {
            Err(Failure::new(
                FailureKind::BootTimeout,
                format!("Linux was not ready within {} s", duration.as_secs()),
            ))
        })
}

struct LaunchInputs {
    record: InstanceRecord,
    auth: GuestAuth,
    plan: SharePlan,
    spec: VmSpec,
    store_free: Option<u64>,
}

/// File reads (and growing the disk) happen before the boot clock starts.
async fn launch_inputs(inner: &Arc<Inner>) -> Result<LaunchInputs> {
    let dir = inner.dir();
    let mut share_inputs = inner.share_inputs();
    let (resources, hardware) = inner.take_machine();
    let files = dir.clone();
    let (record, auth, store_free) = tokio::task::spawn_blocking(move || {
        files.check_location()?;
        let record = InstanceRecord::load(&files.record())?.ok_or(InstanceError::NotCreated)?;
        let auth = cm_guest::keys::load_guest_auth(&files.keys(), &record.guest_user.name)?;
        grow_disk(&files.disk(), resources.disk_bytes)?;
        let store_free = if cfg!(windows) && record.first_boot_done {
            boot_limit::store_free(&files.uefi_variables())
        } else {
            None
        };
        Ok::<_, InstanceError>((record, auth, store_free))
    })
    .await
    .map_err(InstanceError::join("reading the account files"))??;
    share_inputs.guest_home = Some(record.guest_user.home.clone());
    let plan = shares::plan(&share_inputs, shares::VIEW_LAUNCH_LIMIT).await;
    let mut spec = vm_spec_with_network_identity(
        inner.spec.id,
        record.network_identity.unwrap_or(inner.spec.id),
        record.network_mac.as_deref(),
        &resources,
        &dir,
        plan.set.clone(),
        &record.guest_user,
        &hardware,
    );
    // As the folders above were checked, whatever the list became meanwhile.
    spec.hidden = share_inputs.rules.protected().to_vec();
    Ok(LaunchInputs {
        record,
        auth,
        plan,
        spec,
        store_free,
    })
}

async fn boot_vm(
    inner: &Arc<Inner>,
    inputs: LaunchInputs,
    is_tidying_firmware: bool,
) -> Result<(Arc<Machine>, Provisioning), Failure> {
    let LaunchInputs {
        mut record,
        auth,
        plan,
        spec,
        store_free: _,
    } = inputs;
    let refusals = plan.refusals();
    for refusal in &refusals {
        inner.warn(refusal.clone());
    }
    let LaunchedVm {
        control,
        mut nic_fds,
        guest,
        shares,
        events,
    } = inner
        .hypervisor
        .launch(spec.clone())
        .await
        .map_err(launch_failure)?;
    let nic = nic_fds
        .pop()
        .ok_or_else(|| Failure::new(FailureKind::Launch, "the VM has no network interface"))?;
    // Attached before `start`, so no frame from the guest goes unanswered.
    let frames = match nic {
        #[cfg(unix)]
        cm_vm::NicTransport::Datagram(fd) => {
            FrameLink::unix_datagram(fd, MTU).map_err(|error| {
                Failure::new(FailureKind::Launch, format!("network interface: {error}"))
            })?
        }
        cm_vm::NicTransport::Stream(stream) => FrameLink::length_prefixed(stream, MTU),
    };
    let link = inner
        .net
        .attach(LinkSpec::vm(VM_LINK, gateway_mac(inner.spec.id)), frames)
        .map_err(|error| Failure::new(FailureKind::Launch, chain(&error)))?;
    let generation = inner.next_generation();
    let (machine, run) = Machine::new(MachineParts {
        generation,
        cpus: spec.cpus,
        memory_mib: spec.memory_mib,
        control,
        guest,
        shares,
        link,
        auth,
        user: record.guest_user.clone(),
        applied: plan.set,
        hidden: spec.hidden.clone(),
        refusals,
        tasks: inner.shutdown.child_token(),
        shutdown: inner.shutdown.clone(),
    });
    tokio::spawn(machine::monitor(Arc::clone(inner), generation, events, run));
    *inner.machine.lock() = Some(Arc::clone(&machine));
    // The runtime may have been dropped just before the machine was stored.
    if inner.shutdown.is_cancelled() {
        machine.kill();
        return Err(Failure::new(FailureKind::Launch, "the runtime shut down"));
    }

    let control = machine
        .control()
        .ok_or_else(|| Failure::new(FailureKind::Launch, "the VM is gone"))?;
    control.start().await.map_err(launch_failure)?;
    drop(control);
    let started = Instant::now();
    advance(
        inner,
        if is_tidying_firmware {
            BootPhase::TidyingFirmware
        } else {
            BootPhase::WaitingForSsh
        },
    );
    let is_first_boot = !record.first_boot_done;
    let client = until_ended(
        &machine,
        connect::wait_for_ssh(machine.guest(), machine.auth(), is_first_boot),
    )
    .await?;
    tracing::info!(
        instance = %inner.spec.id,
        elapsed_ms = elapsed_ms(started),
        is_first_boot,
        "SSH is ready"
    );
    // It has this account's host key. Before anybody finds the connection and mounts them.
    machine.shares.admit_guest();
    machine.set_client(client.clone());

    if is_first_boot {
        advance(inner, BootPhase::CloudInit);
        until_ended(&machine, cloud_init::wait(inner, &client)).await?;
        tracing::info!(instance = %inner.spec.id, elapsed_ms = elapsed_ms(started), "cloud-init finished");
        record.first_boot_done = true;
        if let Err(error) = save_record(inner, record).await {
            // Harmless: the next boot waits for cloud-init again.
            inner.warn(format!(
                "cannot update the account record: {}",
                chain(&error)
            ));
        }
    }

    if let Err(error) = inner.hypervisor.boot_succeeded(&spec).await {
        // Harmless: the next successful boot tries again.
        inner.warn(format!("cannot finish moving this account: {error}"));
    }

    advance(inner, BootPhase::Preparing);
    let provisioning = until_ended(&machine, prepare::run(inner, &machine, &client)).await?;
    Ok((machine, provisioning))
}

/// Moves to the next phase unless a stop already claimed the state.
fn advance(inner: &Inner, phase: BootPhase) {
    let is_advanced = inner.state.send_if_modified(|state| {
        let is_booting = matches!(state, InstanceState::Starting | InstanceState::Booting(_));
        if is_booting {
            *state = InstanceState::Booting(phase);
        }
        is_booting
    });
    if is_advanced {
        tracing::info!(instance = %inner.spec.id, ?phase, "boot phase");
    }
}

/// Runs a boot step, failing it as soon as the VM stops or crashes.
async fn until_ended<T>(
    machine: &Machine,
    step: impl Future<Output = Result<T, Failure>>,
) -> Result<T, Failure> {
    tokio::select! {
        result = step => result,
        ended = machine.wait_ended() => Err(match ended {
            VmRun::Crashed(reason) => Failure::new(FailureKind::Crashed, reason),
            _ => Failure::new(FailureKind::Crashed, "Linux powered off while starting"),
        }),
    }
}

async fn save_record(inner: &Inner, record: InstanceRecord) -> Result<()> {
    let path = inner.dir().record();
    tokio::task::spawn_blocking(move || record.save(&path))
        .await
        .map_err(InstanceError::join("saving the account record"))?
}

/// Blocks. A disk set larger than it is grows now; Linux grows its file system as it boots.
/// A smaller setting leaves the disk as it is.
fn grow_disk(path: &Path, size: u64) -> Result<()> {
    let current = std::fs::metadata(path)
        .map_err(InstanceError::io("inspecting the disk"))?
        .len();
    if size > current {
        cm_vm::disk::grow_disk(path, size)?;
        tracing::info!(from_bytes = current, to_bytes = size, "grew the disk");
    }
    Ok(())
}

fn launch_failure(error: cm_vm::VmError) -> Failure {
    Failure {
        reason: error.reason(),
        ..Failure::new(FailureKind::Launch, chain(&error))
    }
}

fn elapsed_ms(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
#[path = "boot_network_identity_tests.rs"]
mod network_identity_tests;

#[cfg(test)]
mod launch_failure_tests {
    use super::*;

    #[test]
    fn runtime_rejections_keep_the_reason_the_app_explains() {
        let failure = launch_failure(cm_vm::VmError::RuntimeRejected {
            stage: "Linux helper account sign-in",
            reason: Some("windows_helper_logon"),
        });
        assert_eq!(failure.kind, FailureKind::Launch);
        assert_eq!(failure.reason, Some("windows_helper_logon"));
        assert_eq!(
            failure.message,
            "the VM failed to start: runtime service rejected Linux helper account sign-in"
        );
        assert_eq!(launch_failure(cm_vm::VmError::ChannelClosed).reason, None);
    }
}
