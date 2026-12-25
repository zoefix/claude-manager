//! Creating, booting, joining a boot, boot limits and cancellation.

use std::future::poll_fn;
use std::sync::atomic::Ordering;
use std::task::Poll;
use std::time::Duration;

use cm_instance::{
    FailureKind, InstanceError, InstanceEvent, InstanceState, LogSource, Resources, StopCause,
    StopMode,
};

use crate::fixture::Fixture;
use crate::is_done;

#[tokio::test]
async fn first_boot_attaches_the_gateway_waits_for_cloud_init_and_provisions() {
    let mut fixture = Fixture::new().ready().await;
    let vm = fixture.hypervisor.last_vm();
    assert_eq!(
        *vm.gateway_answered_before_start.lock().unwrap(),
        Some(true)
    );
    fixture.wait_for(is_done).await;
    {
        let os = vm.os.lock().unwrap();
        assert!(os.assets_installed);
        assert!(os.provisioned);
        assert_eq!(os.count("cloud-init status --wait"), 1);
        assert_eq!(os.count("date -u -s @"), 1);
        assert_eq!(os.count("mount -t 'virtiofs' 'cm' '/mnt/cm'"), 1);
        assert_eq!(
            os.count("install -y --no-install-recommends git ncurses-term"),
            1
        );
        assert_eq!(os.installer_runs(), 1);
        assert!(os.commands.iter().any(|command| {
            command.contains("-fsSL https://claude.ai/install.sh | bash")
                && !command.starts_with("sudo")
        }));
    }
    let events = fixture.drain_events();
    let logs = |wanted: LogSource| {
        events
            .iter()
            .filter(|event| matches!(event, InstanceEvent::Log { source, .. } if *source == wanted))
            .count()
    };
    assert_eq!(logs(LogSource::CloudInit), 2);
    assert!(logs(LogSource::Provisioning) >= 3);
    let record = std::fs::read_to_string(fixture.instance_dir().join("instance.json")).unwrap();
    assert!(record.contains("\"first_boot_done\": true"));
    assert!(record.contains("\"base_image\": \"20260101-1\""));
}

#[tokio::test]
async fn concurrent_callers_share_one_boot() {
    let fixture = Fixture::new().created().await;
    let (first, second) = tokio::join!(
        fixture.runtime.ensure_ready(),
        fixture.runtime.ensure_ready()
    );
    first.unwrap();
    second.unwrap();
    assert_eq!(fixture.hypervisor.launches(), 1);
}

#[tokio::test]
async fn later_boots_skip_cloud_init_and_finished_provisioning() {
    let fixture = Fixture::new().ready().await;
    fixture.wait_for(is_done).await;
    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
    assert_eq!(
        fixture.state(),
        InstanceState::Stopped(StopCause::Requested)
    );
    fixture.runtime.ensure_ready().await.unwrap();
    assert!(is_done(&fixture.state()));
    assert_eq!(fixture.hypervisor.launches(), 2);
    let os = fixture.hypervisor.os.lock().unwrap();
    assert_eq!(os.count("cloud-init status --wait"), 1);
    assert_eq!(os.count("# cm-packages: network"), 1);
}

#[tokio::test]
async fn every_boot_quiets_linux_background_work() {
    let fixture = Fixture::new().ready().await;
    fixture.wait_for(is_done).await;
    let upkeeps = || fixture.hypervisor.os.lock().unwrap().count("# cm-upkeep\n");
    wait_until(|| upkeeps() == 1).await;
    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
    fixture.runtime.ensure_ready().await.unwrap();
    wait_until(|| upkeeps() == 2).await;
    assert!(
        is_done(&fixture.state()),
        "a finished account is not provisioned again"
    );
}

async fn wait_until(condition: impl Fn() -> bool) {
    for _ in 0..100 {
        if condition() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(condition());
}

#[tokio::test(start_paused = true)]
async fn the_first_boot_gives_up_after_180_seconds() {
    let fixture = Fixture::new().created().await;
    fixture.hypervisor.behavior.lock().unwrap().ssh_never = true;
    let started = tokio::time::Instant::now();
    let error = fixture.runtime.ensure_ready().await.unwrap_err();
    let InstanceError::StartFailed(failure) = error else {
        panic!("unexpected error {error:?}")
    };
    assert_eq!(failure.kind, FailureKind::BootTimeout);
    let elapsed = started.elapsed();
    assert!(
        (Duration::from_secs(180)..Duration::from_secs(185)).contains(&elapsed),
        "{elapsed:?}"
    );
    let vm = fixture.hypervisor.last_vm();
    assert_eq!(vm.force_stops.load(Ordering::SeqCst), 1);
    assert!(vm.killed.load(Ordering::SeqCst));
}

#[tokio::test]
async fn a_new_account_is_named_after_its_machine_not_after_the_fleet() {
    let fixture = Fixture::new().created().await;
    let record: serde_json::Value = serde_json::from_slice(
        &std::fs::read(fixture.instance_dir().join("instance.json")).unwrap(),
    )
    .unwrap();
    let name = record["hostname"].as_str().expect("a host name is chosen");
    assert!(cm_vm::seed::hostname::is_valid(name), "{name}");
    assert!(!name.starts_with("cm-"), "{name}");
    assert!(!name.contains("claude"), "{name}");
    assert!(!name.contains("tester"), "{name}");

    // The Linux user is an ordinary first name of its own, not the host account's.
    let user = &record["guest_user"];
    let user_name = user["name"].as_str().unwrap();
    assert_ne!(user_name, "tester");
    assert!(
        user_name.bytes().all(|byte| byte.is_ascii_lowercase()),
        "{user_name}"
    );
    assert_eq!(user["home"], format!("/home/{user_name}"));
    assert_eq!(
        (user["uid"].as_u64(), user["gid"].as_u64()),
        (Some(501), Some(20))
    );
}

#[tokio::test]
async fn an_older_account_is_renamed_once_at_its_next_boot() {
    let mut fixture = Fixture::new().ready().await;
    fixture.wait_for(is_done).await;
    let path = fixture.instance_dir().join("instance.json");
    let mut record: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    // As if the record had been written before host names were chosen.
    record.as_object_mut().unwrap().remove("hostname");
    std::fs::write(&path, serde_json::to_vec(&record).unwrap()).unwrap();

    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
    fixture.runtime.ensure_ready().await.unwrap();

    let events: Vec<String> = fixture
        .drain_events()
        .into_iter()
        .filter_map(|event| match event {
            InstanceEvent::Warning(message) => Some(message),
            _ => None,
        })
        .collect();
    assert!(
        !events
            .iter()
            .any(|message| message.contains("cannot name this Linux")),
        "{events:?}"
    );
    let record: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let name = record["hostname"].as_str().expect("adopted a host name");
    assert!(cm_vm::seed::hostname::is_valid(name), "{name}");
    assert!(!name.starts_with("cm-"), "{name}");
    let user = record["guest_user"]["name"].as_str().unwrap();
    assert_ne!(
        name.split('-').next(),
        Some(user),
        "reuses the Linux user: {name}"
    );
    let os = fixture.hypervisor.os.lock().unwrap();
    assert_eq!(os.count("hostnamectl set-hostname"), 1, "renamed once");
}

#[tokio::test]
async fn a_new_machine_profile_reaches_the_next_boot_only() {
    let fixture = Fixture::new().ready().await;
    fixture.wait_for(is_done).await;
    let first = fixture.hypervisor.last_vm().hardware.clone();
    assert!(first.is_some(), "the first boot carries a profile");

    let mut edited = first.clone().unwrap();
    edited.system.serial = "CM-EDITED-0001".into();
    fixture.runtime.set_hardware(&edited);
    // The VM already running keeps what it was launched with.
    assert_eq!(fixture.hypervisor.last_vm().hardware, first);

    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
    fixture.runtime.ensure_ready().await.unwrap();
    assert_eq!(fixture.hypervisor.launches(), 2);
    let second = fixture.hypervisor.last_vm().hardware.clone().unwrap();
    assert_eq!(second.system.serial, "CM-EDITED-0001");
    assert_eq!(second.nic.mac, first.unwrap().nic.mac);
}

#[tokio::test]
async fn only_what_a_boot_took_before_it_changed_needs_a_restart() {
    let fixture = Fixture::new().created().await;
    let runtime = &fixture.runtime;
    let version = |text| cm_model::ClaudeVersion::parse(text).ok();
    let taken = Resources {
        cpus: 2,
        memory_mib: 4096,
        disk_bytes: 8 << 20,
    };
    runtime.set_resources(taken);
    assert!(!runtime.needs_restart(), "nothing runs");

    fixture.hypervisor.behavior.lock().unwrap().ssh_delay = Duration::from_secs(1);
    let meanwhile = async {
        fixture
            .wait_for(|state| matches!(state, InstanceState::Booting(_)))
            .await;
        runtime.set_claude_version(version("2.1.330"));
        assert!(!runtime.needs_restart(), "that is taken later");
        for changed in [
            Resources { cpus: 4, ..taken },
            Resources {
                memory_mib: 6144,
                ..taken
            },
            Resources {
                disk_bytes: 16 << 20,
                ..taken
            },
        ] {
            runtime.set_resources(changed);
            assert!(runtime.needs_restart(), "{changed:?}");
            runtime.set_resources(taken);
            assert!(!runtime.needs_restart(), "as it was");
        }
        let mut hardware = cm_model::HardwareProfile::default();
        hardware.system.serial = "CM-EDITED-0001".into();
        runtime.set_hardware(&hardware);
        assert!(runtime.needs_restart());
    };
    let (ready, ()) = tokio::join!(runtime.ensure_ready(), meanwhile);
    ready.unwrap();
    assert!(runtime.needs_restart());

    runtime.stop(StopMode::Force).await.unwrap();
    assert!(!runtime.needs_restart(), "the next boot takes them");
    // Only until this test yields again has the next boot begun without having taken anything.
    let mut ready = std::pin::pin!(runtime.ensure_ready());
    while fixture.state() != InstanceState::Starting {
        tokio::task::yield_now().await;
        let poll = poll_fn(|context| Poll::Ready(ready.as_mut().poll(context).is_ready()));
        assert!(!poll.await);
    }
    assert!(!runtime.needs_restart(), "it has yet to");
    ready.await.unwrap();
    assert!(!runtime.needs_restart());
    runtime.set_claude_version(version("2.1.331"));
    assert!(runtime.needs_restart());
}

#[tokio::test]
async fn later_boots_give_up_after_60_seconds() {
    let fixture = Fixture::new().ready().await;
    fixture.wait_for(is_done).await;
    fixture.runtime.stop(StopMode::Force).await.unwrap();
    fixture.hypervisor.behavior.lock().unwrap().ssh_never = true;
    // No timers are pending now, so pausing cannot skip real work.
    tokio::time::pause();
    let started = tokio::time::Instant::now();
    let error = fixture.runtime.ensure_ready().await.unwrap_err();
    assert!(
        matches!(&error, InstanceError::StartFailed(failure) if failure.kind == FailureKind::BootTimeout),
        "{error:?}"
    );
    let elapsed = started.elapsed();
    assert!(
        (Duration::from_secs(60)..Duration::from_secs(65)).contains(&elapsed),
        "{elapsed:?}"
    );
    let vm = fixture.hypervisor.last_vm();
    assert_eq!(*vm.admitted_after.lock().unwrap(), None);
    // Failed is startable again.
    tokio::time::resume();
    fixture.hypervisor.behavior.lock().unwrap().ssh_never = false;
    fixture.runtime.ensure_ready().await.unwrap();
}

#[tokio::test]
async fn stopping_during_boot_cancels_the_boot() {
    let fixture = Fixture::new().created().await;
    fixture.hypervisor.behavior.lock().unwrap().ssh_never = true;
    let starting = fixture.runtime.ensure_ready();
    let stopping = async {
        fixture
            .wait_for(|state| matches!(state, InstanceState::Booting(_)))
            .await;
        fixture.runtime.stop(StopMode::Graceful).await
    };
    let (started, stopped) = tokio::join!(starting, stopping);
    stopped.unwrap();
    assert!(
        matches!(started, Err(InstanceError::StoppedWhileStarting)),
        "{started:?}"
    );
    assert_eq!(
        fixture.state(),
        InstanceState::Stopped(StopCause::Requested)
    );
    let vm = fixture.hypervisor.last_vm();
    // No SSH yet, so the guest was asked through ACPI.
    assert_eq!(vm.acpi_stops.load(Ordering::SeqCst), 1);
    assert!(vm.killed.load(Ordering::SeqCst));
}

#[tokio::test]
async fn a_foreign_host_key_after_the_first_boot_is_fatal() {
    let fixture = Fixture::new().ready().await;
    fixture.wait_for(is_done).await;
    fixture.runtime.stop(StopMode::Force).await.unwrap();
    fixture.hypervisor.behavior.lock().unwrap().foreign_host_key = true;
    let error = fixture.runtime.ensure_ready().await.unwrap_err();
    assert!(
        matches!(&error, InstanceError::StartFailed(failure) if failure.kind == FailureKind::HostKeyMismatch),
        "{error:?}"
    );
    let vm = fixture.hypervisor.last_vm();
    assert_eq!(*vm.admitted_after.lock().unwrap(), None);
}

/// Another disk may be in the place of the account's.
#[tokio::test]
async fn linux_gets_its_shared_folders_once_it_has_shown_its_host_key() {
    let fixture = Fixture::new().created().await;
    fixture.hypervisor.behavior.lock().unwrap().ssh_delay = Duration::from_millis(500);
    let waiting = async {
        fixture
            .wait_for(|state| matches!(state, InstanceState::Booting(_)))
            .await;
        *fixture.hypervisor.last_vm().admitted_after.lock().unwrap()
    };
    let (started, admitted) = tokio::join!(fixture.runtime.ensure_ready(), waiting);
    started.unwrap();
    assert_eq!(admitted, None);
    let vm = fixture.hypervisor.last_vm();
    let commands = *vm.admitted_after.lock().unwrap();
    assert_eq!(commands, Some(0), "before anything mounts them");
}

/// An account of the kind made now, whose new disk gets an identity of its own.
fn with_disk_identity() -> Fixture {
    Fixture::with(of_the_kind_made_now)
}

pub fn of_the_kind_made_now(spec: &mut cm_instance::InstanceSpec) {
    spec.hardware =
        cm_model::HardwareProfile::generate_new(cm_model::HardwareArch::host(), [7; 32], &[], 2048)
            .unwrap();
}

/// A new disk gets its identity from a Linux of its own, which finds it among its folders.
#[tokio::test]
async fn the_worker_for_a_new_disk_gets_it_once_it_has_shown_its_host_key() {
    let fixture = with_disk_identity().created().await;
    let worker = fixture.hypervisor.last_vm();
    assert_eq!(*worker.admitted_after.lock().unwrap(), Some(0));
    assert!(worker.is_stopped(), "it ends before the account is there");
    fixture.runtime.ensure_ready().await.unwrap();
    assert_eq!(fixture.hypervisor.launches(), 2);
    let entries = std::fs::read_dir(fixture.root.join("instances")).unwrap();
    assert_eq!(entries.count(), 1, "nothing of the worker's is left");

    let fixture = with_disk_identity();
    fixture.hypervisor.behavior.lock().unwrap().foreign_host_key = true;
    tokio::select! {
        result = fixture.runtime.create() => panic!("{result:?}"),
        worker = fixture.first_vm_after_some_tries() => {
            assert_eq!(*worker.admitted_after.lock().unwrap(), None);
        }
    }
}

#[tokio::test]
async fn a_new_disk_that_got_no_identity_is_not_kept_and_the_next_try_makes_another() {
    let fixture = with_disk_identity();
    fixture.hypervisor.os.lock().unwrap().disk_identity_failures = 1;
    let error = fixture.runtime.create().await.unwrap_err().to_string();
    assert!(
        error.ends_with("filesystem_tool_failed (tune2fs)"),
        "{error}"
    );
    assert!(fixture.hypervisor.last_vm().is_stopped());
    let instances = fixture.root.join("instances");
    for entry in std::fs::read_dir(&instances).unwrap() {
        let account = entry.unwrap().path();
        assert_eq!(
            account,
            fixture.instance_dir(),
            "the worker's folder is left"
        );
        assert_eq!(std::fs::read_dir(account).unwrap().count(), 0);
    }

    fixture.runtime.create().await.unwrap();
    fixture.runtime.ensure_ready().await.unwrap();
}

#[tokio::test]
async fn ensure_ready_needs_a_created_instance() {
    let fixture = Fixture::new();
    assert!(matches!(
        fixture.runtime.ensure_ready().await,
        Err(InstanceError::NotCreated)
    ));
    assert_eq!(
        fixture.state(),
        InstanceState::Stopped(StopCause::NotStarted)
    );
}

#[tokio::test]
async fn create_never_overwrites_an_account_or_unknown_files() {
    let fixture = Fixture::new().created().await;
    assert!(matches!(
        fixture.runtime.create().await,
        Err(InstanceError::AlreadyCreated)
    ));

    // The account folder may hold other things already, such as the daemon's own files.
    let neighbour = Fixture::new();
    let dir = neighbour.instance_dir();
    std::fs::create_dir_all(dir.join("other")).unwrap();
    std::fs::write(dir.join("other/keep-me"), b"data").unwrap();
    neighbour.runtime.create().await.unwrap();
    assert!(dir.join("other/keep-me").exists());
    assert!(dir.join("vm/disk.img").exists());

    // Our own entries without a record or marker are not ours to touch.
    let stranger = Fixture::new();
    let dir = stranger.instance_dir();
    std::fs::create_dir_all(dir.join("vm")).unwrap();
    std::fs::write(dir.join("vm/keep-me"), b"data").unwrap();
    std::fs::write(dir.join("keep-me"), b"data").unwrap();
    assert!(matches!(
        stranger.runtime.create().await,
        Err(InstanceError::UnknownFiles(_))
    ));
    assert!(dir.join("vm/keep-me").exists());

    // An interrupted create is ours to discard, and only its own entries go.
    std::fs::write(dir.join(".creating"), b"").unwrap();
    stranger.runtime.create().await.unwrap();
    assert!(!dir.join("vm/keep-me").exists());
    assert!(dir.join("keep-me").exists());
    assert!(!dir.join(".creating").exists());
    assert!(dir.join("vm/disk.img").exists());
}

#[tokio::test]
async fn a_create_whose_caller_gives_up_still_finishes() {
    let fixture = Fixture::new();
    tokio::select! {
        biased;
        _ = fixture.wait_for(|state| *state == InstanceState::Creating) => {}
        _ = fixture.runtime.create() => panic!("create finished before it could be abandoned"),
    }
    fixture
        .wait_for(|state| *state == InstanceState::Stopped(StopCause::NotStarted))
        .await;
    assert!(fixture.instance_dir().join("instance.json").exists());
    fixture.runtime.ensure_ready().await.unwrap();
}

#[tokio::test]
async fn a_larger_disk_is_grown_before_the_next_boot() {
    let fixture = Fixture::new().ready().await;
    let disk = fixture.instance_dir().join("vm/disk.img");
    let created = std::fs::metadata(&disk).unwrap().len();
    fixture.runtime.stop(StopMode::Force).await.unwrap();
    let mut resources = Resources {
        cpus: 2,
        memory_mib: 2048,
        disk_bytes: created * 2,
    };
    fixture.runtime.set_resources(resources);
    fixture.runtime.ensure_ready().await.unwrap();
    assert_eq!(std::fs::metadata(&disk).unwrap().len(), created * 2);

    // Disks never shrink: a smaller setting leaves the disk as it is.
    fixture.runtime.stop(StopMode::Force).await.unwrap();
    resources.disk_bytes = created;
    fixture.runtime.set_resources(resources);
    fixture.runtime.ensure_ready().await.unwrap();
    assert_eq!(std::fs::metadata(&disk).unwrap().len(), created * 2);
}
