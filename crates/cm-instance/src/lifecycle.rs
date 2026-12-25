//! Starting and stopping: who may change whether a VM exists, and when.
//!
//! - `state` is the single source of truth and changes atomically.
//! - The `lifecycle` lock is held by whoever creates or destroys a VM: the
//!   boot task (for its whole run), a stop, and crash cleanup.
//! - A stop first marks `Stopping` and cancels the boot in flight (under the
//!   `boot` lock, so no new boot can slip in), then takes the lifecycle lock.
//! - Boots and stops run in their own tasks: a caller that gives up waiting
//!   never leaves the account half-started or half-stopped.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use tokio_util::sync::CancellationToken;

use crate::boot;
use crate::error::{InstanceError, Result};
use crate::idle;
use crate::kept_stopped;
use crate::machine::VmRun;
use crate::runtime::Inner;
use crate::spec::StopMode;
use crate::state::{Failure, FailureKind, InstanceState, StopCause};

pub(crate) async fn ensure_ready(inner: &Arc<Inner>) -> Result<()> {
    let mut state = inner.state.subscribe();
    // Once we have seen a boot, its failure is ours to report rather than retry.
    let mut is_waiting_for_boot = false;
    loop {
        let current = state.borrow_and_update().clone();
        match current {
            InstanceState::Ready { .. } => return Ok(()),
            InstanceState::Creating => return Err(InstanceError::Busy("Linux is being created")),
            InstanceState::Failed(failure) if is_waiting_for_boot => {
                return Err(InstanceError::StartFailed(failure));
            }
            InstanceState::Stopped(_) if is_waiting_for_boot => {
                return Err(InstanceError::StoppedWhileStarting);
            }
            InstanceState::Stopped(_) | InstanceState::Failed(_) => {
                if !boot::is_created(inner).await? {
                    return Err(InstanceError::NotCreated);
                }
                // Without a proxy nothing would leave the gateway; Linux does not start then.
                if inner.settings.lock().proxy.is_none() {
                    return Err(InstanceError::NoProxy);
                }
                begin_boot(inner)?;
                is_waiting_for_boot = true;
                continue;
            }
            InstanceState::Starting | InstanceState::Booting(_) => is_waiting_for_boot = true,
            // Wait for the stop to finish, then start (unless it ends our boot).
            InstanceState::Stopping => {}
        }
        tokio::select! {
            () = inner.shutdown.cancelled() => return Err(InstanceError::ShutDown),
            changed = state.changed() => changed.map_err(|_| InstanceError::ShutDown)?,
        }
    }
}

/// Starts a boot unless one is running or the VM is up. Fails while Linux is kept stopped.
fn begin_boot(inner: &Arc<Inner>) -> Result<()> {
    let mut boot = inner.boot.lock();
    let mut is_kept = false;
    let is_started = inner.state.send_if_modified(|state| {
        is_kept = inner.is_kept_stopped.load(Ordering::Acquire);
        let is_startable = state.is_startable() && !is_kept;
        if is_startable {
            // This boot has yet to take what only a boot takes of the settings.
            crate::claude_code::forget(inner);
            *inner.machine_taken.lock() = None;
            *state = InstanceState::Starting;
        }
        is_startable
    });
    if is_kept {
        return Err(kept_stopped::refusal());
    }
    if !is_started {
        return Ok(());
    }
    tracing::info!(instance = %inner.spec.id, "starting Linux");
    let token = inner.shutdown.child_token();
    *boot = Some(token.clone());
    tokio::spawn(boot::run(Arc::clone(inner), token));
    Ok(())
}

pub(crate) async fn stop(inner: &Arc<Inner>, mode: StopMode, cause: StopCause) -> Result<()> {
    let task_inner = Arc::clone(inner);
    tokio::spawn(async move { stop_now(&task_inner, mode, cause).await })
        .await
        .map_err(InstanceError::join("stopping Linux"))?
}

async fn stop_now(inner: &Arc<Inner>, mode: StopMode, cause: StopCause) -> Result<()> {
    {
        let mut boot = inner.boot.lock();
        let mut is_busy = false;
        let is_stopping = inner.state.send_if_modified(|state| {
            is_busy = matches!(state, InstanceState::Creating);
            let should_stop = match cause {
                // Only a VM that is still idle at this very moment.
                StopCause::Idle => idle::is_idle(state, &inner.activity.current()),
                _ => state.is_active(),
            };
            if should_stop {
                *state = InstanceState::Stopping;
            }
            should_stop
        });
        if is_busy {
            return Err(InstanceError::Busy("Linux is being created"));
        }
        if cause == StopCause::Idle && !is_stopping {
            return Ok(());
        }
        if is_stopping {
            tracing::info!(instance = %inner.spec.id, ?mode, ?cause, "stopping Linux");
        }
        if let Some(token) = boot.take() {
            token.cancel();
        }
        // A forced stop cuts short a graceful one that is already running.
        if mode == StopMode::Force
            && let Some(graceful) = inner.escalate.lock().as_ref()
        {
            graceful.cancel();
        }
    }
    let _lifecycle = inner.lifecycle.lock().await;
    let machine = inner.machine.lock().take();
    if let Some(machine) = machine {
        let escalate = inner.shutdown.child_token();
        *inner.escalate.lock() = Some(escalate.clone());
        machine.shut_down(mode, &escalate).await;
        *inner.escalate.lock() = None;
    }
    let is_settled = inner.state.send_if_modified(|state| {
        let should_settle = matches!(state, InstanceState::Stopping | InstanceState::Failed(_));
        if should_settle {
            *state = InstanceState::Stopped(cause);
        }
        should_settle
    });
    if is_settled {
        tracing::info!(instance = %inner.spec.id, ?cause, "Linux stopped");
    }
    Ok(())
}

/// The VM went away on its own: clean up unless a stop or a failing boot already does.
pub(crate) async fn on_vm_ended(inner: &Arc<Inner>, generation: u64, ended: VmRun) {
    let next = match ended {
        VmRun::GuestStopped => InstanceState::Stopped(StopCause::GuestPoweredOff),
        VmRun::Crashed(reason) => InstanceState::Failed(Failure::new(FailureKind::Crashed, reason)),
        VmRun::Alive => return,
    };
    let _lifecycle = tokio::select! {
        () = inner.shutdown.cancelled() => return,
        guard = inner.lifecycle.lock() => guard,
    };
    let machine = {
        let mut slot = inner.machine.lock();
        match slot.as_ref() {
            Some(machine) if machine.generation == generation => slot.take(),
            _ => None,
        }
    };
    let Some(machine) = machine else {
        return;
    };
    // Nobody may treat the VM as ready while its remains are cleaned up.
    inner.state.send_if_modified(|state| {
        let is_active = state.is_active();
        if is_active {
            *state = InstanceState::Stopping;
        }
        is_active
    });
    machine
        .shut_down(StopMode::Force, &CancellationToken::new())
        .await;
    inner.set_state(next);
}
