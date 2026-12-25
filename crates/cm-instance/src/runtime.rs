//! The public handle for one account and the state its tasks share.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use bytes::Bytes;
use cm_model::{DesktopApp, HardwareProfile, Provider};
use cm_netstack::{NetConfig, NetStack, ProxyConfig, ProxyKind};
use cm_vm::Hypervisor;
use cm_vm::image::ImageCache;
use parking_lot::Mutex;
use tokio::sync::{broadcast, watch};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::activity::{Activity, ActivityCounts, ActivityGuard};
use crate::attachments;
use crate::claude_code::ClaudeCodeState;
use crate::claude_instructions::{self, Instructions};
use crate::clock::{HostClockWatch, HostResumed};
use crate::disk_location::{self, DiskLocation};
use crate::environment::{self, Environment};
use crate::error::{InstanceError, Result, chain};
use crate::exit_ip::{self, ExitIp};
use crate::folder_rules::FolderRules;
use crate::install::InstallProgress;
use crate::instance_dir::InstanceDir;
use crate::kept_stopped::KeptStopped;
use crate::machine::Machine;
use crate::monitor_hooks::{self, FollowOutput, FollowPosition, MonitorHooksStatus};
use crate::receiver_plugins::{
    self, InstallOutcome, InstalledPlugin, PluginPackage, RemoveOutcome,
};
use crate::session::{SessionHandle, SessionRequest};
use crate::shares::{self, ShareInputs};
use crate::spec::{
    DataPaths, Deps, HostAccount, InstanceSpec, Project, Resources, SessionSharing, StopMode,
};
use crate::state::{InstanceEvent, InstanceState, StopCause};
use crate::store::InstanceRecord;
use crate::{
    account, cold_cache, create, idle, lifecycle, local_ssh_keys, memory_trim, prepare, session,
};

const EVENT_CAPACITY: usize = 256;
/// The VM's link on the account's gateway.
pub(crate) const VM_LINK: &str = "vm";

/// Runs one account: its VM, network gateway, guest access and lifecycle.
///
/// Dropping it kills the VM at once (the daemon going away must not leave
/// VMs behind); call [`InstanceRuntime::stop`] first for a clean shutdown.
pub struct InstanceRuntime {
    inner: Arc<Inner>,
}

/// Settings that can change while the runtime lives.
#[derive(Debug, Clone)]
pub(crate) struct Settings {
    pub projects: Vec<Project>,
    pub sharing: SessionSharing,
    pub proxy: Option<ProxyConfig>,
    /// Applied at the next boot; the disk only ever grows.
    pub resources: Resources,
    /// The machine Linux is told it runs on; applied at the next boot.
    pub hardware: HardwareProfile,
    pub timezone: String,
    pub locale: String,
    pub build_place: cm_model::BuildPlace,
    /// Taken at each boot's start (`claude_code::begin_boot`).
    pub claude_version: Option<cm_model::ClaudeVersion>,
    pub guest_browser: bool,
}

pub(crate) struct Inner {
    /// As created; what changes later (folders, sharing, proxy) lives in `settings`.
    pub spec: InstanceSpec,
    pub hypervisor: Arc<dyn Hypervisor>,
    pub images: Arc<ImageCache>,
    pub paths: DataPaths,
    pub account: HostAccount,
    /// What may be shared, built once from the spec; [`Inner::rules()`] adds `disk_roots`.
    rules: FolderRules,
    /// Every folder that holds accounts' Linux disks (`InstanceSpec::disk_roots`).
    disk_roots: Mutex<Vec<std::path::PathBuf>>,
    /// Where the account's files are; the disk's place changes only while Linux is stopped
    /// (`disk_location::change`). Whoever works in it takes one copy and keeps to that.
    pub dir: Mutex<InstanceDir>,
    pub settings: Mutex<Settings>,
    /// What the current or last boot took of them for its machine; `None` until it did.
    pub machine_taken: Mutex<Option<(Resources, HardwareProfile)>>,
    pub state: watch::Sender<InstanceState>,
    /// Whether a [`KeptStopped`] is there. Goes up, and is looked at, under the lock of `state`.
    pub is_kept_stopped: AtomicBool,
    pub events: broadcast::Sender<InstanceEvent>,
    pub net: Arc<NetStack>,
    /// Held by whoever is changing the VM's existence: a boot, a stop, crash cleanup.
    pub lifecycle: tokio::sync::Mutex<()>,
    /// Cancels the boot in flight; taken together with state changes.
    pub boot: Mutex<Option<CancellationToken>>,
    /// Cuts short the graceful stop in flight when a forced one arrives.
    pub escalate: Mutex<Option<CancellationToken>>,
    pub machine: Mutex<Option<Arc<Machine>>>,
    /// Serializes share updates so the newest settings always win.
    pub shares_lock: tokio::sync::Mutex<()>,
    /// Same for the time zone and locale.
    pub environment_lock: tokio::sync::Mutex<()>,
    /// The time zone Linux is known to go by, and since which boot (machine generation).
    pub timezone_in_linux: Mutex<Option<(u64, String)>>,
    /// One build-guard update at a time.
    pub builds_lock: tokio::sync::Mutex<()>,
    /// The latest boot (machine generation) that put the build guard in place; 0 for none.
    pub builds_generation: AtomicU64,
    pub install_progress: watch::Sender<Option<InstallProgress>>,
    /// Whether the account has Claude: it can get it, or lose it, while Linux runs.
    pub has_claude: watch::Sender<bool>,
    /// Which Claude Code this boot runs and holds to; `None` before the first boot prepares, and
    /// without Claude.
    pub claude_code: watch::Sender<Option<ClaudeCodeState>>,
    /// Held by whoever installs Claude Code in Linux or takes it out.
    pub claude_turn: tokio::sync::Mutex<()>,
    pub codex: crate::codex::Codex,
    pub packages: Option<crate::OfflinePackages>,
    /// Claude Desktop's installations, one at a time.
    pub desktop: crate::desktop::Flights,
    /// Google Chrome's, one at a time.
    pub chrome: crate::desktop::Flights,
    /// Held while one of those, or an update in the background, runs apt.
    pub apt_turn: tokio::sync::Mutex<()>,
    /// Whether Linux was last seen to have Google Chrome; false until it was asked.
    pub has_chrome: AtomicBool,
    /// Both apps' updates in the background, which openings that install something end, and
    /// when they last failed.
    pub updates: Mutex<crate::desktop::Updates>,
    /// Held by whichever run uses Claude Desktop's or Chrome's apt scope: a run begins by
    /// ending whatever is there, and updates in the background are none of the flights.
    pub desktop_scope: tokio::sync::Mutex<()>,
    pub chrome_scope: tokio::sync::Mutex<()>,
    /// One writing or removal of the guest browser's wiring at a time.
    pub wiring_lock: tokio::sync::Mutex<()>,
    pub activity: Activity,
    /// What Linux last said about its own usage; asked only when the daemon asks.
    pub linux_usage: crate::linux_usage::LinuxProbe,
    /// The boot (machine generation) whose free page reporting is known to be on (`true`) or
    /// off; see `free_page_reporting`.
    pub reporting: tokio::sync::Mutex<Option<(u64, bool)>>,
    /// Cancelled when the runtime is dropped; every task stops with it.
    pub shutdown: CancellationToken,
    /// How long Linux may sit idle before it stops; `None` never stops it.
    idle_limit: watch::Sender<Option<Duration>>,
    /// Kept so the sampler lives as long as this runtime listens to it.
    _clock: Option<HostClockWatch>,
    next_generation: AtomicU64,
    next_session: AtomicU64,
}

impl Inner {
    pub(crate) fn set_state(&self, state: InstanceState) {
        tracing::info!(instance = %self.spec.id, ?state, "state changed");
        self.state.send_replace(state);
    }

    pub(crate) fn emit(&self, event: InstanceEvent) {
        // No subscribers is fine.
        let _ = self.events.send(event);
    }

    pub(crate) fn warn(&self, message: String) {
        tracing::warn!(instance = %self.spec.id, %message, "instance warning");
        self.emit(InstanceEvent::Warning(message));
    }

    pub(crate) fn machine(&self) -> Option<Arc<Machine>> {
        self.machine.lock().clone()
    }

    /// The running machine, only once Linux is ready.
    pub(crate) fn ready_machine(&self) -> Result<Arc<Machine>> {
        if !self.state.borrow().is_ready() {
            return Err(InstanceError::NotRunning);
        }
        self.machine().ok_or(InstanceError::NotRunning)
    }

    pub(crate) fn has_claude(&self) -> bool {
        *self.has_claude.borrow()
    }

    /// Comes before everything that reads, writes or runs what is Claude's.
    pub(crate) fn require_claude(&self) -> Result<()> {
        if self.has_claude() {
            Ok(())
        } else {
            Err(InstanceError::NoClaude)
        }
    }

    /// [`Self::ready_machine`] for what is Claude's.
    pub(crate) fn claude_machine(&self) -> Result<Arc<Machine>> {
        self.require_claude()?;
        self.ready_machine()
    }

    pub(crate) fn dir(&self) -> InstanceDir {
        self.dir.lock().clone()
    }

    /// What the boot in progress goes by from now on for its machine; a change of the settings
    /// after that waits for the next one.
    pub(crate) fn take_machine(&self) -> (Resources, HardwareProfile) {
        let settings = self.settings.lock();
        let taken = (settings.resources, settings.hardware.clone());
        *self.machine_taken.lock() = Some(taken.clone());
        taken
    }

    /// What may be shared now.
    pub(crate) fn rules(&self) -> FolderRules {
        self.rules.clone().with_protected(&self.disk_roots.lock())
    }

    pub(crate) fn share_inputs(&self) -> ShareInputs {
        let settings = self.settings.lock();
        ShareInputs {
            projects: settings.projects.clone(),
            // They are Claude's, and their place in Linux is `~/.claude/projects`.
            sharing: if self.has_claude() {
                settings.sharing
            } else {
                SessionSharing::Off
            },
            paths: self.paths.clone(),
            rules: self.rules(),
            hidden: None,
            guest_home: None,
        }
    }

    pub(crate) fn next_generation(&self) -> u64 {
        self.next_generation.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub(crate) fn next_session_id(&self) -> u64 {
        self.next_session.fetch_add(1, Ordering::Relaxed) + 1
    }
}

impl InstanceRuntime {
    /// Must be called inside a Tokio runtime. Starts nothing but the idle
    /// timer and the gateway; the VM boots on [`InstanceRuntime::ensure_ready`].
    pub fn new(spec: InstanceSpec, deps: Deps) -> Self {
        let net = Arc::new(NetStack::new(match &spec.proxy {
            Some(proxy) => NetConfig::new(proxy.clone()),
            None => NetConfig::without_proxy(),
        }));
        net.set_lan_access(spec.lan_access);
        let resumed = deps.clock.as_ref().map(HostClockWatch::subscribe);
        let rules = FolderRules::new(&spec.protected_paths);
        let dir = InstanceDir::new(&deps.paths.instances, spec.id).at(spec.disk_location.clone());
        let settings = Settings {
            projects: spec.projects.clone(),
            sharing: spec.session_sharing,
            proxy: spec.proxy.clone(),
            resources: spec.resources,
            hardware: spec.hardware.clone(),
            timezone: spec.timezone.clone(),
            locale: spec.locale.clone(),
            build_place: spec.build_place,
            claude_version: spec.claude_version,
            guest_browser: spec.guest_browser,
        };
        let idle_limit =
            (spec.idle_minutes > 0).then(|| Duration::from_secs(u64::from(spec.idle_minutes) * 60));
        let (idle_limit, idle_limits) = watch::channel(idle_limit);
        let inner = Arc::new(Inner {
            dir: Mutex::new(dir),
            hypervisor: deps.hypervisor,
            images: deps.images,
            paths: deps.paths,
            account: deps.account,
            rules,
            disk_roots: Mutex::new(spec.disk_roots.clone()),
            settings: Mutex::new(settings),
            machine_taken: Mutex::new(None),
            state: watch::Sender::new(InstanceState::Stopped(StopCause::NotStarted)),
            is_kept_stopped: AtomicBool::new(false),
            events: broadcast::Sender::new(EVENT_CAPACITY),
            net,
            lifecycle: tokio::sync::Mutex::new(()),
            boot: Mutex::new(None),
            escalate: Mutex::new(None),
            machine: Mutex::new(None),
            shares_lock: tokio::sync::Mutex::new(()),
            environment_lock: tokio::sync::Mutex::new(()),
            timezone_in_linux: Mutex::new(None),
            builds_lock: tokio::sync::Mutex::new(()),
            builds_generation: AtomicU64::new(0),
            install_progress: watch::Sender::new(None),
            has_claude: watch::Sender::new(spec.has_claude),
            claude_code: watch::Sender::new(None),
            claude_turn: tokio::sync::Mutex::new(()),
            codex: crate::codex::Codex::new(spec.has_codex),
            packages: deps.packages,
            desktop: crate::desktop::Flights::default(),
            chrome: crate::desktop::Flights::default(),
            apt_turn: tokio::sync::Mutex::new(()),
            desktop_scope: tokio::sync::Mutex::new(()),
            chrome_scope: tokio::sync::Mutex::new(()),
            has_chrome: AtomicBool::new(false),
            updates: Mutex::default(),
            wiring_lock: tokio::sync::Mutex::new(()),
            activity: Activity::new(),
            linux_usage: crate::linux_usage::LinuxProbe::default(),
            reporting: tokio::sync::Mutex::new(None),
            shutdown: CancellationToken::new(),
            idle_limit,
            _clock: deps.clock,
            next_generation: AtomicU64::new(0),
            next_session: AtomicU64::new(0),
            spec,
        });
        tokio::spawn(idle::run(Arc::clone(&inner), idle_limits));
        tokio::spawn(memory_trim::run(Arc::clone(&inner)));
        tokio::spawn(cold_cache::run(Arc::clone(&inner)));
        if let Some(resumed) = resumed {
            tokio::spawn(follow_host_clock(Arc::clone(&inner), resumed));
        }
        Self { inner }
    }

    /// Opens a service in the running Linux VM without starting it.
    pub async fn open_tcp(&self, port: u16) -> Result<cm_vm::GuestStream> {
        if port == 0 {
            return Err(InstanceError::Busy("invalid TCP port"));
        }
        let machine = self.inner.ready_machine()?;
        let client = machine.connected_client().await?;
        let stream = client.open_tcp(port).await?;
        if machine.tasks.is_cancelled() || !self.inner.state.borrow().is_ready() {
            return Err(InstanceError::NotRunning);
        }
        Ok(cm_vm::GuestStream::new(stream))
    }

    /// The currently ready VM generation, without starting or reconnecting it.
    pub fn tcp_generation(&self) -> Option<u64> {
        let machine = self.inner.ready_machine().ok()?;
        (!machine.tasks.is_cancelled()).then_some(machine.generation)
    }

    /// Opens only the captured VM generation; a replacement is never contacted.
    pub async fn open_tcp_for_generation(
        &self,
        expected_generation: u64,
        port: u16,
    ) -> Result<cm_vm::GuestStream> {
        if port == 0 {
            return Err(InstanceError::Busy("invalid TCP port"));
        }
        let machine = self.inner.ready_machine()?;
        if machine.generation != expected_generation || machine.tasks.is_cancelled() {
            return Err(InstanceError::NotRunning);
        }
        tokio::select! {
            biased;
            () = machine.tasks.cancelled() => Err(InstanceError::NotRunning),
            result = async {
                let client = machine.connected_client().await?;
                let stream = client.open_ipv4_loopback(port).await?;
                if machine.tasks.is_cancelled() {
                    return Err(InstanceError::NotRunning);
                }
                Ok(cm_vm::GuestStream::new(stream))
            } => result,
        }
    }

    pub fn id(&self) -> Uuid {
        self.inner.spec.id
    }

    /// Generates keys, clones the current base image and writes the seed.
    pub async fn create(&self) -> Result<()> {
        create::create(&self.inner).await
    }

    /// Whether `create` finished for this account, so it can boot.
    pub async fn is_created(&self) -> Result<bool> {
        crate::boot::is_created(&self.inner).await
    }

    /// Builds an isolated export disk without modifying the stopped account.
    pub async fn export_disk_without_sessions(
        &self,
        workspace: std::path::PathBuf,
        cancel: &CancellationToken,
        progress: Option<crate::ExportProgress>,
        gate: crate::ExportGate<'_>,
    ) -> Result<crate::ExportedDisk> {
        crate::archive_export::run(Arc::clone(&self.inner), workspace, cancel, progress, gate).await
    }

    /// Whether cloud-init finished once, as persisted across runtime restarts.
    pub async fn first_boot_done(&self) -> Result<bool> {
        let record = self.inner.dir().record();
        tokio::task::spawn_blocking(move || {
            InstanceRecord::load(&record)
                .map(|record| record.is_some_and(|record| record.first_boot_done))
        })
        .await
        .map_err(|error| {
            InstanceError::io("reading the account initialization")(std::io::Error::other(error))
        })?
    }

    /// Boots Linux unless it is ready; joins a boot that is already running.
    pub async fn ensure_ready(&self) -> Result<()> {
        lifecycle::ensure_ready(&self.inner).await
    }

    /// Opens a terminal or exec session. `claude` sessions wait for provisioning.
    pub async fn open_session(&self, request: SessionRequest) -> Result<SessionHandle> {
        session::open(&self.inner, request).await
    }

    /// A `claude` session in the account's home folder, for Claude Code's own commands.
    pub async fn open_home_session(
        &self,
        arguments: Vec<String>,
        pty: cm_guest::Pty,
        env: Vec<(String, String)>,
    ) -> Result<SessionHandle> {
        self.inner.require_claude()?;
        lifecycle::ensure_ready(&self.inner).await?;
        let home = self.inner.ready_machine()?.user.home.clone();
        session::open_in_linux(
            &self.inner,
            SessionRequest {
                cwd: home.into(),
                command: crate::session::SessionCommand::Claude(arguments),
                pty: Some(pty),
                env,
                is_task: false,
            },
        )
        .await
        .map(|(handle, _)| handle)
    }

    /// Runs `argv` in Linux for the daemon's own use, without a terminal and from `/`. Fails
    /// with `NotRunning` unless Linux is ready; never boots it, never waits for provisioning,
    /// and never counts as activity.
    pub async fn open_service(&self, argv: Vec<String>) -> Result<SessionHandle> {
        session::open_service(&self.inner, argv).await
    }

    /// Whether `app` (Claude Desktop, or Google Chrome), what it needs and our current
    /// `assets` are installed in Linux. `NotRunning` unless Linux is ready; never boots it
    /// and never counts as activity.
    pub async fn desktop_installed(
        &self,
        assets: &crate::DesktopAssets,
        app: DesktopApp,
    ) -> Result<bool> {
        crate::desktop::is_installed(&self.inner, assets, app).await
    }

    /// Installs `app` from its maker's repository with our `assets`, or brings them up to
    /// date; `progress` hears of downloads. One run at a time per
    /// account and app: callers meanwhile wait for it and see its progress, and a caller that
    /// gives up does not cut it short. Holds Linux up while it runs; `NotRunning` unless Linux
    /// is ready. This is also what repairs a Chrome that did not install. It never writes the
    /// guest browser's wiring (every boot does).
    ///
    /// Google Chrome's refusals are `InstanceError::Chrome`. Opening never waits for a newer
    /// app: that comes in the background after a boot, and only while the app is not open.
    pub async fn install_desktop(
        &self,
        assets: &crate::DesktopAssets,
        app: DesktopApp,
        progress: &mut (dyn FnMut(crate::DesktopProgress) + Send),
    ) -> Result<()> {
        crate::desktop::install(&self.inner, assets, app, progress).await
    }

    /// Whether Linux was last seen to have Google Chrome (`check_chrome`, and what installs
    /// it).
    pub fn has_chrome(&self) -> bool {
        self.inner.has_chrome.load(Ordering::Acquire)
    }

    /// Asks the running Linux whether it has Google Chrome.
    pub async fn check_chrome(&self) -> Result<bool> {
        crate::desktop::check_chrome(&self.inner).await
    }

    /// Whether something in the running Linux listens on `port` of its `localhost`.
    pub async fn is_listening(&self, port: u16) -> Result<bool> {
        crate::guest_browser::is_listening(&self.inner, port).await
    }

    /// Gets Claude Desktop's next start ready (`docs/claude-desktop.md`〈內建功能〉): writes
    /// Claude Manager's plugin for its Code tab and removes earlier ones, and merges our
    /// entries into its Chat tab's MCP servers unless it runs. As the user inside Linux;
    /// `NotRunning` unless Linux is ready, never boots it and never counts as activity.
    pub async fn prepare_desktop_session(
        &self,
        preparation: &crate::DesktopPreparation,
    ) -> Result<crate::DesktopPrepared> {
        crate::desktop::prepare(&self.inner, preparation).await
    }

    /// Tells `changed` whenever the account Claude Desktop is signed in with may have changed,
    /// for as long as Claude Desktop is open; what it is now, [`Self::signed_in_account`] reads.
    /// Ends by itself after most of an hour. Never counts as activity.
    pub fn watch_desktop_account(
        &self,
        changed: tokio::sync::mpsc::Sender<()>,
    ) -> impl Future<Output = Result<()>> + Send + use<> {
        let inner = Arc::clone(&self.inner);
        async move { crate::desktop::watch_account(&inner, changed).await }
    }

    /// Opens the session of a desktop app (`DesktopSession::app`, `docs/claude-desktop.md`):
    /// exec, no terminal, from `/`. It counts as activity while it is open.
    pub async fn open_desktop_session(
        &self,
        session: impl Into<crate::DesktopSession>,
    ) -> Result<SessionHandle> {
        crate::desktop::open_session(&self.inner, &session.into()).await
    }

    /// Replaces the shared folders; applied at once when Linux is running. Each
    /// project must be exactly the canonical path and identity the daemon resolved.
    pub async fn set_projects(&self, projects: Vec<Project>) -> Result<()> {
        shares::validate_projects(&projects, &self.inner.rules()).await?;
        self.inner.settings.lock().projects = projects;
        self.apply_shares_if_running().await
    }

    /// Replaces `InstanceSpec::disk_roots`; the same list again does nothing. What may be
    /// shared follows at once. A running Linux hides only what was listed when it started, so
    /// it loses a shared folder around a new entry until it restarts
    /// ([`crate::Rejection::NeedsRestart`]).
    pub async fn set_disk_roots(&self, roots: Vec<std::path::PathBuf>) -> Result<()> {
        {
            let mut current = self.inner.disk_roots.lock();
            if *current == roots {
                return Ok(());
            }
            *current = roots;
        }
        // Even while the connection to Linux is down: a folder around a new entry is withdrawn
        // on this computer, before Linux is asked anything.
        match self.inner.machine() {
            Some(machine) if machine.has_connected() => self.apply_shares(machine).await,
            _ => Ok(()),
        }
    }

    pub async fn set_session_sharing(&self, mode: SessionSharing) -> Result<()> {
        self.inner.settings.lock().sharing = mode;
        self.apply_shares_if_running().await
    }

    /// Switches proxies: existing connections are reset and DNS starts over.
    pub async fn set_proxy(&self, proxy: ProxyConfig) -> Result<()> {
        self.set_upstream(proxy, ProxyKind::Server).await
    }

    /// [`InstanceRuntime::set_proxy`] for a proxy of the given kind, such as the local relay
    /// of the proxy engine.
    pub async fn set_upstream(&self, proxy: ProxyConfig, kind: ProxyKind) -> Result<()> {
        self.inner.settings.lock().proxy = Some(proxy.clone());
        self.inner.net.set_upstream(proxy, kind);
        Ok(())
    }

    /// Lets Linux reach private (LAN) addresses directly from this computer, or stops it, at
    /// once and without restarting Linux; turning it off resets the LAN connections.
    pub fn set_lan_access(&self, enabled: bool) {
        self.inner.net.set_lan_access(enabled);
    }

    /// Takes the proxy away: existing connections are reset, DNS starts over, and from then
    /// on nothing leaves the gateway until the next `set_proxy`.
    /// Linux keeps running; it does not start again without a proxy.
    pub fn clear_proxy(&self) {
        self.inner.settings.lock().proxy = None;
        self.inner.net.clear_proxy();
    }

    /// Changes Linux's time zone (IANA name) and locale (`ll[_CC].UTF-8` or `C.UTF-8`).
    /// Applied at once when Linux is running and kept on its disk; otherwise at the
    /// next boot. Does nothing inside Linux when both are already in place.
    pub async fn set_environment(&self, timezone: &str, locale: &str) -> Result<()> {
        let environment = Environment::new(timezone, locale)?;
        {
            let mut settings = self.inner.settings.lock();
            settings.timezone = environment.timezone;
            settings.locale = environment.locale;
        }
        // Before SSH is up, the boot's preparation applies the newest settings.
        let Some(machine) = self
            .inner
            .machine()
            .filter(|machine| machine.client().is_some())
        else {
            return Ok(());
        };
        // In its own task: a caller that gives up must not cut a change short.
        let inner = Arc::clone(&self.inner);
        tokio::spawn(async move {
            environment::apply_current(&inner, &machine).await?;
            inner.codex.environment_changed();
            Ok(())
        })
        .await
        .map_err(InstanceError::join("setting the time zone and locale"))?
    }

    /// Whether the current boot of Linux goes by the time zone of the settings. A boot does not
    /// fail over it: whoever lets the account be used has to ask.
    pub fn has_timezone(&self) -> bool {
        let Some(machine) = self.inner.machine() else {
            return false;
        };
        let wanted = (
            machine.generation,
            self.inner.settings.lock().timezone.clone(),
        );
        self.inner.timezone_in_linux.lock().as_ref() == Some(&wanted)
    }

    /// Whether the current boot of Linux put the build guard in place, so that the Claude Code
    /// sessions the daemon starts bring it in their own settings (`builds::session_settings`).
    pub fn has_build_guard(&self) -> bool {
        self.inner.machine().is_some_and(|machine| {
            machine.generation == self.inner.builds_generation.load(Ordering::Acquire)
        })
    }

    /// Where its builds run (docs/host-builds.md). Applied at once when Linux is running,
    /// in the background so a slow Linux never holds the caller; otherwise at the next boot.
    pub fn set_build_place(&self, place: cm_model::BuildPlace) {
        self.inner.settings.lock().build_place = place;
        let Some(machine) = self
            .inner
            .machine()
            .filter(|machine| machine.client().is_some())
        else {
            return;
        };
        let inner = Arc::clone(&self.inner);
        tokio::spawn(async move {
            if let Err(error) = crate::builds::apply_current(&inner, &machine).await {
                inner.warn(format!(
                    "cannot change where builds run: {}",
                    crate::error::chain(&error)
                ));
            }
        });
    }

    /// The Claude Code release Linux is held to, or `None` to follow the latest. Takes effect
    /// when Linux starts again: that boot installs it if needed and turns Claude Code's own
    /// updates off (or on again).
    pub fn set_claude_version(&self, version: Option<cm_model::ClaudeVersion>) {
        self.inner.settings.lock().claude_version = version;
    }

    /// Which Claude Code the current or last boot runs, and the release it holds it to.
    pub fn claude_code(&self) -> watch::Receiver<Option<ClaudeCodeState>> {
        self.inner.claude_code.subscribe()
    }

    /// Whether the account has Claude. Without it nothing of Claude's is read, written, started
    /// or asked for in Linux: what is only Claude's fails with `NoClaude`.
    pub fn has_claude(&self) -> bool {
        self.inner.has_claude()
    }

    /// The account got Claude: a running Linux installs Claude Code at once, a stopped one when
    /// it starts. Asked for again, it tries once more what failed.
    pub fn want_claude(&self) {
        crate::claude_code::want(&self.inner);
    }

    /// Ends what runs of Claude Code and Claude Desktop and takes both out. Their conversations,
    /// settings and sign-ins in the home folder go only with `deletes_records`. Fails with
    /// `NotRunning`, and changes nothing, unless Linux is ready. After any other failure some of
    /// it may be gone, and the account is without Claude until [`Self::want_claude`].
    pub async fn remove_claude(&self, deletes_records: bool) -> Result<()> {
        crate::claude_code::remove(&self.inner, deletes_records).await
    }

    /// The release the current boot took from the settings (`Some(None)`: the latest), or
    /// `None` while a boot has yet to take it: a change made before then needs no restart.
    pub fn claude_version_taken(&self) -> Option<Option<cm_model::ClaudeVersion>> {
        self.inner
            .claude_code
            .borrow()
            .as_ref()
            .map(|state| state.pinned)
    }

    /// How far the installation of the account's Codex is; `Waiting` for an account without one.
    pub fn codex(&self) -> watch::Receiver<crate::CodexInstall> {
        self.inner.codex.install()
    }

    /// Waits until the account's Codex is installed and until its service listens, which it
    /// starts. Never waits for Claude Code and never boots Linux; `NotRunning` once Linux stops.
    /// What keeps it from being used is `InstanceError::Codex`.
    pub async fn codex_ready(&self) -> Result<()> {
        crate::codex::ready(&self.inner, None).await
    }

    /// The same for a conversation that is about to open in `folder`, as Linux names it: the MCP
    /// servers in the settings of the project there keep their names as well, though Codex may
    /// not trust it yet. Codex opens no conversation where one name leads to two servers.
    pub async fn codex_ready_in(&self, folder: &str) -> Result<()> {
        crate::codex::ready(&self.inner, Some(folder)).await
    }

    /// Ends the service, which holds memory for as long as it runs, unless somebody uses it: a
    /// conversation, a terminal, or whoever was just told by `codex_ready` that it listens.
    /// Whether it does not run any more; `codex_ready` starts it again.
    pub async fn rest_codex(&self) -> Result<bool> {
        crate::codex::rest(&self.inner).await
    }

    /// The MCP servers every conversation with Codex has from now on, `codex` in a terminal
    /// included: by name, what its settings have under `[mcp_servers.<name>]`. A name the
    /// person's own settings use stays theirs. Linux keeps them, also for its next boot.
    pub async fn set_codex_servers(
        &self,
        servers: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<()> {
        crate::codex::set_servers(&self.inner, servers).await
    }

    /// The account got a Codex while its Linux runs, or asked to try a failed install again.
    pub fn want_codex(&self) {
        self.inner.codex.want();
    }

    /// Stops the service and takes the program out. `~/.codex` goes only with `deletes_records`.
    pub async fn remove_codex(&self, deletes_records: bool) -> Result<()> {
        crate::codex::remove(&self.inner, deletes_records).await
    }

    /// The machine the next boot presents. Takes effect when Linux starts again.
    pub fn set_hardware(&self, hardware: &HardwareProfile) {
        self.inner.settings.lock().hardware = hardware.clone();
    }

    /// CPUs and memory for the next boot. A larger disk is grown before the next boot and
    /// Linux grows its file system as it starts; disks never shrink.
    pub fn set_resources(&self, resources: Resources) {
        self.inner.settings.lock().resources = resources;
    }

    /// Whether the Linux that runs or starts goes by other CPUs, memory or disk size, another
    /// machine or another Claude Code release than the settings have by now, which the next boot
    /// takes. One that has yet to take them takes the newest.
    pub fn needs_restart(&self) -> bool {
        let inner = &self.inner;
        if !inner.state.borrow().is_active() {
            return false;
        }
        let claude_version = self.claude_version_taken();
        let settings = inner.settings.lock();
        let machine = inner.machine_taken.lock();
        claude_version.is_some_and(|taken| taken != settings.claude_version)
            || machine.as_ref().is_some_and(|(resources, hardware)| {
                *resources != settings.resources || *hardware != settings.hardware
            })
    }

    /// Stops Linux gracefully after this long without sessions, holds or provisioning;
    /// `None` (or zero) never does. Takes effect at once and restarts the countdown.
    pub fn set_idle_limit(&self, limit: Option<Duration>) {
        let limit = limit.filter(|limit| !limit.is_zero());
        self.inner.idle_limit.send_if_modified(|current| {
            let is_changed = *current != limit;
            *current = limit;
            is_changed
        });
    }

    /// The proxy's public address, asked from the Mac through the same proxy.
    pub async fn check_exit_ip(&self) -> Result<ExitIp> {
        let proxy = self.inner.settings.lock().proxy.clone();
        let proxy = proxy.ok_or(InstanceError::NoProxy)?;
        Ok(exit_ip::check_exit_ip(&proxy).await?)
    }

    /// The email address Claude Code inside Linux is signed in with, and the plan it
    /// recorded for it, read from `~/.claude.json`; `None` when it is not signed in.
    pub async fn signed_in_account(&self) -> Result<Option<account::SignedInAccount>> {
        account::signed_in(&self.inner).await
    }

    /// The account's two sign-ins of Claude Code, and the account Claude Desktop is signed in
    /// with.
    pub async fn sign_ins(&self) -> Result<account::SignIns> {
        account::read_sign_ins(&self.inner).await
    }

    /// Makes a place Claude Code keeps a sign-in in ready for a session in `cwd` (a path inside
    /// Linux); with `check` also asks Claude Code whom it is signed in as there.
    pub async fn prepare_engine_place(
        &self,
        place: account::EnginePlace,
        cwd: Option<&str>,
        check: bool,
    ) -> Result<crate::engine_place::ReadyPlace> {
        crate::engine_place::prepare(&self.inner, place, cwd, check).await
    }

    /// `claude auth logout` in `place`: whom it is still signed in as.
    pub async fn sign_out_engine_place(
        &self,
        place: account::EnginePlace,
    ) -> Result<crate::engine_place::SignedInPlace> {
        crate::engine_place::sign_out(&self.inner, place).await
    }

    /// The conversations Claude Code has open inside Linux right now. Fails with `NotRunning`
    /// unless Linux is ready; never boots it.
    pub async fn open_conversations(&self) -> Result<Vec<cm_conversations::Registered>> {
        crate::open_conversations::read(&self.inner).await
    }

    /// The Claude Code transcripts on Linux's own disk, newest first; those in `known` that did
    /// not change are only named. Fails with `NotRunning` unless Linux is ready; never boots it
    /// and never counts as activity.
    pub async fn list_conversations(
        &self,
        known: &[crate::KnownTranscript],
    ) -> Result<crate::TranscriptListing> {
        crate::conversation_list::list(&self.inner, known).await
    }

    /// The conversation view and how moving Linux's own conversations into it went; `None`
    /// unless Linux runs.
    pub async fn conversation_status(&self) -> Option<crate::ConversationStatus> {
        crate::conversation_status::read(&self.inner).await
    }

    /// The conversation view as the last update of the shared folders left it; `None` unless
    /// Linux runs. Asks Linux nothing.
    pub fn conversation_mount(&self) -> Option<crate::ConversationMount> {
        self.inner
            .ready_machine()
            .ok()
            .map(|machine| machine.conversations())
    }

    /// How moving the conversations on Linux's own disk into the view goes; `None` unless Linux
    /// runs and the view is mounted. Asks Linux nothing; [`InstanceEvent::ConversationsChanged`]
    /// says when to look again.
    pub fn conversation_move(&self) -> Option<crate::ConversationMove> {
        self.inner
            .ready_machine()
            .ok()
            .and_then(|machine| machine.conversation_move())
    }

    /// Ends the Claude Code processes in Linux that registered conversation `session`. Fails
    /// with `NotRunning` unless Linux is ready.
    pub async fn stop_conversation(&self, session: &str) -> Result<crate::StoppedConversation> {
        crate::conversation_files::stop(&self.inner, session).await
    }

    /// Like [`Self::stop_conversation`], but leaves the Claude Code that Claude Desktop runs.
    pub async fn release_conversation(&self, session: &str) -> Result<crate::StoppedConversation> {
        crate::conversation_files::release(&self.inner, session).await
    }

    /// Removes what belongs to conversation `session` alone under `~/.claude` in Linux. Fails
    /// with `NotRunning` unless Linux is ready.
    pub async fn remove_conversation_files(
        &self,
        session: &str,
    ) -> Result<crate::RemovedConversationFiles> {
        crate::conversation_files::remove(&self.inner, session).await
    }

    /// Clears the temporary files Claude Code left in Linux for `sessions`, conversations nobody
    /// goes on with: each only when nothing touched them for `quiet` and nothing uses them. Fails
    /// with `NotRunning` unless Linux is ready; never boots it and never counts as activity.
    pub async fn clear_scratch(
        &self,
        sessions: &[String],
        quiet: Duration,
    ) -> Result<crate::ClearedScratch> {
        crate::scratch::clear(&self.inner, sessions, quiet).await
    }

    /// Writes a file attached to a chat message to `~/.cache/cm/attachments/<folder>/<name>` in
    /// Linux and answers its absolute path; attachment folders older than 30 days go then.
    /// `folder` and `name` are plain names, and `folder` is a new one. Fails with `NotRunning`
    /// unless Linux is ready; never boots it. Fails with `NotEnoughLinuxDisk`, the file
    /// unwritten, when less than [`crate::attachment_space_needed`] is free.
    pub async fn save_attachment(
        &self,
        folder: &str,
        name: &str,
        content: Bytes,
    ) -> Result<String> {
        attachments::save(&self.inner, folder, name, content).await
    }

    /// What the user inside Linux tells every conversation with `of`: `~/.claude/CLAUDE.md`, or
    /// Codex's `~/.codex/AGENTS.md`. Fails with `NotRunning` unless Linux is ready; never boots
    /// it and never counts as activity.
    pub async fn instructions(&self, of: Provider) -> Result<Instructions> {
        claude_instructions::read(&self.inner, of).await
    }

    /// Replaces that file with `content`, creating its folder if needed, but only while it still
    /// holds the revision `expected` names (`None`: no file); otherwise `InstructionsChanged`
    /// and nothing is written. Fails with `NotRunning` unless Linux is ready.
    pub async fn save_instructions(
        &self,
        of: Provider,
        content: String,
        expected: Option<String>,
    ) -> Result<Instructions> {
        claude_instructions::write(&self.inner, of, content, expected).await
    }

    /// Makes `keys` the only keys an SSH client on this computer may sign in with as the
    /// user inside Linux: the lines of `~/.ssh/authorized_keys` with the comment
    /// `cm-local-access`. Every other line, Claude Manager's own key among them, stays as it
    /// is; an empty list removes ours, and repeating a call changes nothing.
    ///
    /// Each key is one line, `ssh-ed25519 <base64>`, optionally followed by a comment that is
    /// replaced by ours; line breaks, `authorized_keys` options and other key types are
    /// refused before Linux hears of them. Fails with `NotRunning` unless Linux is ready and
    /// never boots it.
    pub async fn set_local_ssh_keys(&self, keys: &[String]) -> Result<()> {
        local_ssh_keys::set(&self.inner, keys).await
    }

    /// The monitoring hook's files and who Claude Code is signed in as; `NotRunning` unless
    /// Linux is ready. Never boots it and never counts as activity, as the rest below.
    pub async fn monitor_hooks_status(&self) -> Result<MonitorHooksStatus> {
        monitor_hooks::status(&self.inner).await
    }

    /// Writes the monitoring hook and the managed settings that run it, as root.
    pub async fn install_monitor_hooks(&self) -> Result<()> {
        monitor_hooks::install(&self.inner).await
    }

    /// Removes the monitoring hook, its settings and the user's event file.
    pub async fn remove_monitor_hooks(&self) -> Result<()> {
        monitor_hooks::remove(&self.inner).await
    }

    /// Writes the renewal reminder the chat plugin `cm` shows in Claude Code (a JSON object),
    /// or removes it for `None`; `NotRunning` unless Linux is ready.
    pub async fn set_renewal_reminder(&self, reminder: Option<&serde_json::Value>) -> Result<()> {
        monitor_hooks::set_renewal(&self.inner, reminder).await
    }

    /// Follows the monitoring event file from `from`; see `monitor_hooks::follow`.
    pub async fn follow_monitor_events(
        &self,
        from: FollowPosition,
        sink: tokio::sync::mpsc::Sender<FollowOutput>,
    ) -> Result<()> {
        monitor_hooks::follow(&self.inner, from, sink).await
    }

    /// Every receiver plugin Linux has a record of, installed or failed; `NotRunning`
    /// unless Linux is ready.
    pub async fn receiver_plugins(&self) -> Result<Vec<InstalledPlugin>> {
        receiver_plugins::status(&self.inner).await
    }

    /// Installs `plugin` as root, or upgrades it to a new package; nothing runs when that
    /// package is already installed. A failing install script keeps what was there before.
    pub async fn install_receiver_plugin(&self, plugin: &PluginPackage) -> Result<InstallOutcome> {
        receiver_plugins::install(&self.inner, plugin).await
    }

    /// Runs the plugin's uninstall script, if any, then deletes the plugin whatever it did.
    pub async fn remove_receiver_plugin(&self, id: Uuid) -> Result<RemoveOutcome> {
        receiver_plugins::remove(&self.inner, id).await
    }

    /// The running VM's host processes and disk counters, read now. Fails with `NotRunning`
    /// unless Linux is ready; never boots it and never counts as activity, as the two below.
    pub async fn machine_usage(&self) -> Result<crate::MachineUsage> {
        crate::usage::machine(&self.inner).await
    }

    /// Linux's own view of its processors and memory, asked at most once per `period`; in
    /// between, and while it is asked, callers get the last answer (`None` before the first).
    pub async fn linux_usage(&self, period: Duration) -> Result<Option<crate::LinuxUsage>> {
        crate::linux_usage::read(&self.inner, period).await
    }

    /// The account's Linux disk on this computer.
    pub fn disk_path(&self) -> std::path::PathBuf {
        self.inner.dir().disk()
    }

    /// Where the account's Linux disk is from now on, `None` for the data folder; no file
    /// moves. Fails with `Busy` unless Linux is stopped, and waits for an export to end.
    pub async fn set_disk_location(&self, location: Option<DiskLocation>) -> Result<()> {
        disk_location::change(&self.inner, location).await
    }

    /// Has nothing start or make Linux until the answer is dropped, not even what opens an app
    /// or a terminal by itself. Fails with `Busy` unless Linux is stopped, and waits for an
    /// export to end.
    pub async fn keep_stopped(&self) -> Result<KeptStopped> {
        KeptStopped::new(&self.inner).await
    }

    /// [`InstanceDir::check_location`] for this account, as a boot and `create` do first.
    pub async fn check_disk_location(&self) -> Result<()> {
        disk_location::check(self.inner.dir()).await
    }

    /// A graceful stop ends Claude Desktop's open sessions before Linux powers off.
    pub async fn stop(&self, mode: StopMode) -> Result<()> {
        lifecycle::stop(&self.inner, mode, StopCause::Requested).await
    }

    /// How much longer than usual a graceful stop may take now: the time Claude Desktop's open
    /// sessions get to end first.
    pub fn extra_stop_time(&self) -> Duration {
        match self.inner.machine() {
            Some(machine) if machine.has_open_desktop() => crate::desktop::DESKTOP_END_LIMIT,
            _ => Duration::ZERO,
        }
    }

    /// Re-syncs after the Mac slept: guest clock, DNS connections, proxy health.
    /// [`crate::HostClockWatch`] calls this automatically when passed in `Deps`.
    pub async fn host_resumed(&self, slept: Duration) {
        handle_resume(&self.inner, slept).await;
    }

    pub fn state(&self) -> watch::Receiver<InstanceState> {
        self.inner.state.subscribe()
    }

    pub fn events(&self) -> broadcast::Receiver<InstanceEvent> {
        self.inner.events.subscribe()
    }

    /// The account's gateway.
    pub fn net(&self) -> Arc<NetStack> {
        Arc::clone(&self.inner.net)
    }

    /// Download progress while Claude Code is being installed; `None` otherwise.
    pub fn install_progress(&self) -> watch::Receiver<Option<InstallProgress>> {
        self.inner.install_progress.subscribe()
    }

    /// Open user sessions and holds; zero of both lets the idle timer run.
    pub fn activity(&self) -> watch::Receiver<ActivityCounts> {
        self.inner.activity.subscribe()
    }

    /// Keeps the account from idling out (e.g. a pin) until the guard drops.
    pub fn hold(&self) -> ActivityGuard {
        self.inner.activity.hold()
    }

    async fn apply_shares_if_running(&self) -> Result<()> {
        // Before SSH is up, the boot's preparation applies the newest settings.
        match self.inner.machine() {
            Some(machine) if machine.client().is_some() => self.apply_shares(machine).await,
            _ => Ok(()),
        }
    }

    async fn apply_shares(&self, machine: Arc<Machine>) -> Result<()> {
        // In its own task: a caller that gives up must not leave a half-applied change.
        let inner = Arc::clone(&self.inner);
        tokio::spawn(async move {
            prepare::apply_shares(&inner, &machine, shares::VIEW_LIVE_LIMIT).await
        })
        .await
        .map_err(InstanceError::join("applying shared folders"))?
    }
}

impl Drop for InstanceRuntime {
    fn drop(&mut self) {
        self.inner.shutdown.cancel();
        if let Some(machine) = self.inner.machine.lock().take() {
            machine.kill();
        }
    }
}

async fn follow_host_clock(inner: Arc<Inner>, mut resumed: broadcast::Receiver<HostResumed>) {
    loop {
        let event = tokio::select! {
            () = inner.shutdown.cancelled() => return,
            event = resumed.recv() => event,
        };
        match event {
            Ok(HostResumed { slept }) => handle_resume(&inner, slept).await,
            Err(broadcast::error::RecvError::Lagged(_)) => {}
            Err(broadcast::error::RecvError::Closed) => return,
        }
    }
}

async fn handle_resume(inner: &Arc<Inner>, slept: Duration) {
    inner.emit(InstanceEvent::HostResumed { slept });
    // Pooled resolver connections may have died during sleep, and cached
    // answers aged without the monotonic clock noticing.
    inner.net.reset_dns();
    if let Ok(machine) = inner.ready_machine()
        && let Some(client) = machine.client()
        && let Err(error) = prepare::push_clock(&client).await
    {
        inner.warn(format!(
            "cannot set the Linux clock after sleep: {}",
            chain(&error)
        ));
    }
    match inner.net.probe().await {
        Ok(round_trip) => tracing::info!(
            instance = %inner.spec.id,
            round_trip_ms = u64::try_from(round_trip.as_millis()).unwrap_or(u64::MAX),
            "proxy reachable after wake"
        ),
        Err(error) => {
            tracing::info!(instance = %inner.spec.id, %error, "proxy not reachable after wake")
        }
    }
}
