//! Giving an account Codex, and taking it out again (`crate::providers`).

use cm_model::{Instance, InstanceId, Provider};
use cm_proto::{ApiError, CodexSetup, ErrorCode};
use jiff::Timestamp;

use super::CodexAccounts;
use crate::daemon::Daemon;
use crate::instance::{InstanceHandle, up};
use crate::providers::{
    current, end_conversations, ensure_other, ensure_unused, remove_conversations,
};

/// Gives the account Codex: its Linux installs it now, or when it starts next. An account that has
/// it already tries once more what failed to be installed. Never starts Linux.
pub(crate) async fn add(daemon: &Daemon, id: InstanceId) -> Result<Instance, ApiError> {
    let lock = daemon.instance_update_lock(id);
    let _changing = lock.lock().await;
    let (instance, handle) = current(daemon, id).await?;
    if instance.has_codex {
        if let Some(account) = handle.account()
            && has_failed_to_install(daemon, id)
        {
            account.want_codex();
        }
        return Ok(instance);
    }
    save(daemon, &handle, id, true).await
}

/// Takes Codex out of the account's Linux, which starts for it, and then from the account; with
/// `deletes_records` the person's `~/.codex` goes too, and what is kept of its conversations.
/// Refused while something still goes on with it.
pub(crate) async fn remove(
    daemon: &Daemon,
    instance: &Instance,
    deletes_records: bool,
) -> Result<Instance, ApiError> {
    let id = instance.id;
    // Linux does not start for what would be refused.
    ensure_unused(daemon, id, Provider::Codex).await?;
    let (_, handle) = current(daemon, id).await?;
    let _linux = up(instance, &handle, &daemon.auth).await?;
    // Not before Linux is up: a start may take it.
    let lock = daemon.instance_update_lock(id);
    let _changing = lock.lock().await;
    let (instance, _) = current(daemon, id).await?;
    // Another removal may have taken it out meanwhile, and left the records there.
    let has_codex = instance.has_codex;
    if !has_codex && !deletes_records {
        return Ok(instance);
    }
    ensure_other(&instance, Provider::Codex)?;
    ensure_unused(daemon, id, Provider::Codex).await?;
    let account = handle
        .account()
        .ok_or_else(|| ApiError::not_found("account", id))?;
    if has_codex {
        daemon.codex.cancel_sign_in(id).await?;
        end_conversations(daemon, id, Provider::Codex).await;
    }
    if let Err(error) = account.remove_codex(deletes_records).await {
        if has_codex {
            // The account has it still, so what is gone of it comes back.
            account.want_codex();
        }
        return Err(error);
    }
    if deletes_records {
        remove_conversations(daemon, id, Provider::Codex).await;
        daemon.codex.delete_copies(id).await?;
    }
    let instance = save(daemon, &handle, id, false).await?;
    daemon.codex.forget(id);
    Ok(instance)
}

fn has_failed_to_install(daemon: &Daemon, id: InstanceId) -> bool {
    let setup = daemon.codex.status(id).map(|status| status.setup);
    matches!(setup, Some(CodexSetup::Failed { error }) if error.code == ErrorCode::CodexNotInstalled)
}

/// Saves whether the account has Codex. By the time this answers its status goes by it too.
async fn save(
    daemon: &Daemon,
    handle: &InstanceHandle,
    id: InstanceId,
    has_codex: bool,
) -> Result<Instance, ApiError> {
    let now = Timestamp::now();
    let instance = daemon
        .store
        .call(move |store| store.set_has_codex(id, has_codex, now))
        .await?;
    handle.config_changed(instance.clone(), false);
    let mut status = handle.watch_status();
    let _ = status
        .wait_for(|status| status.codex.is_some() == has_codex)
        .await;
    if !has_codex {
        // Its lists have none of its conversations with it any more.
        crate::conversations::index_changed(daemon, id);
    }
    crate::providers::changed(daemon, &instance).await;
    tracing::info!(instance = %id, has_codex, "changed whether an account has Codex");
    Ok(instance)
}
