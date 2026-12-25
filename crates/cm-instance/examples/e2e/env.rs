//! Where the end-to-end account lives and how its runtime is built.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, bail};
use cm_instance::{
    DataPaths, Deps, HostAccount, HostClockWatch, InstanceRuntime, InstanceSpec, Resources,
    SessionSharing,
};
use cm_vm::image::{ImageCache, ImageSource};
use cm_vm::qemu::QemuHypervisor;
use uuid::Uuid;

use crate::report::Report;
use crate::socks::{self, Socks};

const SOCKS_PORT: u16 = 21080;
const ID_FILE: &str = "e2e-instance.id";

pub struct Env {
    pub home: PathBuf,
    pub id: Uuid,
    pub socks: Socks,
    pub report: Report,
    pub account: HostAccount,
    /// QEMU processes that existed before we started any VM.
    pub foreign_qemu: BTreeSet<u32>,
    hypervisor: Arc<QemuHypervisor>,
    images: Arc<ImageCache>,
    clock: HostClockWatch,
}

impl Env {
    pub async fn new(title: &str) -> anyhow::Result<Self> {
        let home = std::env::var_os("CM_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/spike/instance")
            });
        std::fs::create_dir_all(home.join("instances"))?;
        let home = home.canonicalize()?;
        let helper = match std::env::var_os("CM_VMHELPER") {
            Some(path) => PathBuf::from(path),
            None => std::env::var_os("CARGO_TARGET_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target"))
                .join("debug/cm-vmhelper"),
        };
        if !helper.is_file() {
            bail!("{} is missing; run `just helper`", helper.display());
        }
        let images = ImageCache::new(
            home.join("components/linux"),
            home.join("downloads"),
            ImageSource::default(),
        )?;
        if images.current()?.is_none() {
            bail!("no base image in {}/components/linux", home.display());
        }
        let id = match std::fs::read_to_string(home.join(ID_FILE)) {
            Ok(text) => text.trim().parse().context("invalid instance id file")?,
            Err(_) => Uuid::new_v4(),
        };
        // E2E_SOCKS_PORT lets two test homes run at once.
        let port = std::env::var("E2E_SOCKS_PORT")
            .ok()
            .and_then(|port| port.parse().ok())
            .unwrap_or(SOCKS_PORT);
        let socks = Socks::start(socks::binary()?, port, home.join("dev-socks.log")).await?;
        let mut report = Report::new(home.join("e2e-report.txt"), title);
        if socks.is_dns_over_https {
            report.note(
                "network",
                "plain DNS from this Mac is rewritten to 198.18.0.0/15 (fake-ip); the dev proxy answers DNS over HTTPS and dials the looked-up names",
            );
        }
        Ok(Self {
            report,
            id,
            socks,
            account: HostAccount::current()?,
            foreign_qemu: qemu_processes(),
            hypervisor: Arc::new(QemuHypervisor::with_helper(&helper)?),
            images: Arc::new(images),
            clock: HostClockWatch::start(),
            home,
        })
    }

    /// A fresh account: the previous e2e account (and only it) is removed.
    pub fn reset_instance(&mut self) -> anyhow::Result<()> {
        let old = self.home.join("instances").join(self.id.to_string());
        if old.exists() {
            std::fs::remove_dir_all(&old)?;
        }
        self.id = Uuid::new_v4();
        std::fs::write(self.home.join(ID_FILE), format!("{}\n", self.id))?;
        Ok(())
    }

    pub fn runtime(&self, idle_minutes: u32) -> InstanceRuntime {
        let spec = InstanceSpec {
            hardware: cm_model::HardwareProfile::default(),
            id: self.id,
            resources: resources(),
            // The daemon's default; E2E_LOCALE / E2E_TIMEZONE override.
            locale: std::env::var("E2E_LOCALE").unwrap_or_else(|_| "en_US.UTF-8".into()),
            timezone: std::env::var("E2E_TIMEZONE").unwrap_or_else(|_| host_timezone()),
            proxy: Some(self.socks.proxy()),
            lan_access: false,
            build_place: Default::default(),
            has_claude: true,
            has_codex: false,
            claude_version: None,
            guest_browser: false,
            projects: Vec::new(),
            session_sharing: SessionSharing::Off,
            idle_minutes,
            protected_paths: Vec::new(),
            disk_roots: Vec::new(),
            disk_location: None,
        };
        let deps = Deps {
            hypervisor: Arc::clone(&self.hypervisor) as _,
            images: Arc::clone(&self.images),
            paths: DataPaths {
                instances: self.home.join("instances"),
                conversations: self.home.join("conversations"),
                // A stand-in: tests never touch the real ~/.claude/projects.
                mac_conversations: self.home.join("fake-mac-home/.claude/projects"),
            },
            account: self.account.clone(),
            clock: Some(self.clock.clone()),
            packages: None,
        };
        let runtime = InstanceRuntime::new(spec, deps);
        crate::timeline::record_logs(&runtime, &self.home.join("e2e-logs.txt"));
        runtime
    }

    pub fn path(&self, relative: &str) -> PathBuf {
        self.home.join(relative)
    }

    /// The helper process started by this test process, if any.
    pub fn helper_pid(&self) -> Option<u32> {
        let output = std::process::Command::new("pgrep")
            .args(["-P", &std::process::id().to_string(), "cm-vmhelper"])
            .output()
            .ok()?;
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .next()
            .and_then(|line| line.trim().parse().ok())
    }

    /// QEMU processes started since this test process began.
    pub fn our_qemu_processes(&self) -> Vec<u32> {
        qemu_processes()
            .difference(&self.foreign_qemu)
            .copied()
            .collect()
    }

    /// The QEMU this test's helper runs, whatever else started meanwhile (another test home
    /// may run a copy of the same account).
    pub fn account_qemu(&self) -> Vec<u32> {
        let Some(helper) = self.helper_pid() else {
            return Vec::new();
        };
        let output = std::process::Command::new("pgrep")
            .args(["-P", &helper.to_string(), "-x", QEMU_PROCESS])
            .output();
        output
            .map(|output| {
                String::from_utf8_lossy(&output.stdout)
                    .lines()
                    .filter_map(|line| line.trim().parse().ok())
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// QEMU's process name since 0.1.39 (`scripts/macos/vm-assets.sh`).
pub const QEMU_PROCESS: &str = "cm-sandbox";

pub fn qemu_processes() -> BTreeSet<u32> {
    let output = std::process::Command::new("pgrep")
        .args(["-x", QEMU_PROCESS])
        .output();
    output
        .map(|output| {
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .filter_map(|line| line.trim().parse().ok())
                .collect()
        })
        .unwrap_or_default()
}

/// Internet sockets of a process, as `lsof` lists them (empty when none).
pub fn inet_sockets(pid: u32) -> Vec<String> {
    let output = std::process::Command::new("lsof")
        .args(["-nP", "-a", "-i", "-p", &pid.to_string()])
        .output();
    output
        .map(|output| {
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .skip(1)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// `ps` state of a process: `None` once it is gone.
pub fn process_state(pid: u32) -> Option<String> {
    let output = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    let state = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!state.is_empty()).then_some(state)
}

/// CPU seconds used so far by another process (`ps -o time`).
pub fn cpu_seconds(pid: u32) -> Option<f64> {
    let output = std::process::Command::new("ps")
        .args(["-o", "time=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let mut seconds = 0.0;
    for part in text.split(':') {
        seconds = seconds * 60.0 + part.parse::<f64>().ok()?;
    }
    Some(seconds)
}

/// The daemon's default VM, or `E2E_MEMORY_MIB` / `E2E_CPUS`.
fn resources() -> Resources {
    let from_env = |name: &str| std::env::var(name).ok()?.parse::<u32>().ok();
    let default = Resources::default();
    Resources {
        memory_mib: from_env("E2E_MEMORY_MIB").map_or(default.memory_mib, u64::from),
        cpus: from_env("E2E_CPUS").unwrap_or(default.cpus),
        ..default
    }
}

pub fn host_timezone() -> String {
    std::fs::read_link("/etc/localtime")
        .ok()
        .and_then(|target| {
            let text = target.to_string_lossy().into_owned();
            text.split_once("zoneinfo/")
                .map(|(_, zone)| zone.to_owned())
        })
        .unwrap_or_else(|| "UTC".into())
}
