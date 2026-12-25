//! SSH access from this computer: `ssh claude1` reaches an account's Linux, for the accounts
//! it is turned on for.
//!
//! The store says which accounts have it. For those, the managed folder in the user's SSH
//! settings (`cm_platform::SshConfigFiles`) holds a section whose `ProxyCommand` runs
//! `cm ssh-proxy`, the host key, and a key pair of the account's own; the private key exists
//! nowhere else. Linux accepts the public key on a marked line of its user's
//! `authorized_keys`, brought in line whenever access changes and each time Linux comes up.
//! The bytes travel over `ssh.connect` (`streams::ssh`), which asks the store every time.

mod client;
mod connections;
mod errors;
mod guest;
mod handlers;
mod hosts;
mod keys;
mod status;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cm_model::{Instance, InstanceId, Profile};
use cm_platform::{SshConfigFiles, ssh_alias, ssh_name};
use cm_proto::{ApiError, Event, InstanceState};
use tokio::sync::broadcast::error::RecvError;

use self::connections::Connections;
pub(crate) use self::connections::{Permit, Refusal};
pub(crate) use self::errors::{disabled, not_running};
pub(crate) use self::guest::reconcile_once;
pub(crate) use self::handlers::{disable, enable, list, test};
use self::hosts::Plan;
use crate::daemon::Daemon;

/// What the managed folder was last written with.
#[derive(Default)]
struct Written {
    /// The public key in each account's section, which Linux is told to accept.
    keys: HashMap<InstanceId, String>,
    /// Accounts with SSH access that got no section, and why.
    skipped: HashMap<InstanceId, ApiError>,
    /// Why the folder could not be written the last time.
    failure: Option<ApiError>,
}

pub(crate) struct LocalSsh {
    files: SshConfigFiles,
    profile: Profile,
    home: PathBuf,
    /// The `cm` program connections go through; `None` when it can't be found.
    program: Option<PathBuf>,
    /// The `ssh` program to ask instead of the system's own.
    client: Option<PathBuf>,
    /// The settings files are shared by every request, so changes happen one at a time.
    changes: tokio::sync::Mutex<()>,
    written: Arc<Mutex<Written>>,
    /// Whether any account had SSH access since this daemon started. Until one does, the
    /// user's SSH settings are never looked at.
    is_in_use: AtomicBool,
    guests: Arc<guest::Guests>,
    connections: Arc<Connections>,
}

impl LocalSsh {
    /// `home` holds `~/.ssh`; `program` is the `cm` next to the daemon.
    pub(crate) fn new(
        profile: Profile,
        home: &Path,
        program: Option<&Path>,
        client: Option<&Path>,
    ) -> Self {
        Self {
            files: SshConfigFiles::new(home, profile),
            profile,
            home: home.to_owned(),
            program: program.map(Path::to_owned),
            client: client.map(Path::to_owned),
            changes: tokio::sync::Mutex::default(),
            written: Arc::default(),
            is_in_use: AtomicBool::new(false),
            guests: Arc::default(),
            connections: Arc::default(),
        }
    }

    /// Counts a new `ssh.connect` stream for the account.
    pub(crate) fn admit(&self, instance: InstanceId) -> Result<Permit, Refusal> {
        self.connections.admit(instance)
    }

    /// The name the account is shown by: `ssh` knows it by this one.
    fn name(&self, instance: &Instance) -> String {
        ssh_name(self.profile, instance.slot, instance.default_provider())
    }

    /// What the account's files and host key go by.
    fn alias(&self, instance: &Instance) -> String {
        ssh_alias(self.profile, instance.slot)
    }

    fn files(&self) -> &SshConfigFiles {
        &self.files
    }

    fn home(&self) -> &Path {
        &self.home
    }

    fn client_replacement(&self) -> Option<&Path> {
        self.client.as_deref()
    }

    fn program(&self) -> Result<PathBuf, ApiError> {
        self.program.clone().ok_or_else(|| {
            ApiError::internal("the cm program next to the background service was not found")
        })
    }

    fn mark_in_use(&self) {
        self.is_in_use.store(true, Ordering::Release);
    }

    /// Why the managed folder does not hold a usable section for an account with SSH access.
    fn section_problem(&self, instance: InstanceId) -> Option<ApiError> {
        let written = self.written();
        if let Some(failure) = &written.failure {
            return Some(failure.clone());
        }
        if let Some(problem) = written.skipped.get(&instance) {
            return Some(problem.clone());
        }
        (!written.keys.contains_key(&instance))
            .then(|| errors::incomplete("the account's section was not written"))
    }

    /// Remembers a folder written to hold `plan`; returns the accounts whose key changed.
    fn wrote(&self, plan: &Plan) -> Vec<InstanceId> {
        let keys: HashMap<InstanceId, String> = plan
            .hosts
            .iter()
            .map(|host| (host.instance, host.public_key.clone()))
            .collect();
        let mut written = self.written();
        let rekeyed = keys
            .iter()
            .filter(|(instance, key)| written.keys.get(instance) != Some(key))
            .map(|(instance, _)| *instance)
            .collect();
        *written = Written {
            keys,
            skipped: plan.skipped.clone(),
            failure: None,
        };
        rekeyed
    }

    fn write_failed(&self, error: &ApiError) {
        self.written().failure = Some(error.clone());
    }

    fn written(&self) -> MutexGuard<'_, Written> {
        // Replaced whole, so it is consistent even if a holder panicked.
        self.written.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Runs before the daemon serves anyone: writes the managed folder again, because the `cm`
/// program its sections name moves with every update of the app. The user's own settings
/// file is not touched here, and without an account that has SSH access nothing is.
pub(crate) async fn repair_at_startup(daemon: &Daemon) {
    let ssh = &daemon.ssh;
    let _changing = ssh.changes.lock().await;
    let repaired = match handlers::accounts_with_access(daemon).await {
        Ok(accounts) if accounts.is_empty() => return,
        Ok(accounts) => {
            ssh.mark_in_use();
            match hosts::plan(daemon, accounts).await {
                Ok(plan) => hosts::write(daemon, &plan).await.map(drop),
                Err(error) => Err(error),
            }
        }
        Err(error) => Err(error),
    };
    if let Err(error) = repaired {
        tracing::warn!(code = %error.code, "could not rewrite the SSH settings");
    }
}

/// After accounts were deleted, restored or imported (the store already took their SSH access
/// away), or got or lost Claude: the sections, host keys and private keys on this computer
/// follow.
pub(crate) async fn accounts_changed(daemon: &Daemon) {
    let ssh = &daemon.ssh;
    if !ssh.is_in_use.load(Ordering::Acquire) {
        return;
    }
    let rewritten = {
        let _changing = ssh.changes.lock().await;
        rewrite(daemon).await
    };
    match rewritten {
        Ok(rekeyed) => {
            for instance in rekeyed {
                guest::reconcile(daemon, instance).await;
            }
        }
        Err(error) => {
            tracing::warn!(code = %error.code, "could not update the SSH settings");
        }
    }
}

/// Makes the managed folder hold the accounts the store says have SSH access; without any,
/// the folder and the block in the user's settings file go. Returns the accounts whose key
/// was replaced. The caller holds the lock.
async fn rewrite(daemon: &Daemon) -> Result<Vec<InstanceId>, ApiError> {
    let accounts = handlers::accounts_with_access(daemon).await?;
    if accounts.is_empty() {
        hosts::remove(daemon).await?;
        daemon.ssh.is_in_use.store(false, Ordering::Release);
        return Ok(Vec::new());
    }
    let plan = hosts::plan(daemon, accounts).await?;
    hosts::write(daemon, &plan).await
}

/// Brings the keys in each account's Linux in line once it is up, for accounts with and
/// without SSH access alike.
pub(crate) fn follow(daemon: &Arc<Daemon>) {
    let mut events = daemon.events.subscribe();
    let shutdown = daemon.shutdown.clone();
    let daemon = Arc::downgrade(daemon);
    tokio::spawn(async move {
        let mut running: HashSet<InstanceId> = HashSet::new();
        loop {
            let event = tokio::select! {
                () = shutdown.cancelled() => return,
                event = events.recv() => event,
            };
            let Some(daemon) = daemon.upgrade() else {
                return;
            };
            let came_up: Vec<InstanceId> = match event {
                Ok(Event::InstanceStatus(change)) => {
                    let is_running = matches!(change.status.state, InstanceState::Running);
                    if !is_running {
                        running.remove(&change.instance);
                    }
                    let is_new = is_running && running.insert(change.instance);
                    is_new.then_some(change.instance).into_iter().collect()
                }
                Ok(Event::InstanceRemoved(removed)) => {
                    running.remove(&removed.id);
                    daemon.ssh.guests.forget(removed.id);
                    continue;
                }
                Ok(_) => continue,
                // Starts may have been missed: look at every account.
                Err(RecvError::Lagged(_)) => {
                    let now: HashSet<InstanceId> = daemon
                        .instances
                        .all_with_ids()
                        .into_iter()
                        .filter(|(_, handle)| {
                            handle.with_status(|status| {
                                matches!(status.state, InstanceState::Running)
                            })
                        })
                        .map(|(instance, _)| instance)
                        .collect();
                    let came_up = now.difference(&running).copied().collect();
                    running = now;
                    came_up
                }
                Err(RecvError::Closed) => return,
            };
            for instance in came_up {
                let daemon = Arc::clone(&daemon);
                tokio::spawn(async move { guest::reconcile(&daemon, instance).await });
            }
        }
    });
}
