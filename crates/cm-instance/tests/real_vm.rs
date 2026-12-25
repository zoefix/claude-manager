//! A real VM through the public API: create, first boot, a command, stop,
//! second boot, and the drop-kills-the-VM guarantee. No network is needed:
//! the proxy is a local mock that refuses every destination, so provisioning simply fails.
//!
//! Needs Apple Silicon, the signed helper and the base image under
//! `$CM_HOME/components/linux`. Run with:
//!
//! ```text
//! export CARGO_TARGET_DIR=$PWD/target/ws-instance CM_HOME=$PWD/target/spike/instance
//! just helper
//! cargo test -p cm-instance --test real_vm -- --ignored --nocapture
//! ```

#![cfg(target_os = "macos")]
#![allow(clippy::unwrap_used, clippy::expect_used)]
// pgrep and ps only look at this test's own processes.
#![allow(clippy::disallowed_methods)]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cm_instance::{
    DataPaths, Deps, ExitStatus, HostAccount, InstanceRuntime, InstanceSpec, InstanceState,
    ProxyConfig, Resources, SessionCommand, SessionEvent, SessionRequest, SessionSharing,
    StopCause, StopMode,
};
use cm_vm::image::{ImageCache, ImageSource};
use cm_vm::qemu::QemuHypervisor;
use uuid::Uuid;

fn home() -> PathBuf {
    std::env::var_os("CM_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/spike/instance")
        })
}

fn helper() -> PathBuf {
    std::env::var_os("CM_VMHELPER")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("CARGO_TARGET_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target"))
                .join("debug/cm-vmhelper")
        })
}

fn runtime(
    home: &std::path::Path,
    scratch: &std::path::Path,
    id: Uuid,
    proxy: ProxyConfig,
) -> InstanceRuntime {
    let images = ImageCache::new(
        home.join("components/linux"),
        home.join("downloads"),
        ImageSource::default(),
    )
    .unwrap();
    let spec = InstanceSpec {
        hardware: cm_model::HardwareProfile::default(),
        id,
        resources: Resources {
            cpus: 2,
            memory_mib: 2048,
            ..Resources::default()
        },
        locale: "C.UTF-8".into(),
        timezone: "UTC".into(),
        proxy: Some(proxy),
        lan_access: false,
        build_place: Default::default(),
        has_claude: true,
        has_codex: false,
        claude_version: None,
        guest_browser: false,
        projects: Vec::new(),
        session_sharing: SessionSharing::Off,
        idle_minutes: 0,
        protected_paths: Vec::new(),
        disk_roots: Vec::new(),
        disk_location: None,
    };
    let deps = Deps {
        hypervisor: Arc::new(QemuHypervisor::with_helper(&helper()).unwrap()),
        images: Arc::new(images),
        paths: DataPaths {
            instances: scratch.join("instances"),
            conversations: scratch.join("conversations"),
            mac_conversations: scratch.join("mac-conversations"),
        },
        account: HostAccount::current().unwrap(),
        clock: None,
        packages: None,
    };
    InstanceRuntime::new(spec, deps)
}

async fn exec(runtime: &InstanceRuntime, argv: &[&str]) -> (String, ExitStatus) {
    let mut session = runtime
        .open_session(SessionRequest {
            cwd: "/".into(),
            command: SessionCommand::Exec(argv.iter().map(|word| (*word).to_owned()).collect()),
            pty: None,
            env: Vec::new(),
            is_task: false,
        })
        .await
        .unwrap();
    let mut stdout = Vec::new();
    loop {
        match session.recv().await.unwrap() {
            SessionEvent::Stdout(bytes) => stdout.extend_from_slice(&bytes),
            SessionEvent::Exit(status) => return (String::from_utf8(stdout).unwrap(), status),
            _ => {}
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "boots a real VM; see the file header"]
async fn boots_runs_and_stops_a_real_vm() {
    let home = home();
    // Same volume as the base image, so the disk is an APFS clone.
    let scratch = tempfile::Builder::new()
        .prefix("real-vm-")
        .tempdir_in(&home)
        .unwrap();
    let id = Uuid::new_v4();
    let socks = cm_instance::testing::MockSocks::start().await;
    let runtime = runtime(&home, scratch.path(), id, socks.proxy());
    runtime.create().await.unwrap();

    let started = Instant::now();
    runtime.ensure_ready().await.unwrap();
    println!("first boot ready after {:?}", started.elapsed());
    let (output, status) = exec(&runtime, &["sh", "-c", "id -un; echo $HOME"]).await;
    let account = HostAccount::current().unwrap();
    assert_eq!(status, ExitStatus::Code(0));
    assert!(
        output.starts_with(&format!("{}\n", account.name)),
        "{output}"
    );

    runtime.stop(StopMode::Graceful).await.unwrap();
    assert_eq!(
        *runtime.state().borrow(),
        InstanceState::Stopped(StopCause::Requested)
    );
    let started = Instant::now();
    runtime.ensure_ready().await.unwrap();
    let second = started.elapsed();
    println!("second boot ready after {second:?}");
    assert!(second < Duration::from_secs(10));

    // Dropping the runtime is a daemon crash: the helper must go at once.
    let output = std::process::Command::new("pgrep")
        .args(["-P", &std::process::id().to_string(), "cm-vmhelper"])
        .output()
        .unwrap();
    let helpers = String::from_utf8_lossy(&output.stdout).into_owned();
    let helper = helpers.lines().next().unwrap_or("").trim().to_owned();
    assert!(!helper.is_empty(), "no helper process");
    assert_eq!(helpers.lines().count(), 1, "one VM, one helper");
    // A zombie waiting to be reaped is already dead.
    let is_running = || {
        let output = std::process::Command::new("ps")
            .args(["-o", "stat=", "-p", &helper])
            .output()
            .unwrap();
        let state = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        !state.is_empty() && !state.starts_with('Z')
    };
    drop(runtime);
    let deadline = Instant::now() + Duration::from_secs(2);
    while is_running() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!is_running(), "the helper outlived the runtime");
}

async fn assert_environment(
    runtime: &InstanceRuntime,
    zone: &str,
    locale: &str,
    offsets: &[&str],
    phase: &str,
) {
    let command = r#"set -eu
timedatectl show --property=Timezone --value
LC_ALL=C localectl status --no-pager | sed -n 's/^[[:space:]]*System Locale: LANG=//p'
printf '%s\n' "$LANG"
locale 2>/dev/null | sed -n 's/^LANG=//p'
date '+%Z|%z|%s'
"#;
    let (output, status) = exec(runtime, &["sh", "-c", command]).await;
    assert_eq!(status, ExitStatus::Code(0), "{phase}: {output}");
    let lines: Vec<_> = output.lines().collect();
    assert_eq!(lines.len(), 5, "{phase}: {output}");
    assert_eq!(lines[0], zone, "{phase}: timedatectl");
    assert_eq!(lines[1], locale, "{phase}: localectl");
    assert_eq!(lines[2], locale, "{phase}: new session LANG");
    assert_eq!(lines[3], locale, "{phase}: locale");
    let clock: Vec<_> = lines[4].split('|').collect();
    assert_eq!(clock.len(), 3, "{phase}: date");
    assert!(offsets.contains(&clock[1]), "{phase}: {}", lines[4]);
    let timestamp: u64 = clock[2].parse().unwrap();
    let host_timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    assert!(
        timestamp.abs_diff(host_timestamp) < 10,
        "{phase}: the guest clock drifted"
    );
    println!(
        "{phase}: timezone={}, localectl={}, session LANG={}, locale={}, date={}",
        lines[0], lines[1], lines[2], lines[3], lines[4]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "boots one isolated 2 GiB Linux VM; requires the signed helper and existing base image"]
async fn real_environment_switches_live_and_survives_restart() {
    let home = home();
    let scratch = tempfile::Builder::new()
        .prefix("real-environment-")
        .tempdir_in(&home)
        .unwrap();
    let socks = cm_instance::testing::MockSocks::start().await;
    let runtime = runtime(&home, scratch.path(), Uuid::new_v4(), socks.proxy());
    runtime.create().await.unwrap();
    runtime.ensure_ready().await.unwrap();
    for (zone, locale, offsets) in [
        ("America/Chicago", "en_US.UTF-8", &["-0500", "-0600"][..]),
        ("Asia/Taipei", "zh_TW.UTF-8", &["+0800"][..]),
    ] {
        runtime.set_environment(zone, locale).await.unwrap();
        assert_environment(&runtime, zone, locale, offsets, "live").await;
        runtime.stop(StopMode::Graceful).await.unwrap();
        runtime.ensure_ready().await.unwrap();
        assert_environment(&runtime, zone, locale, offsets, "after restart").await;
    }
    runtime.stop(StopMode::Graceful).await.unwrap();
}
