//! Starting an account: the boot runs in its own task and reports back to the actor.

use std::sync::Arc;

use cm_model::Instance;
use cm_proto::{ApiError, BootPhase, Event, InstanceState, InstanceStatus, Progress};
use tokio_util::sync::CancellationToken;

use super::Actor;
use crate::instance::command::{Command, Reply};
use crate::region::Regions;
use crate::runtime::{Account, Machine, ProgressFn};

/// A boot in progress; `generation` tells its reports apart from those of a cancelled one.
pub(super) struct Boot {
    pub(super) generation: u64,
    pub(super) cancel: CancellationToken,
    pub(super) waiters: Vec<Reply<InstanceStatus>>,
    /// For a start that only tries the disk of an account being moved: hears how it went, and
    /// the account's state does not follow it.
    pub(super) trial: Option<Reply<()>>,
}

impl Actor {
    pub(super) fn begin_boot(&mut self, account: Account, trial: Option<Reply<()>>) {
        let Some(commands) = self.myself.upgrade() else {
            return;
        };
        self.generation += 1;
        let generation = self.generation;
        let cancel = CancellationToken::new();
        if trial.is_none() {
            self.set_state(InstanceState::Starting {
                phase: if self.instance.is_timezone_settled {
                    account.first_phase()
                } else {
                    BootPhase::CheckingProxy
                },
            });
        }
        let progress_commands = commands.clone();
        let progress: ProgressFn = Box::new(move |phase, percent| {
            let _ = progress_commands.send(Command::BootProgress {
                generation,
                phase,
                percent,
            });
        });
        let instance = self.instance.clone();
        let token = cancel.clone();
        let regions = Arc::clone(&self.context.regions);
        tokio::spawn(async move {
            let result = start(&regions, &account, &instance, &progress, &token).await;
            if result.is_ok() {
                progress(BootPhase::Ready, None);
            }
            let _ = commands.send(Command::BootFinished { generation, result });
        });
        self.boot = Some(Boot {
            generation,
            cancel,
            waiters: Vec::new(),
            trial,
        });
    }

    pub(super) fn boot_progress(&mut self, generation: u64, phase: BootPhase, percent: Option<u8>) {
        let is_current = self
            .boot
            .as_ref()
            .is_some_and(|boot| boot.generation == generation && boot.trial.is_none());
        if !is_current {
            return;
        }
        if self.state() != (InstanceState::Starting { phase }) {
            self.set_state(InstanceState::Starting { phase });
        }
        if percent.is_some() {
            self.context
                .events
                .publish(Event::InstanceProgress(Progress {
                    instance: self.instance.id,
                    phase,
                    percent,
                }));
        }
    }

    pub(super) async fn boot_finished(
        &mut self,
        generation: u64,
        result: Result<Machine, ApiError>,
    ) {
        let Some(boot) = self.boot.take_if(|boot| boot.generation == generation) else {
            // A cancelled boot finished after all; make sure nothing keeps running.
            if let (Ok(machine), Some(account)) = (result, self.account.as_ref()) {
                account.discard(machine);
            }
            return;
        };
        if let Some(trial) = boot.trial {
            return self.trial_finished(trial, result).await;
        }
        let outcome = match result {
            Ok(machine) => {
                self.machine = Some(machine);
                // A proxy lost while the boot finished stays visible.
                let lost_proxy = self.lost_proxy.clone();
                // Settings changed while it started, after the boot took them.
                let needs_restart = self.account.as_ref().is_some_and(Account::needs_restart);
                self.status.send_modify(|status| {
                    status.last_error = lost_proxy;
                    status.pending_restart = needs_restart;
                });
                self.set_state(InstanceState::Running);
                self.adopt_runtime_now();
                // Linux may have gone away again before the boot's report arrived.
                match self.state() {
                    InstanceState::Failed { error } => Err(error),
                    _ => {
                        self.reschedule_idle();
                        Ok(self.snapshot())
                    }
                }
            }
            Err(error) => {
                tracing::warn!(instance = %self.instance.id, code = %error.code, "an account failed to start");
                self.status.send_modify(|status| {
                    status.last_error = Some(error.clone());
                    status.pending_restart = false;
                    status.setup = None;
                    status.claude_code = None;
                    status.proxy_health = None;
                    status.receiver_plugins.clear();
                });
                self.set_state(InstanceState::Failed {
                    error: error.clone(),
                });
                Err(error)
            }
        };
        for waiter in boot.waiters {
            let _ = waiter.send(outcome.clone());
        }
    }
}

/// Starts the account's Linux, but not before its time zone is settled.
async fn start(
    regions: &Arc<Regions>,
    account: &Account,
    instance: &Instance,
    progress: &ProgressFn,
    cancel: &CancellationToken,
) -> Result<Machine, ApiError> {
    let admitted = regions.admit(instance, progress, cancel).await?;
    let instance = admitted.account.clone();
    let timezone = regions.beside(admitted);
    let machine = account.boot(&instance, progress, cancel).await?;
    // Before anyone can use it: a disk its last move left behind is out of date from now on.
    if let Err(error) = account.note_started().await {
        account.stop(Some(machine), cancel).await;
        return Err(error);
    }
    // A stop finds Linux up already and need not wait for this.
    match cancel.run_until_cancelled(timezone.finish(account)).await {
        Some(Err(error)) => {
            // Before anything opened in it.
            account.stop(Some(machine), cancel).await;
            Err(error)
        }
        Some(Ok(())) | None => Ok(machine),
    }
}
