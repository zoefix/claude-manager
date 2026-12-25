//! Bringing an account's Linux up, reporting the daemon's boot phases:
//!
//! | Phase | Work |
//! |---|---|
//! | `waitingForDownload` | the Linux base image is missing: install it (first start only) |
//! | `checkingProxy` | load the proxy and its credentials, try one connection through it |
//! | `preparingDisk` | keys, a clone of the base image, the first-boot seed (first start only) |
//! | `startingLinux`, `waitingForLinux`, `firstTimeSetup`, `connectingFolders` | cm-instance's boot |
//!
//! The actor reports `ready` once Linux runs; Claude Code may still be installing then
//! (`InstanceStatus.setup`).

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use cm_instance::{InstanceError, ProxyKind};
use cm_model::Instance;
use cm_proto::{ApiError, BootPhase, ErrorCode};
use tokio_util::sync::CancellationToken;

use super::{RealAccount, mapping};
use crate::errors::proxy_not_set;
use crate::proxy_check;
use crate::runtime::ProgressFn;

/// How long the proxy may take to answer one connection before starting anyway; a proxy
/// that is merely slow should not keep Linux from starting.
const PROXY_PROBE_LIMIT: Duration = Duration::from_secs(8);

pub(super) async fn run(
    account: &Arc<RealAccount>,
    instance: &Instance,
    progress: &ProgressFn,
    cancel: &CancellationToken,
) -> Result<(), ApiError> {
    let command = instance.command();
    // Before anything else, even the base image download: nothing starts without a proxy.
    if instance.proxy_id.is_none() {
        return Err(proxy_not_set(&command));
    }
    until_cancelled(cancel, account.find_disk()).await??;
    let is_created = account
        .runtime
        .is_created()
        .await
        .map_err(|error| mapping::instance_error(error, &command))?;
    let components = &account.services.components;
    if !is_created && !components.has_linux() {
        progress(BootPhase::WaitingForDownload, None);
        let report = |percent| progress(BootPhase::WaitingForDownload, percent);
        components.ensure_linux(&report, cancel).await?;
    }

    progress(BootPhase::CheckingProxy, None);
    check_proxy(account, instance, cancel).await?;

    if !is_created {
        progress(BootPhase::PreparingDisk, None);
        until_cancelled(cancel, account.runtime.create())
            .await?
            .map_err(|error| account.boot_error(error, instance))?;
    }

    until_cancelled(cancel, account.note_starting()).await??;
    let mut states = account.runtime.state();
    let ready = account.runtime.ensure_ready();
    tokio::pin!(ready);
    let mut reported = None;
    loop {
        // `ready` comes from the actor.
        let phase = mapping::boot_phase(&states.borrow_and_update())
            .filter(|phase| *phase != BootPhase::Ready);
        if let Some(phase) = phase.filter(|phase| reported != Some(*phase)) {
            reported = Some(phase);
            progress(phase, None);
        }
        tokio::select! {
            result = &mut ready => {
                result.map_err(|error| match error {
                    // The proxy went away while the start was under way.
                    InstanceError::NoProxy => proxy_not_set(&command),
                    other => account.boot_error(other, instance),
                })?;
                return Ok(());
            }
            changed = states.changed() => if changed.is_err() {
                return Err(cancelled());
            },
            () = cancel.cancelled() => return Err(cancelled()),
        }
    }
}

impl RealAccount {
    /// Points the runtime at the folder the account's disk is in by now, which has to be there:
    /// nothing may be downloaded or made in place of a disk that is only away.
    pub(crate) async fn find_disk(&self) -> Result<(), ApiError> {
        let id = self.id;
        let instance = self
            .services
            .store
            .call(move |store| store.instance(id))
            .await?
            .ok_or_else(|| ApiError::not_found("account", id))?;
        let locations = &self.services.disk_locations;
        self.runtime
            .set_disk_location(locations.of(&instance))
            .await
            .map_err(|error| mapping::instance_error(error, &self.command()))?;
        locations.find(&instance).await
    }

    /// Why the start failed. A disk that went away since [`Self::find_disk`] is looked for from
    /// now on.
    fn boot_error(&self, error: InstanceError, instance: &Instance) -> ApiError {
        if matches!(error, InstanceError::DiskLocationMissing { .. }) {
            let locations = Arc::clone(&self.services.disk_locations);
            let instance = instance.clone();
            tokio::spawn(async move { locations.find(&instance).await });
        }
        mapping::instance_error(error, &self.command())
    }

    pub(crate) async fn keep_stopped(&self) -> Result<cm_instance::KeptStopped, ApiError> {
        self.runtime
            .keep_stopped()
            .await
            .map_err(|error| mapping::instance_error(error, &self.command()))
    }

    async fn note_starting(&self) -> Result<(), ApiError> {
        let services = &self.services;
        crate::disk_move::note_starting(&services.store, &services.disk_locations, self.id).await
    }

    pub(crate) async fn note_started(&self) -> Result<(), ApiError> {
        crate::disk_move::note_started(&self.services.store, self.id).await
    }

    /// The same for an opening, which starts Linux by itself when it was stopped meanwhile.
    /// `before` is [`cm_instance::InstanceRuntime::tcp_generation`] as the opening began.
    pub(super) async fn note_own_start(&self, before: Option<u64>) -> Result<(), ApiError> {
        if self.runtime.tcp_generation() == before {
            return Ok(());
        }
        self.note_started().await
    }
}

/// Loads the proxy into the runtime and tries one connection through it, so a proxy that is
/// down or refuses the credentials fails the start with a clear reason. A refusal of the probe's
/// destination still shows the proxy works; through the proxy engine it cannot be told from
/// the server being down, so there every failure fails the start.
async fn check_proxy(
    account: &RealAccount,
    instance: &Instance,
    cancel: &CancellationToken,
) -> Result<(), ApiError> {
    let (proxy, kind) = account.load_proxy(instance).await?;
    let net = account.runtime.net();
    let probe = tokio::time::timeout(PROXY_PROBE_LIMIT, net.probe());
    match until_cancelled(cancel, probe).await? {
        Ok(Ok(round_trip)) => {
            tracing::info!(
                instance = %instance.id,
                round_trip_ms = u64::try_from(round_trip.as_millis()).unwrap_or(u64::MAX),
                "the proxy answers"
            );
            Ok(())
        }
        Ok(Err(error)) if kind == ProxyKind::Relay => Err(proxy_check::relay_connect_error(
            &error,
            proxy.name.as_str(),
        )),
        Err(_) if kind == ProxyKind::Relay => Err(proxy_check::relay_timeout(proxy.name.as_str())),
        Ok(Err(error)) if error.is_auth_failure() || error.is_proxy_fault() => {
            Err(proxy_check::connect_error(&error, proxy.name.as_str()))
        }
        Ok(Err(error)) => {
            tracing::info!(instance = %instance.id, %error, "the proxy answers but refused the probe's destination");
            Ok(())
        }
        Err(_) => {
            tracing::info!(instance = %instance.id, "the proxy did not answer the probe in time; starting anyway");
            Ok(())
        }
    }
}

/// Whether anything comes back through the account's proxy, by the question that every start
/// asks through it.
pub(super) async fn is_proxy_up(account: &RealAccount, instance: &Instance) -> bool {
    account.load_proxy(instance).await.is_ok() && account.runtime.net().probe().await.is_ok()
}

async fn until_cancelled<T>(
    cancel: &CancellationToken,
    work: impl Future<Output = T>,
) -> Result<T, ApiError> {
    tokio::select! {
        output = work => Ok(output),
        () = cancel.cancelled() => Err(cancelled()),
    }
}

fn cancelled() -> ApiError {
    ApiError::new(ErrorCode::Cancelled, "the start was cancelled")
}
