//! Giving an account Claude, and taking it out again.

use std::time::Duration;

use cm_model::{Instance, InstanceId, Provider};
use cm_proto::{ApiError, SetupState};
use jiff::Timestamp;

use super::{current, end_conversations, ensure_other, is_talked_to, remove_conversations};
use crate::daemon::Daemon;
use crate::instance::{InstanceHandle, up};
use crate::runtime::Account;
use crate::{conversations, sharing};

/// How long Linux may take to say which conversations it has open.
const ASK_LIMIT: Duration = Duration::from_secs(5);

/// Gives the account Claude: its Linux installs it now, or when it starts next. An account that
/// has it already tries once more what failed to be installed. Never starts Linux.
pub(crate) async fn add(daemon: &Daemon, id: InstanceId) -> Result<Instance, ApiError> {
    let lock = daemon.instance_update_lock(id);
    let _changing = lock.lock().await;
    let (instance, handle) = current(daemon, id).await?;
    if instance.has_claude {
        let has_failed =
            handle.with_status(|status| matches!(status.setup, Some(SetupState::Failed { .. })));
        if let Some(account) = handle.account()
            && has_failed
        {
            account.want_claude();
        }
        return Ok(instance);
    }
    save(daemon, &handle, id, true).await
}

/// Takes Claude Code and Claude Desktop out of the account's Linux, which starts for it, and then
/// from the account. With `deletes_records` what the two keep goes too, conversations, settings and
/// sign-ins, but for the conversations in shared folders: every account that sees the folder has
/// those. Refused while something still goes on with it.
pub(crate) async fn remove(
    daemon: &Daemon,
    instance: &Instance,
    deletes_records: bool,
) -> Result<Instance, ApiError> {
    let id = instance.id;
    let (_, handle) = current(daemon, id).await?;
    // Linux does not start for what would be refused.
    ensure_unused(daemon, id, &handle).await?;
    let _linux = up(instance, &handle, &daemon.auth).await?;
    // Not before Linux is up: a start may take it.
    let lock = daemon.instance_update_lock(id);
    let _changing = lock.lock().await;
    let (instance, _) = current(daemon, id).await?;
    // Another removal may have taken it out meanwhile, and left the records there.
    let has_claude = instance.has_claude;
    if !has_claude && !deletes_records {
        return Ok(instance);
    }
    ensure_other(&instance, Provider::Claude)?;
    ensure_unused(daemon, id, &handle).await?;
    let account = handle
        .account()
        .ok_or_else(|| ApiError::not_found("account", id))?;
    if has_claude {
        daemon.authorizations.give_up(id);
        end_conversations(daemon, id, Provider::Claude).await;
    }
    let removed = take_out(daemon, &handle, account, id, deletes_records).await;
    if removed.is_err() && has_claude {
        // The account has it still, so what is gone of it comes back.
        account.want_claude();
    }
    removed
}

async fn take_out(
    daemon: &Daemon,
    handle: &InstanceHandle,
    account: &Account,
    id: InstanceId,
    deletes_records: bool,
) -> Result<Instance, ApiError> {
    account.remove_claude(deletes_records).await?;
    if deletes_records {
        remove_conversations(daemon, id, Provider::Claude).await;
        conversations::delete_own(daemon, id).await?;
        // Nobody is signed in there any more, not even on its disk.
        daemon.authorizations.signed_out(id).await;
        let copies = daemon.auth.copies();
        copies.observe(id, None);
        copies.observe_second(id, None);
    }
    let instance = save(daemon, handle, id, false).await?;
    daemon.team.forget_quota(id);
    Ok(instance)
}

/// As for Codex, and with everything else that Claude Code is at in the account's Linux: in a
/// terminal, over SSH and in Claude Desktop.
async fn ensure_unused(
    daemon: &Daemon,
    id: InstanceId,
    handle: &InstanceHandle,
) -> Result<(), ApiError> {
    super::ensure_unused(daemon, id, Provider::Claude).await?;
    let Some(account) = handle.account().filter(|_| handle.has(Provider::Claude)) else {
        return Ok(());
    };
    let open = tokio::time::timeout(ASK_LIMIT, account.checked_open_conversations())
        .await
        .map_err(|_| conversations::unsure("linux", None))??;
    let hosts = daemon.chat_hosts.with(id, Provider::Claude).await;
    // Those open here were asked themselves: Linux hears later that a turn is over.
    let is_here = |session: &str| {
        hosts.iter().any(|host| {
            let state = host.lock();
            state.is_live() && state.is_of(session)
        })
    };
    if open
        .iter()
        .any(|open| open.at_work && !is_here(&open.session))
    {
        return Err(is_talked_to(Provider::Claude));
    }
    Ok(())
}

/// Saves whether the account has Claude. By the time this answers, everything goes by it.
async fn save(
    daemon: &Daemon,
    handle: &InstanceHandle,
    id: InstanceId,
    has_claude: bool,
) -> Result<Instance, ApiError> {
    let now = Timestamp::now();
    let instance = daemon
        .store
        .call(move |store| store.set_has_claude(id, has_claude, now))
        .await?;
    handle.config_changed(instance.clone(), false);
    handle.until_has(Provider::Claude, has_claude).await;
    super::changed(daemon, &instance).await;
    if let Some(proxy) = instance.proxy_id {
        // Where Claude sees it exit may count from now on, or no longer.
        daemon.regions.look(proxy, None);
    }
    // Linux sees this computer's conversations as Claude Code's only.
    sharing::sync(daemon).await;
    conversations::index_changed(daemon, id);
    tracing::info!(instance = %id, has_claude, "changed whether an account has Claude");
    Ok(instance)
}
