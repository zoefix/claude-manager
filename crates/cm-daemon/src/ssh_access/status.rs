//! What `ssh.list` says about each account: whether SSH access is on, and whether typing the
//! command would connect.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use cm_instance::recorded_ssh_identity;
use cm_model::{Instance, InstanceId};
use cm_platform::SshConfigFiles;
use cm_proto::{ApiError, InstanceState, SshAccess, SshAccessState};

use super::errors::{alias_conflict, client_missing, config_error, incomplete};
use super::{LocalSsh, client};
use crate::daemon::Daemon;
use crate::errors::api;

/// What stands between the settings on this computer and a working `ssh <name>`.
#[derive(Default)]
struct HostSide {
    /// Something that keeps every account from connecting.
    shared: Option<ApiError>,
    /// Names the user's own settings use as well.
    conflicts: Vec<String>,
    /// Aliases whose private key is gone from the managed folder.
    without_key: Vec<String>,
}

/// Every account, in the order `instance.list` gives them.
pub(super) async fn all(daemon: &Daemon) -> Result<Vec<SshAccess>, ApiError> {
    let (instances, enabled) = daemon
        .store
        .call(|store| Ok((store.list_instances()?, store.list_ssh_access()?)))
        .await?;
    let enabled: HashSet<InstanceId> = enabled.into_iter().map(|record| record.instance).collect();
    let ssh = &daemon.ssh;
    let users = users(daemon, &instances).await?;
    let (names, aliases): (Vec<String>, Vec<String>) = instances
        .iter()
        .filter(|instance| enabled.contains(&instance.id))
        .map(|instance| (ssh.name(instance), ssh.alias(instance)))
        .unzip();
    // Without an account that has it, the user's settings are none of our business.
    let host = if aliases.is_empty() {
        HostSide::default()
    } else {
        inspect(ssh, names, aliases).await?
    };
    Ok(instances
        .iter()
        .map(|instance| {
            let name = ssh.name(instance);
            let is_enabled = enabled.contains(&instance.id);
            let (state, problem) = if is_enabled {
                state(daemon, instance, &name, &host)
            } else {
                (SshAccessState::Disabled, None)
            };
            SshAccess {
                instance_id: instance.id,
                command: format!("ssh {name}"),
                alias: name,
                user: users.get(&instance.id).cloned().unwrap_or_default(),
                enabled: is_enabled,
                state,
                problem,
            }
        })
        .collect())
}

pub(super) async fn one(daemon: &Daemon, instance: InstanceId) -> Result<SshAccess, ApiError> {
    all(daemon)
        .await?
        .into_iter()
        .find(|access| access.instance_id == instance)
        .ok_or_else(|| ApiError::not_found("account", instance))
}

/// The state of an account that has SSH access.
fn state(
    daemon: &Daemon,
    instance: &Instance,
    name: &str,
    host: &HostSide,
) -> (SshAccessState, Option<ApiError>) {
    let ssh = &daemon.ssh;
    let alias = ssh.alias(instance);
    let written = ssh.section_problem(instance.id);
    let host_problem = host
        .shared
        .clone()
        .or_else(|| {
            host.conflicts
                .iter()
                .any(|taken| taken == name)
                .then(|| alias_conflict(name))
        })
        .or(written)
        .or_else(|| {
            host.without_key
                .contains(&alias)
                .then(|| incomplete("the account's key is missing"))
        });
    if let Some(problem) = host_problem {
        return (SshAccessState::Error, Some(problem));
    }
    let is_running = daemon.instances.get(instance.id).is_some_and(|handle| {
        handle.with_status(|status| matches!(status.state, InstanceState::Running))
    });
    if !is_running {
        return (SshAccessState::Stopped, None);
    }
    match ssh.guests.problem(instance.id) {
        Some(problem) => (SshAccessState::Error, Some(problem)),
        None => (SshAccessState::Ready, None),
    }
}

/// The Linux user of each account whose Linux exists.
async fn users(
    daemon: &Daemon,
    instances: &[Instance],
) -> Result<HashMap<InstanceId, String>, ApiError> {
    let directories: Vec<(InstanceId, PathBuf)> = instances
        .iter()
        .map(|instance| (instance.id, daemon.paths.instance_dir(instance.id)))
        .collect();
    tokio::task::spawn_blocking(move || {
        directories
            .into_iter()
            .filter_map(|(id, directory)| {
                let identity = recorded_ssh_identity(&directory).ok().flatten()?;
                Some((id, identity.user))
            })
            .collect()
    })
    .await
    .map_err(api)
}

/// Looks at what this computer's `ssh` would read for `names`, whose keys go by `aliases`.
async fn inspect(
    ssh: &LocalSsh,
    names: Vec<String>,
    aliases: Vec<String>,
) -> Result<HostSide, ApiError> {
    if client::locate(ssh.client_replacement()).is_none() {
        return Ok(HostSide {
            shared: Some(client_missing()),
            ..HostSide::default()
        });
    }
    let files = ssh.files().clone();
    let home = ssh.home().to_owned();
    tokio::task::spawn_blocking(move || {
        let shared = |error| HostSide {
            shared: Some(config_error(&error, &home)),
            ..HostSide::default()
        };
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let conflicts = match files.conflicting_aliases(&names) {
            Ok(conflicts) => conflicts,
            Err(error) => return shared(error),
        };
        match files.is_included() {
            Ok(true) => {}
            Ok(false) => {
                return HostSide {
                    shared: Some(incomplete("the user's settings do not include them")),
                    ..HostSide::default()
                };
            }
            Err(error) => return shared(error),
        }
        HostSide {
            shared: None,
            conflicts,
            without_key: without_key(&files, aliases),
        }
    })
    .await
    .map_err(api)
}

fn without_key(files: &SshConfigFiles, aliases: Vec<String>) -> Vec<String> {
    aliases
        .into_iter()
        .filter(|alias| !matches!(files.stored_private_key(alias), Ok(Some(_))))
        .collect()
}
