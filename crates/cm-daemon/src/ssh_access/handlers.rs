//! `ssh.list`, `ssh.enable`, `ssh.disable` and `ssh.test`.

use cm_model::{Instance, InstanceId};
use cm_proto::{ApiError, InstanceState, InstanceTarget, SshAccess, SshAccessTest};
use jiff::Timestamp;

use super::client::{self, Expected};
use super::errors::{alias_conflict, client_missing, disabled, not_running, not_writable};
use super::hosts::{self, Plan};
use super::{guest, status};
use crate::daemon::Daemon;
use crate::resolve;

pub(crate) async fn list(daemon: &Daemon) -> Result<Vec<SshAccess>, ApiError> {
    status::all(daemon).await
}

/// Writes the account into the user's SSH settings and lets its key into Linux. Anything
/// that fails before the account is recorded as having SSH access is undone.
pub(crate) async fn enable(daemon: &Daemon, params: InstanceTarget) -> Result<SshAccess, ApiError> {
    let instance = resolve::instance(daemon, &params.instance).await?;
    let ssh = &daemon.ssh;
    let rekeyed = {
        let _changing = ssh.changes.lock().await;
        ssh.mark_in_use();
        let name = ssh.name(&instance);
        check_user_settings(daemon, &name).await?;
        let client = client::locate(ssh.client_replacement()).ok_or_else(client_missing)?;

        let before = hosts::plan(daemon, accounts_with_access(daemon).await?).await?;
        let mut after = before.clone();
        if after.host(instance.id).is_none() {
            let alone = hosts::plan(daemon, vec![instance.clone()]).await?;
            if let Some(problem) = alone.skipped.get(&instance.id) {
                return Err(problem.clone());
            }
            after.skipped.remove(&instance.id);
            after.hosts.extend(alone.hosts);
        }
        let user = after
            .host(instance.id)
            .map(|host| host.user.clone())
            .ok_or_else(|| ApiError::internal("the account has no SSH settings"))?;

        let written = write_and_check(
            daemon,
            &after,
            &client,
            &Expected {
                name: &name,
                alias: &ssh.alias(&instance),
                user: &user,
                instance: instance.id,
            },
        )
        .await;
        let recorded = match written {
            Ok(rekeyed) => daemon
                .store
                .call(move |store| store.enable_ssh_access(instance.id, Timestamp::now()))
                .await
                .map(|_| rekeyed),
            Err(error) => Err(error),
        };
        match recorded {
            Ok(rekeyed) => rekeyed,
            Err(error) => {
                undo(daemon, &before).await;
                return Err(error);
            }
        }
    };
    tracing::info!(instance = %instance.id, "turned SSH access on");
    // The account itself, and any other whose lost key was replaced along the way.
    guest::reconcile(daemon, instance.id).await;
    for other in rekeyed.into_iter().filter(|other| *other != instance.id) {
        guest::reconcile(daemon, other).await;
    }
    status::one(daemon, instance.id).await
}

/// Refuses new connections and ends the open ones, takes the account out of the settings on
/// this computer, then takes its key out of Linux (at the next start when it is stopped).
pub(crate) async fn disable(
    daemon: &Daemon,
    params: InstanceTarget,
) -> Result<SshAccess, ApiError> {
    let instance = resolve::instance(daemon, &params.instance).await?;
    let ssh = &daemon.ssh;
    let cleaned = {
        let _changing = ssh.changes.lock().await;
        let _revoking = ssh.connections.revoke(instance.id);
        let was_enabled = daemon
            .store
            .call(move |store| store.disable_ssh_access(instance.id))
            .await?;
        if was_enabled {
            tracing::info!(instance = %instance.id, "turned SSH access off");
        }
        super::rewrite(daemon).await
    };
    guest::reconcile(daemon, instance.id).await;
    // The account is off either way; what could not be cleaned up is still worth saying.
    for other in cleaned? {
        guest::reconcile(daemon, other).await;
    }
    status::one(daemon, instance.id).await
}

/// Signs in with this computer's `ssh` and runs `true`. Never starts the account.
pub(crate) async fn test(
    daemon: &Daemon,
    params: InstanceTarget,
) -> Result<SshAccessTest, ApiError> {
    let instance = resolve::instance(daemon, &params.instance).await?;
    let id = instance.id;
    let ssh = &daemon.ssh;
    if !daemon
        .store
        .call(move |store| store.is_ssh_access_enabled(id))
        .await?
    {
        return Err(disabled());
    }
    let client = client::locate(ssh.client_replacement()).ok_or_else(client_missing)?;
    let is_running = daemon.instances.get(id).is_some_and(|handle| {
        handle.with_status(|status| matches!(status.state, InstanceState::Running))
    });
    if !is_running {
        return Err(not_running(&instance.command()));
    }
    let found = client::sign_in(&client, &ssh.name(&instance)).await;
    tracing::info!(instance = %id, is_reachable = found.is_reachable, "tested SSH access");
    Ok(SshAccessTest {
        instance_id: id,
        is_reachable: found.is_reachable,
        detail: found.detail,
    })
}

/// The accounts the store says have SSH access.
pub(super) async fn accounts_with_access(daemon: &Daemon) -> Result<Vec<Instance>, ApiError> {
    daemon
        .store
        .call(|store| {
            let enabled = store.list_ssh_access()?;
            Ok(store
                .list_instances()?
                .into_iter()
                .filter(|instance| enabled.iter().any(|record| record.instance == instance.id))
                .collect())
        })
        .await
}

/// The user's own settings file must be one that can take the block, and must not already
/// name a host like the account.
async fn check_user_settings(daemon: &Daemon, name: &str) -> Result<(), ApiError> {
    let files = daemon.ssh.files().clone();
    let wanted = name.to_owned();
    let conflicts = hosts::blocking(
        move || files.conflicting_aliases(&[wanted.as_str()]),
        daemon.ssh.home(),
    )
    .await?;
    if conflicts.is_empty() {
        Ok(())
    } else {
        Err(alias_conflict(name))
    }
}

/// Writes the managed folder, includes it, and asks `ssh` whether it now reads the account's
/// section for its name.
async fn write_and_check(
    daemon: &Daemon,
    plan: &Plan,
    client: &std::path::Path,
    expected: &Expected<'_>,
) -> Result<Vec<InstanceId>, ApiError> {
    let rekeyed = hosts::write(daemon, plan).await?;
    hosts::include(daemon).await?;
    client::check_settings(client, expected)
        .await
        .map_err(|problem| {
            let ssh = &daemon.ssh;
            tracing::warn!(instance = %expected.instance, ?problem, "ssh does not read the settings as written");
            not_writable(&ssh.files().user_config(), ssh.home(), problem.describe())
        })?;
    Ok(rekeyed)
}

/// Puts the settings back as they were before a failed `ssh.enable`.
async fn undo(daemon: &Daemon, before: &Plan) {
    let undone = if before.hosts.is_empty() && before.skipped.is_empty() {
        hosts::remove(daemon).await
    } else {
        hosts::write(daemon, before).await.map(drop)
    };
    if let Err(error) = undone {
        tracing::warn!(code = %error.code, "could not put the SSH settings back as they were");
    }
}
