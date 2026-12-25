//! The managed folder in the user's SSH settings: which accounts it holds, with which keys,
//! and writing it whole.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use cm_instance::recorded_ssh_identity;
use cm_model::{Instance, InstanceId, Profile, Provider};
use cm_platform::{SshConfigFiles, SshHost, ssh_alias, ssh_name};
use cm_proto::ApiError;

use super::errors::{config_error, not_running};
use super::keys::{self, KeyPair};
use crate::daemon::Daemon;
use crate::errors::api;
use crate::runtime::real::mapping;

/// What the managed folder should hold.
#[derive(Debug, Default, Clone)]
pub(super) struct Plan {
    pub(super) hosts: Vec<SshHost>,
    /// Accounts with SSH access that cannot have a section now, and why.
    pub(super) skipped: HashMap<InstanceId, ApiError>,
}

impl Plan {
    pub(super) fn host(&self, instance: InstanceId) -> Option<&SshHost> {
        self.hosts.iter().find(|host| host.instance == instance)
    }
}

/// What every section is made from.
#[derive(Clone)]
struct Sources {
    files: SshConfigFiles,
    profile: Profile,
    program: PathBuf,
    instances: PathBuf,
}

/// The sections of `accounts`, each with the key the folder already holds for it or, without
/// one, a new key. Nothing is written.
pub(super) async fn plan(daemon: &Daemon, accounts: Vec<Instance>) -> Result<Plan, ApiError> {
    if accounts.is_empty() {
        return Ok(Plan::default());
    }
    let sources = Sources {
        files: daemon.ssh.files().clone(),
        profile: daemon.profile(),
        program: daemon.ssh.program()?,
        instances: daemon.paths.instances_dir(),
    };
    tokio::task::spawn_blocking(move || {
        let mut plan = Plan::default();
        for account in &accounts {
            match host(&sources, account) {
                Ok(host) => plan.hosts.push(host),
                Err(problem) => {
                    tracing::warn!(instance = %account.id, code = %problem.code, "an account with SSH access gets no section");
                    plan.skipped.insert(account.id, problem);
                }
            }
        }
        plan
    })
    .await
    .map_err(api)
}

/// One account's section. Blocks.
fn host(sources: &Sources, account: &Instance) -> Result<SshHost, ApiError> {
    let command = account.command();
    let directory = sources.instances.join(account.id.to_string());
    let identity = recorded_ssh_identity(&directory)
        .map_err(|error| mapping::instance_error(error, &command))?
        // Linux is created by the account's first start.
        .ok_or_else(|| not_running(&command))?;
    let alias = ssh_alias(sources.profile, account.slot);
    let KeyPair { private, public } = match stored_keys(&sources.files, &alias) {
        Some(keys) => keys,
        None => keys::generate()?,
    };
    Ok(SshHost {
        alias,
        names: names(sources, account),
        user: identity.user,
        instance: account.id,
        program: sources.program.clone(),
        private_key: private,
        public_key: public,
        host_key: identity.host_key,
    })
}

/// The name the account is shown by, then its other one, so that what people wrote still works
/// after Claude or Codex came or went. The other one is left to the user's own settings when they
/// name a host like it.
fn names(sources: &Sources, account: &Instance) -> Vec<String> {
    let shown = account.default_provider();
    let name = |provider| ssh_name(sources.profile, account.slot, provider);
    let is_free = |name: &String| {
        let taken = sources.files.conflicting_aliases(&[name.as_str()]);
        taken.is_ok_and(|taken| taken.is_empty())
    };
    let others = Provider::ALL.into_iter().filter(|other| *other != shown);
    std::iter::once(name(shown))
        .chain(others.map(name).filter(is_free))
        .collect()
}

fn stored_keys(files: &SshConfigFiles, alias: &str) -> Option<KeyPair> {
    match files.stored_private_key(alias) {
        Ok(stored) => stored.and_then(keys::parse),
        Err(error) => {
            tracing::debug!(%alias, error = %crate::errors::Chain(&error), "could not read a stored SSH key");
            None
        }
    }
}

/// Makes the managed folder hold exactly `plan` and remembers what was written. Returns the
/// accounts whose key is not the one written before, which Linux has yet to hear of.
pub(super) async fn write(daemon: &Daemon, plan: &Plan) -> Result<Vec<InstanceId>, ApiError> {
    let ssh = &daemon.ssh;
    let files = ssh.files().clone();
    let hosts = plan.hosts.clone();
    match blocking(move || files.write_hosts(&hosts), ssh.home()).await {
        Ok(()) => Ok(ssh.wrote(plan)),
        Err(error) => {
            ssh.write_failed(&error);
            Err(error)
        }
    }
}

/// Takes Claude Manager's block out of the user's settings file and deletes the managed
/// folder with its keys.
pub(super) async fn remove(daemon: &Daemon) -> Result<(), ApiError> {
    let ssh = &daemon.ssh;
    let files = ssh.files().clone();
    let removed = blocking(move || files.remove(), ssh.home()).await;
    // The keys go even when the block could not be taken out.
    ssh.wrote(&Plan::default());
    removed
}

/// Puts the block into the user's settings file; whether that changed the file.
pub(super) async fn include(daemon: &Daemon) -> Result<bool, ApiError> {
    let files = daemon.ssh.files().clone();
    blocking(move || files.add_include(), daemon.ssh.home()).await
}

pub(super) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, cm_platform::SshConfigError> + Send + 'static,
    home: &Path,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(api)?
        .map_err(|error| config_error(&error, home))
}
