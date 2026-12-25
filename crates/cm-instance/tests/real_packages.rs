//! The Debian packages that ship with the app, installed in a real VM that has no network at
//! all: the proxy refuses every destination, so git can only come from the bundled files.
//! Also checks the apt sources rewrite on the real image.
//!
//! Needs Apple Silicon, a signed helper, and the pinned packages
//! (`python3 -I scripts/linux-packages/packages.py fetch --arch arm64`). On its first run it
//! installs the pinned Debian 13 base image (about 215 MB from cloud.debian.org) into
//! `$CM_HOME`, a throwaway folder; nothing of the user's is read or written. Run with:
//!
//! ```text
//! export CARGO_TARGET_DIR=$PWD/target/ws-instance CM_HOME=$PWD/target/linux-packages-vm
//! just helper   # or CM_VMHELPER=<a cm-vmhelper with QEMU next to it>
//! cargo test -p cm-instance --features test-util --test real_packages -- --ignored --nocapture
//! ```

#![cfg(target_os = "macos")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cm_instance::testing::MockSocks;
use cm_instance::{
    DataPaths, Deps, ExitStatus, HostAccount, InstanceRuntime, InstanceSpec, InstanceState,
    OfflinePackages, ProvisionStep, Provisioning, Resources, SessionCommand, SessionEvent,
    SessionRequest, SessionSharing, StopMode,
};
use cm_vm::image::{ArchiveDigest, ImageCache, ImageSource, PinnedImage};
use cm_vm::qemu::QemuHypervisor;
use uuid::Uuid;

/// What the account server pins for macOS (backend `seed.rs`, 2026-10-21).
const IMAGE_VERSION: &str = "20261021-2638";
const IMAGE_SIZE: u64 = 214_468_324;
const IMAGE_SHA512: &str = "33ffc4f1d6b685b33344043356fcc6b796c49162605ad9b00ef3881c6b92c572b1c066dec9c300457d463f4e92764aa81ab1fcaa22194f8aa3c8fa17323049dc";
const RAW_SHA512: &str = "8a342bc89d56b52ddcbf40b4f231356cc292b60b9f9210913d4f91df3975ded24d86dc12a5dcd31d72b4be23e07ee34a555dd924a19343f3a6aafa5c849858eb";

fn home() -> PathBuf {
    std::env::var_os("CM_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/linux-packages-vm")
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

async fn base_image(home: &Path) -> Arc<ImageCache> {
    let images = ImageCache::new(
        home.join("components/linux"),
        home.join("downloads"),
        ImageSource::default(),
    )
    .unwrap();
    let pinned = PinnedImage {
        version: IMAGE_VERSION.into(),
        url: format!(
            "https://cloud.debian.org/images/cloud/trixie/{IMAGE_VERSION}/debian-13-genericcloud-arm64-{IMAGE_VERSION}.tar.xz"
        )
        .parse()
        .unwrap(),
        digest: ArchiveDigest::Sha512(IMAGE_SHA512.parse().unwrap()),
        size: IMAGE_SIZE,
        raw_sha512: Some(RAW_SHA512.parse().unwrap()),
    };
    images.install_pinned(&pinned, &|_| {}).await.unwrap();
    Arc::new(images)
}

/// What the packages step left behind, one fact per line.
const CHECK_SCRIPT: &str = r#"git --version
dpkg-query -W -f='${Package} ${Version} ${db:Status-Status}\n' git ncurses-term perl
echo "manual: $(apt-mark showmanual git ncurses-term | tr '\n' ' ')"
echo "auto: $(apt-mark showauto perl git-man | tr '\n' ' ')"
grep -h '^Types' /etc/apt/sources.list.d/*.sources | sed 's/^/sources: /'
echo "source lines: $(cat /etc/apt/sources.list /etc/apt/sources.list.d/*.list 2>/dev/null | grep -c '^[[:space:]]*deb-src')"
sudo -n grep 'Commandline:.*no-download' /var/log/apt/history.log | sed 's/^/history: /'
echo "leftovers: $(ls -d /run/cm-packages.* 2>/dev/null | wc -l)"
"#;

async fn exec(runtime: &InstanceRuntime, script: &str) -> (String, ExitStatus) {
    let mut session = runtime
        .open_session(SessionRequest {
            cwd: "/".into(),
            command: SessionCommand::Exec(vec!["sh".into(), "-c".into(), script.into()]),
            pty: None,
            env: Vec::new(),
            is_task: false,
        })
        .await
        .unwrap();
    let mut output = Vec::new();
    loop {
        match session.recv().await.unwrap() {
            SessionEvent::Stdout(bytes) | SessionEvent::Stderr(bytes) => {
                output.extend_from_slice(&bytes);
            }
            SessionEvent::Exit(status) => return (String::from_utf8_lossy(&output).into(), status),
            _ => {}
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "boots a real VM; see the file header"]
async fn bundled_packages_install_in_a_real_vm_without_any_network() {
    let home = home();
    std::fs::create_dir_all(&home).unwrap();
    let packages = OfflinePackages::in_directory(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/linux-packages/arm64"),
    )
    .expect("run packages.py fetch --arch arm64 first");
    let images = base_image(&home).await;
    let scratch = tempfile::Builder::new()
        .prefix("packages-")
        .tempdir_in(&home)
        .unwrap();
    // Refuses every destination: no DNS, no Debian, no Claude Code.
    let socks = MockSocks::start().await;
    let spec = InstanceSpec {
        hardware: cm_model::HardwareProfile::default(),
        id: Uuid::new_v4(),
        resources: Resources {
            cpus: 2,
            memory_mib: 2048,
            ..Resources::default()
        },
        locale: "C.UTF-8".into(),
        timezone: "UTC".into(),
        proxy: Some(socks.proxy()),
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
    let runtime = InstanceRuntime::new(
        spec,
        Deps {
            hypervisor: Arc::new(QemuHypervisor::with_helper(&helper()).unwrap()),
            images,
            paths: DataPaths {
                instances: scratch.path().join("instances"),
                conversations: scratch.path().join("conversations"),
                mac_conversations: scratch.path().join("mac-conversations"),
            },
            account: HostAccount::current().unwrap(),
            clock: None,
            packages: Some(packages),
        },
    );
    let mut events = runtime.events();
    runtime.create().await.unwrap();
    let started = Instant::now();
    runtime.ensure_ready().await.unwrap();
    println!("ready after {:?}", started.elapsed());

    // The packages step is over once Claude Code's begins (and fails: there is no network).
    let mut state = runtime.state();
    let reached = tokio::time::timeout(
        Duration::from_secs(15 * 60),
        state.wait_for(|state| {
            matches!(
                state,
                InstanceState::Ready {
                    provisioning: Provisioning::Running(ProvisionStep::ClaudeCode)
                        | Provisioning::Failed(_)
                }
            )
        }),
    )
    .await
    .expect("provisioning moved on")
    .unwrap()
    .clone();
    println!(
        "packages step done after {:?}: {reached:?}",
        started.elapsed()
    );
    while let Ok(event) = events.try_recv() {
        if let cm_instance::InstanceEvent::Log { line, .. } = &event {
            println!("log: {line}");
        } else if let cm_instance::InstanceEvent::Warning(text) = &event {
            println!("warning: {text}");
        }
    }
    assert!(
        matches!(
            reached,
            InstanceState::Ready {
                provisioning: Provisioning::Running(ProvisionStep::ClaudeCode)
            }
        ),
        "{reached:?}"
    );

    let (output, status) = exec(&runtime, CHECK_SCRIPT).await;
    println!("{output}");
    assert_eq!(status, ExitStatus::Code(0), "{output}");
    let has = |needle: &str| output.contains(needle);
    assert!(output.starts_with("git version 2.47.3"), "{output}");
    assert!(has("git 1:2.47.3-0+deb13u1 installed"), "{output}");
    assert!(has("ncurses-term 6.5+20250216-2 installed"), "{output}");
    assert!(has("manual: git ncurses-term \n"), "{output}");
    assert!(has("auto: git-man perl \n"), "{output}");
    assert!(
        has("sources: Types: deb\n") && !has("deb-src\n"),
        "{output}"
    );
    assert!(has("source lines: 0\n"), "{output}");
    assert!(has("history: ") && has("--no-download"), "{output}");
    assert!(has("leftovers: 0\n"), "{output}");
    let destinations: Vec<String> = socks
        .connects()
        .iter()
        .map(|connect| format!("{connect:?}"))
        .collect();
    println!("proxy saw: {destinations:?}");
    assert!(
        destinations
            .iter()
            .all(|destination| !destination.contains("debian")),
        "{destinations:?}"
    );
    runtime.stop(StopMode::Graceful).await.unwrap();
}
