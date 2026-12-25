//! Accounts as real Linux VMs: one cm-instance runtime per account, sharing a hypervisor,
//! the base image cache, and the sleep detector.

mod attachment_access;
mod attachments;
mod boot;
mod build_guard;
mod claude;
mod codex;
mod desktop;
pub(crate) mod desktop_features;
mod environment;
mod follow;
mod helpers;
mod instructions;
mod local_ssh;
pub(crate) mod mapping;
mod mcp;
mod meters;
mod monitor;
mod open_conversations;
#[cfg(target_os = "macos")]
mod packages;
mod plugins;
mod ports;
mod session;
mod setup;
mod sharing;
mod upstream;
#[cfg(windows)]
mod windows;
#[cfg(any(windows, test))]
mod windows_assets;

use std::sync::{Arc, Mutex, PoisonError};

use cm_instance::{
    DataPaths, Deps, DesktopAssets, HostAccount, HostClockWatch, InstanceRuntime, OfflinePackages,
    SignedInAccount, StopMode,
};
use cm_model::{Instance, InstanceId, SessionId};
#[cfg(target_os = "macos")]
use cm_platform::is_hypervisor_supported;
use cm_proto::{ApiError, BootPhase, ErrorCode, ProxyHealth};
use cm_vm::Hypervisor;
use tokio_util::sync::CancellationToken;

pub(crate) use self::follow::RuntimeUpdate;
use self::helpers::HelperRecords;
pub(crate) use self::sharing::{SharingHandle, SharingTarget, TargetFolder};
use self::upstream::Upstream;
use super::{CommandName, NoRuntime, ProgressFn, ReportFn, Services, SessionIo, SessionRequest};
use crate::errors::Chain;

/// Wide enough that Claude Code breaks no line of its own.
const SIGN_IN_COLUMNS: u32 = 400;

pub(crate) struct RealRuntime {
    services: Services,
    hypervisor: Arc<dyn Hypervisor>,
    data: DataPaths,
    host: HostAccount,
    /// One sleep detector for every account.
    clock: HostClockWatch,
    helpers: Option<Arc<HelperRecords>>,
    /// The Debian packages that ship with the app; without them setup downloads from Debian.
    packages: Option<OfflinePackages>,
    /// The display program Claude Desktop's windows come through; without it there is none.
    desktop: Option<DesktopAssets>,
}

impl RealRuntime {
    /// QEMU on Hypervisor.framework through the `cm-vmhelper` next to the daemon, or why (also
    /// logged) this Mac cannot run it.
    #[cfg(target_os = "macos")]
    pub(crate) fn with_virtualization(services: Services) -> Result<Self, NoRuntime> {
        match is_hypervisor_supported() {
            Ok(true) => {}
            Ok(false) => {
                tracing::error!("this Mac does not support virtualization");
                return Err(NoRuntime::Hypervisor);
            }
            Err(error) => {
                tracing::error!(error = %Chain(&error), "cannot tell whether virtualization works");
                return Err(NoRuntime::Hypervisor);
            }
        }
        let Some(helper) = crate::doctor::find_helper() else {
            tracing::error!("the VM helper cm-vmhelper was not found");
            return Err(NoRuntime::Failed);
        };
        let hypervisor = match cm_vm::qemu::QemuHypervisor::with_helper(&helper) {
            Ok(hypervisor) => Arc::new(hypervisor),
            Err(error) => {
                tracing::error!(error = %Chain(&error), "the VM programs are incomplete");
                return Err(NoRuntime::Failed);
            }
        };
        let helpers = HelperRecords::new(services.children.clone(), &helper);
        let packages = packages::bundled();
        let desktop = desktop::bundled(&helper);
        Self::build(
            hypervisor,
            Some(Arc::new(helpers)),
            packages,
            desktop,
            services,
        )
    }

    /// Linux only builds and tests Claude Manager.
    #[cfg(target_os = "linux")]
    pub(crate) fn with_virtualization(_services: Services) -> Result<Self, NoRuntime> {
        tracing::error!("Claude Manager does not support running accounts on Linux");
        Err(NoRuntime::Hypervisor)
    }

    /// QEMU on Windows Hypervisor Platform, from the signed runtime release, or why (also
    /// logged) this PC cannot run it.
    #[cfg(windows)]
    pub(crate) fn with_virtualization(services: Services) -> Result<Self, NoRuntime> {
        let status = cm_platform::hypervisor_status();
        if !status.is_ready() {
            match &status {
                cm_platform::HypervisorStatus::Unknown(error) => tracing::error!(
                    error = %Chain(error),
                    "cannot tell whether Windows Hypervisor Platform works"
                ),
                _ => tracing::error!(
                    reason = status.reason(),
                    "Windows Hypervisor Platform is unavailable"
                ),
            }
            return Err(NoRuntime::Hypervisor);
        }
        match windows::hypervisor() {
            Ok(windows::Signed {
                hypervisor,
                packages,
                desktop,
            }) => Self::build(hypervisor, None, packages, desktop, services),
            Err(error) => {
                let detail = Chain(&error).to_string();
                tracing::error!(
                    error = %detail,
                    "the signed Windows runtime failed verification"
                );
                Err(NoRuntime::Verification(detail))
            }
        }
    }

    /// Any hypervisor; tests use cm-instance's fake one.
    pub(crate) fn with_hypervisor(
        hypervisor: Arc<dyn Hypervisor>,
        services: Services,
    ) -> Result<Self, NoRuntime> {
        Self::build(hypervisor, None, None, None, services)
    }

    fn build(
        hypervisor: Arc<dyn Hypervisor>,
        helpers: Option<Arc<HelperRecords>>,
        packages: Option<OfflinePackages>,
        desktop: Option<DesktopAssets>,
        services: Services,
    ) -> Result<Self, NoRuntime> {
        let host = match HostAccount::current() {
            Ok(host) => host,
            Err(error) => {
                tracing::error!(error = %Chain(&error), "cannot look up this computer's user account");
                return Err(NoRuntime::Failed);
            }
        };
        let data = DataPaths {
            instances: services.paths.instances_dir(),
            conversations: services.paths.conversations_dir(),
            mac_conversations: services.home.join(".claude").join("projects"),
        };
        Ok(Self {
            services,
            hypervisor,
            data,
            host,
            clock: HostClockWatch::start(),
            helpers,
            packages,
            desktop,
        })
    }

    /// The runtime of one account. It reports what Linux does on its own through `report`.
    pub(crate) fn account(&self, instance: &Instance, report: ReportFn) -> Arc<RealAccount> {
        let deps = Deps {
            hypervisor: Arc::clone(&self.hypervisor),
            images: self.services.components.images(),
            paths: self.data.clone(),
            account: self.host.clone(),
            clock: Some(self.clock.clone()),
            packages: self.packages.clone(),
        };
        let mut spec = mapping::spec(instance, &self.services.protected_paths);
        let disk_locations = &self.services.disk_locations;
        spec.disk_roots = disk_locations.roots();
        spec.disk_location = disk_locations.of(instance);
        // Linux then writes the wiring at every start and installs Google Chrome when missing.
        spec.guest_browser = crate::guest_browser::IS_SUPPORTED;
        let runtime = InstanceRuntime::new(spec, deps);
        let closing = CancellationToken::new();
        let report: Arc<ReportFn> = Arc::new(report);
        let account = Arc::new_cyclic(|account| RealAccount {
            id: instance.id,
            command: CommandName::of(instance),
            sharing: SharingHandle::spawn(account.clone(), closing.clone()),
            runtime,
            services: self.services.clone(),
            upstream: Upstream::new(),
            report: Arc::clone(&report),
            signed_in: Mutex::new(None),
            engines: Mutex::new(None),
            mcp: crate::mcp::AccountBridge::new(instance.id),
            desktop: self.desktop.clone(),
            closing,
        });
        follow::spawn(
            &account.runtime,
            account.command.clone(),
            report,
            self.helpers.clone(),
            account.closing.clone(),
        );
        account.mcp.set_has_claude(instance.has_claude);
        mcp::spawn(&account);
        account.set_idle_minutes(0);
        account
    }
}

pub(crate) struct RealAccount {
    id: InstanceId,
    /// Names the account in errors.
    command: CommandName,
    runtime: InstanceRuntime,
    services: Services,
    /// The proxy the account's gateway forwards through.
    upstream: Upstream,
    sharing: SharingHandle,
    report: Arc<ReportFn>,
    /// Who Linux was last read to be signed in as, with its plan; only monitoring reads the
    /// plan (for listed seats), nothing shows or logs it.
    signed_in: Mutex<Option<SignedInAccount>>,
    /// The account's sign-ins as last read from this boot or the one before.
    engines: Mutex<Option<cm_proto::ClaudeEngines>>,
    /// The account's side of the MCP bridge, kept across hub restarts.
    mcp: Arc<crate::mcp::AccountBridge>,
    /// Claude Desktop's display program, as the app ships it.
    desktop: Option<DesktopAssets>,
    /// Ends the tasks that follow this account.
    closing: CancellationToken,
}

impl Drop for RealAccount {
    fn drop(&mut self) {
        self.closing.cancel();
    }
}

/// The looks of a refresh that follow each other soon, and how far apart later ones are.
const SOON_CHECKS: u32 = 15;
const LATER_SECONDS: u32 = 10;

/// Which of `attempts` looks, two seconds apart, are taken.
fn refresh_attempts(attempts: u32) -> std::ops::RangeInclusive<u32> {
    let later = attempts.saturating_sub(SOON_CHECKS) * 2 / LATER_SECONDS;
    1..=attempts.min(SOON_CHECKS) + later
}

fn is_last(attempt: u32, attempts: u32) -> bool {
    attempt == *refresh_attempts(attempts).end()
}

impl RealAccount {
    pub(crate) fn command(&self) -> String {
        self.command.get()
    }

    pub(crate) async fn export_disk_without_sessions(
        &self,
        workspace: std::path::PathBuf,
        cancel: &CancellationToken,
        progress: Option<cm_instance::ExportProgress>,
        gate: cm_instance::ExportGate<'_>,
    ) -> Result<cm_instance::ExportedDisk, ApiError> {
        match self
            .runtime
            .export_disk_without_sessions(workspace.clone(), cancel, progress, gate)
            .await
        {
            Ok(exported) => Ok(exported),
            Err(error @ cm_instance::InstanceError::DiskLocationMissing { .. })
                if !cancel.is_cancelled() =>
            {
                Err(mapping::instance_error(error, &self.command()))
            }
            Err(error) => {
                let space = tokio::task::spawn_blocking(move || {
                    cm_platform::volume_info(&workspace).map(|volume| volume.available_bytes)
                })
                .await
                .ok()
                .and_then(Result::ok);
                Err(mapping::export_error(&error, cancel.is_cancelled(), space))
            }
        }
    }

    pub(crate) async fn boot(
        self: &Arc<Self>,
        instance: &Instance,
        progress: &ProgressFn,
        cancel: &CancellationToken,
    ) -> Result<super::Machine, ApiError> {
        boot::run(self, instance, progress, cancel).await?;
        Ok(super::Machine::Real)
    }

    /// Stops Linux gracefully, Claude Desktop's sessions first; `force` cuts the graceful
    /// part short.
    pub(crate) async fn stop(&self, force: &CancellationToken) {
        // Forced from the start: a graceful stop begun beside it could still miss being cut
        // short and wait for Claude Desktop and the poweroff.
        let result = if force.is_cancelled() {
            self.runtime.stop(StopMode::Force).await
        } else {
            let graceful = self.runtime.stop(StopMode::Graceful);
            tokio::pin!(graceful);
            tokio::select! {
                result = &mut graceful => result,
                () = force.cancelled() => {
                    let (graceful, forced) = tokio::join!(graceful, self.runtime.stop(StopMode::Force));
                    graceful.and(forced)
                }
            }
        };
        if let Err(error) = result {
            tracing::warn!(instance = %self.id, error = %Chain(&error), "stopping Linux failed");
        }
    }

    /// What a graceful stop needs on top of the usual budget now.
    pub(crate) fn extra_stop_time(&self) -> std::time::Duration {
        self.runtime.extra_stop_time()
    }

    pub(crate) fn open_session(
        self: &Arc<Self>,
        instance: &Instance,
        id: SessionId,
        request: &SessionRequest,
    ) -> Result<SessionIo, ApiError> {
        if !self.runtime.state().borrow().is_ready() {
            return Err(
                ApiError::new(ErrorCode::InstanceNotRunning, "Linux is not running")
                    .with_param("account", self.command()),
            );
        }
        Ok(session::spawn(self, instance, id, request))
    }

    pub(crate) async fn is_proxy_up(&self, instance: &Instance) -> bool {
        boot::is_proxy_up(self, instance).await
    }

    /// Waiting for the base image when there is none; an account whose disk exists already
    /// moves on to the proxy at once.
    pub(crate) fn first_phase(&self) -> BootPhase {
        if self.services.components.has_linux() {
            BootPhase::CheckingProxy
        } else {
            BootPhase::WaitingForDownload
        }
    }

    pub(crate) fn set_idle_minutes(&self, minutes: u32) {
        let limit = (minutes > 0).then(|| self.services.idle_unit * minutes);
        self.runtime.set_idle_limit(limit);
    }

    pub(crate) fn config_changed(&self, instance: &Instance) {
        self.command.follow(instance);
        self.runtime
            .set_resources(mapping::resources(&instance.resources));
        self.runtime.set_hardware(&instance.hardware);
        self.runtime.set_claude_version(instance.claude_version);
    }

    pub(crate) fn needs_restart(&self) -> bool {
        self.runtime.needs_restart()
    }

    /// Applies at once to the account's gateway, whether or not Linux runs.
    pub(crate) fn set_lan_access(&self, enabled: bool) {
        let was_enabled = self.runtime.net().lan_access();
        self.runtime.set_lan_access(enabled);
        if was_enabled != enabled {
            tracing::info!(instance = %self.id, lan_access = enabled, "changed the account's LAN access");
        }
    }

    /// Applies at once to a running Linux; a stopped one reads it at its next start.
    pub(crate) fn set_build_place(&self, place: cm_model::BuildPlace) {
        self.runtime.set_build_place(place);
        tracing::info!(instance = %self.id, %place, "changed where the account builds");
    }

    pub(crate) fn sharing(&self) -> &SharingHandle {
        &self.sharing
    }

    pub(crate) fn hold(&self) -> cm_instance::ActivityGuard {
        self.runtime.hold()
    }

    pub(crate) fn net(&self) -> Arc<cm_instance::NetStack> {
        self.runtime.net()
    }

    /// Reads the signed-in account, trying again every two seconds up to `attempts` times
    /// while Linux says Claude Code is not signed in, or that its sign-in ended (a sign-in
    /// finishes a moment after its redirect). An ended sign-in, and Claude Desktop's where Claude
    /// Code has none, are told at once. Where nothing is stored each look asks Claude Code itself,
    /// so after a while they are fewer. Without Claude nothing is read or told: who was signed in
    /// may still be on the disk.
    pub(crate) fn refresh_signed_in(self: &Arc<Self>, attempts: u32) {
        if !self.runtime.has_claude() {
            return;
        }
        let account = Arc::downgrade(self);
        let report = Arc::clone(&self.report);
        tokio::spawn(async move {
            let mut said = None;
            for attempt in refresh_attempts(attempts) {
                if attempt > 1 {
                    let seconds = if attempt <= SOON_CHECKS {
                        2
                    } else {
                        LATER_SECONDS
                    };
                    tokio::time::sleep(std::time::Duration::from_secs(seconds.into())).await;
                }
                let Some(account) = account.upgrade() else {
                    return;
                };
                if attempt == 1 {
                    let _ = account.read_engines().await;
                }
                match account.runtime.signed_in_account().await {
                    Ok(Some(signed_in)) => {
                        let (is_from_desktop, has_ended) =
                            (signed_in.is_from_desktop, signed_in.has_login_ended);
                        let found = match (is_from_desktop, has_ended) {
                            (true, _) => "Claude Desktop is signed in, Claude Code is not",
                            (false, true) => "Claude Code's sign-in has ended",
                            (false, false) => "Claude Code is signed in",
                        };
                        if said.replace(found) != Some(found) {
                            tracing::info!(instance = %account.id, "{found}");
                            if attempt > 1 {
                                let _ = account.read_engines().await;
                            }
                        }
                        let email = signed_in.email.clone();
                        account.remember_signed_in(Some(signed_in));
                        report(RuntimeUpdate::SignedIn {
                            email: Some(email),
                            is_from_desktop,
                            has_ended,
                        });
                        if !is_from_desktop && !has_ended {
                            return;
                        }
                    }
                    Ok(None) if is_last(attempt, attempts) => {
                        account.remember_signed_in(None);
                        report(RuntimeUpdate::SignedIn {
                            email: None,
                            is_from_desktop: false,
                            has_ended: false,
                        });
                    }
                    Ok(None) => {}
                    Err(error) => {
                        tracing::debug!(instance = %account.id, error = %Chain(&error), "cannot read the signed-in account");
                        return;
                    }
                }
            }
        });
    }

    /// The account's sign-ins now, without one nobody has verified to be Claude Desktop's.
    pub(super) async fn sign_ins(
        &self,
    ) -> Result<cm_instance::SignIns, cm_instance::InstanceError> {
        self.settle_unverified().await;
        let mut sign_ins = self.runtime.sign_ins().await?;
        if let Some(expected) = self.services.unverified.expected(self.id) {
            sign_ins.withhold_own(&expected);
        }
        Ok(sign_ins)
    }

    /// Verifies what an authorization left unverified: another account's sign-in than it was to
    /// be is signed out. What cannot be told stays unverified.
    async fn settle_unverified(&self) {
        use cm_instance::EnginePlace;

        let unverified = &self.services.unverified;
        let Some(expected) = unverified.take_left(self.id) else {
            return;
        };
        let found = match self
            .runtime
            .prepare_engine_place(EnginePlace::Own, None, true)
            .await
        {
            Ok(ready) => ready.signed_in.unwrap_or_default(),
            Err(error) => {
                tracing::warn!(instance = %self.id, error = %Chain(&error), "a sign-in could not be verified yet");
                return;
            }
        };
        let is_expected = found
            .email
            .as_deref()
            .is_some_and(|email| crate::engines::launch::is_same_email(email, &expected));
        if found.is_signed_in && !is_expected {
            tracing::warn!(instance = %self.id, "another account than Claude Desktop's was left signed in; signing it out");
            match self.runtime.sign_out_engine_place(EnginePlace::Own).await {
                Ok(left) if !left.is_signed_in => {}
                Ok(_) => return,
                Err(error) => {
                    tracing::warn!(instance = %self.id, error = %Chain(&error), "it could not be signed out yet");
                    return;
                }
            }
        }
        unverified.verified(self.id).await;
    }

    /// Reads the account's two sign-ins of Claude Code now, and tells whoever shows them.
    pub(crate) async fn read_engines(
        &self,
    ) -> Result<cm_proto::ClaudeEngines, cm_instance::InstanceError> {
        match self.sign_ins().await {
            Ok(sign_ins) => {
                let engines = crate::engines::choice::view(&sign_ins);
                self.saw_engines(engines.clone());
                Ok(engines)
            }
            Err(error) => {
                tracing::debug!(instance = %self.id, error = %Chain(&error), "cannot read the account's sign-ins");
                Err(error)
            }
        }
    }

    pub(super) fn saw_engines(&self, engines: cm_proto::ClaudeEngines) {
        *self.engines.lock().unwrap_or_else(PoisonError::into_inner) = Some(engines.clone());
        (self.report)(RuntimeUpdate::Engines(engines));
    }

    /// Nothing while Claude Code's own sign-in is to be verified.
    pub(super) fn last_engines(&self) -> Option<cm_proto::ClaudeEngines> {
        if self.is_unverified() {
            return None;
        }
        self.engines
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(super) fn is_unverified(&self) -> bool {
        self.services.unverified.expected(self.id).is_some()
    }

    /// Where Claude Code signs in, or is signed in, for `engine`, and for which account, as
    /// Linux says now.
    pub(crate) async fn engine_place(
        &self,
        engine: cm_proto::ClaudeEngine,
    ) -> Result<(cm_instance::EnginePlace, cm_proto::ClaudeEngines), ApiError> {
        let sign_ins = self
            .sign_ins()
            .await
            .map_err(|error| crate::engines::launch::failed(&error))?;
        let engines = sign_ins.engines();
        let view = crate::engines::choice::view(&sign_ins);
        self.saw_engines(view.clone());
        let place = match engine {
            cm_proto::ClaudeEngine::Cli => cm_instance::EnginePlace::Own,
            cm_proto::ClaudeEngine::Desktop => engines.desktop_place,
        };
        Ok((place, view))
    }

    /// Whom Claude Code says it is signed in as in `place`.
    pub(crate) async fn engine_signed_in(
        &self,
        place: cm_instance::EnginePlace,
    ) -> Result<cm_instance::SignedInPlace, ApiError> {
        let ready = self
            .runtime
            .prepare_engine_place(place, None, true)
            .await
            .map_err(|error| crate::engines::launch::failed(&error))?;
        Ok(ready.signed_in.unwrap_or_default())
    }

    /// `claude` signing in, in a terminal nobody sees; the pages it asks for go to
    /// `crate::login` as `session`'s.
    pub(crate) async fn open_sign_in(
        self: &Arc<Self>,
        place: cm_instance::EnginePlace,
        args: Vec<String>,
        session: SessionId,
    ) -> Result<SessionIo, ApiError> {
        let running = self.runtime.tcp_generation();
        let ready = self
            .runtime
            .prepare_engine_place(place, None, false)
            .await
            .map_err(|error| crate::engines::launch::failed(&error))?;
        let opened = self
            .runtime
            .open_home_session(
                args,
                cm_instance::Pty {
                    term: "xterm-256color".to_owned(),
                    cols: SIGN_IN_COLUMNS,
                    rows: 50,
                },
                ready.env,
            )
            .await;
        self.note_own_start(running).await?;
        let handle = opened.map_err(|error| mapping::instance_error(error, &self.command()))?;
        Ok(session::follow_sign_in(self, handle, session))
    }

    /// `claude auth logout` in `place`.
    pub(crate) async fn engine_sign_out(
        &self,
        place: cm_instance::EnginePlace,
    ) -> Result<(), ApiError> {
        self.runtime
            .sign_out_engine_place(place)
            .await
            .map(drop)
            .map_err(|error| crate::engines::launch::failed(&error))
    }

    /// The MCP connections the account's conversations hold open now.
    pub(crate) fn mcp_connections(&self) -> usize {
        self.mcp.open_connections()
    }

    pub(crate) fn mcp_bridge(&self) -> Arc<crate::mcp::AccountBridge> {
        Arc::clone(&self.mcp)
    }

    /// Who Linux was last read to be signed in as, and its plan, even once Linux stopped.
    pub(crate) fn last_signed_in(&self) -> Option<SignedInAccount> {
        self.signed_in
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn remember_signed_in(&self, signed_in: Option<SignedInAccount>) {
        *self
            .signed_in
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = signed_in;
    }

    /// The proxy's health right now, and a stop or failure if Linux is not up any more, for
    /// an account that just started.
    pub(crate) fn current(&self) -> (ProxyHealth, Option<RuntimeUpdate>) {
        let state = self.runtime.state().borrow().clone();
        let health = mapping::proxy_health(*self.runtime.net().health().borrow());
        (health, follow::lifecycle(&state, &self.command()))
    }
}
