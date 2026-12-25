//! Giving an account Claude or Codex, and taking one of the two out again (`docs/codex.md`
//! 〈加入與移除〉): what both have in common. `claude` is Claude's part, `crate::codex` has the
//! other. The database says which of them an account has. Whatever fails on the way leaves that as
//! it was, and is done again by asking again.

pub(crate) mod claude;

use std::time::Duration;

use cm_model::{Instance, InstanceId, Provider};
use cm_proto::{ApiError, TeamMemberRef};
use futures::future::join_all;

use crate::daemon::Daemon;
use crate::instance::InstanceHandle;
use crate::{shortcuts, ssh_access};

/// How long conversations that nobody talks in take to end, at most.
const END_LIMIT: Duration = Duration::from_secs(10);

pub(crate) async fn current(
    daemon: &Daemon,
    id: InstanceId,
) -> Result<(Instance, InstanceHandle), ApiError> {
    let instance = daemon.store.call(move |store| store.instance(id)).await?;
    instance
        .zip(daemon.instances.get(id))
        .ok_or_else(|| ApiError::not_found("account", id))
}

/// Refuses to leave an account with neither. To be asked again once nothing else can change the
/// account: two may each be told to take out another one.
pub(crate) fn ensure_other(instance: &Instance, provider: Provider) -> Result<(), ApiError> {
    let has_other = Provider::ALL
        .into_iter()
        .any(|other| other != provider && instance.has(other));
    if has_other {
        return Ok(());
    }
    let words = "an account has Claude, Codex, or both";
    Err(refused(words, "only_provider"))
}

/// Refuses while a card of the account's `provider` has unfinished tasks or is at a goal it leads,
/// or a conversation with it answers or waits for an answer.
pub(crate) async fn ensure_unused(
    daemon: &Daemon,
    id: InstanceId,
    provider: Provider,
) -> Result<(), ApiError> {
    // First: the account shows none of the conversations its members have.
    let has_work = daemon
        .store
        .call(move |store| store.has_crew_work(id, provider))
        .await?;
    if has_work {
        let words = format!(
            "a card of the account's {} has unfinished tasks",
            provider.name()
        );
        return Err(refused(words, "crew_member"));
    }
    if let Some(title) = daemon.crew.goal_at_hand(&TeamMemberRef::of(id, provider)) {
        let words = format!("the account's {} is at a goal it leads", provider.name());
        return Err(refused(words, "crew_lead").with_param("goalTitle", title));
    }
    let hosts = daemon.chat_hosts.with(id, provider).await;
    let is_talking = hosts.iter().any(|host| {
        let state = host.lock();
        state.is_live() && state.turns.is_busy()
    });
    if is_talking {
        return Err(is_talked_to(provider));
    }
    Ok(())
}

pub(crate) fn is_talked_to(provider: Provider) -> ApiError {
    let words = format!(
        "a conversation with the account's {} is under way",
        provider.name()
    );
    refused(words, "conversations_running")
}

/// Ends those that are open and wait for nothing. What does not end by itself ends with the
/// provider's programs.
pub(crate) async fn end_conversations(daemon: &Daemon, id: InstanceId, provider: Provider) {
    let mut hosts = daemon.chat_hosts.with(id, provider).await;
    hosts.retain(|host| host.lock().is_live());
    for host in &hosts {
        host.end_for_desktop();
    }
    let ended = join_all(hosts.iter().map(|host| host.until_ended()));
    let _ = tokio::time::timeout(END_LIMIT, ended).await;
}

/// The account's records with `provider` were deleted: nothing here shows them any more.
pub(crate) async fn remove_conversations(daemon: &Daemon, id: InstanceId, provider: Provider) {
    for host in daemon.chat_hosts.with(id, provider).await {
        daemon.chat_hosts.remove(&host).await;
    }
}

/// What the computer has for each provider of an account goes by those `instance` has now: its
/// commands and its names for SSH.
pub(crate) async fn changed(daemon: &Daemon, instance: &Instance) {
    shortcuts::account_changed(daemon, instance.slot).await;
    ssh_access::accounts_changed(daemon).await;
}

fn refused(words: impl Into<String>, reason: &str) -> ApiError {
    ApiError::invalid_request(words).with_param("reason", reason)
}
