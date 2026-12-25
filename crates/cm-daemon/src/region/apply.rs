//! Giving one account the time zone and language of its proxy's exit.

use std::sync::Arc;

use cm_model::{Instance, InstanceId, Timezone};
use cm_proto::{ApiError, ErrorCode};
use cm_store::{Region, RegionFollow};
use jiff::Timestamp;

use super::Found;
use super::decide::{Decision, decide};
use crate::daemon::Daemon;
use crate::errors::api;
use crate::views::instance_view;

/// What an answer meant for an account.
pub(super) enum Applied {
    /// The time zone is settled, on the account as it is now.
    Settled {
        account: Box<Instance>,
        /// Only the country is known, and it has several time zones.
        is_guess: bool,
    },
    /// The account or its proxy changed since: the answer says nothing about it.
    Outdated,
    /// It would change what was confirmed before, though Claude may see another exit and has not
    /// said so yet: worth asking again first.
    Unsure,
    /// The answer does not say where the proxy exits.
    Unknown,
}

impl Applied {
    fn unchanged(account: Instance, is_guess: bool) -> Self {
        Self::Settled {
            account: Box::new(account),
            is_guess,
        }
    }
}

/// Writes what `found` means for the account, unless its owner chose the time zone or anything
/// it was found through changed meanwhile. Done to its end, whoever stops waiting for it.
pub(super) async fn apply(
    daemon: &Arc<Daemon>,
    id: InstanceId,
    found: &Found,
) -> Result<Applied, ApiError> {
    spawned(daemon, id, found, false).await
}

/// [`apply`] once Linux is up, for what was written before it could say whether it knows the
/// time zone.
pub(super) async fn apply_in_linux(
    daemon: &Arc<Daemon>,
    id: InstanceId,
    found: &Found,
) -> Result<Applied, ApiError> {
    spawned(daemon, id, found, true).await
}

async fn spawned(
    daemon: &Arc<Daemon>,
    id: InstanceId,
    found: &Found,
    is_linux_asked: bool,
) -> Result<Applied, ApiError> {
    let (daemon, found) = (Arc::clone(daemon), found.clone());
    tokio::spawn(async move { write(&daemon, id, &found, is_linux_asked).await })
        .await
        .map_err(api)?
}

async fn write(
    daemon: &Daemon,
    id: InstanceId,
    found: &Found,
    is_linux_asked: bool,
) -> Result<Applied, ApiError> {
    let lock = daemon.instance_update_lock(id);
    let _updating = lock.lock().await;
    let Some((current, region)) = daemon.store.call(move |store| store.region(id)).await? else {
        return Ok(Applied::Outdated);
    };
    if region.follow == RegionFollow::Own {
        return Ok(Applied::unchanged(current, false));
    }
    if region.follow == RegionFollow::Undecided || !is_about(daemon, found, &current) {
        return Ok(Applied::Outdated);
    }
    let correction = current.proxy_location_override.as_ref();
    let Some(decision) = decide(&found.exit, correction, &current.environment.timezone) else {
        return Ok(Applied::Unknown);
    };
    let is_guess = decision.is_guess;
    let mut updated = with(&current, &decision, region.follow);
    let is_known = region.confirmed_by == Some(found.proxy);
    if is_known && !is_linux_asked && updated.environment == current.environment {
        return Ok(Applied::unchanged(current, is_guess));
    }
    // What the person said of this very exit is no guess.
    let is_corrected = correction.is_some_and(|correction| found.exit.is_at(&correction.exit_ip));
    let is_unsure = found.exit.awaits_claude && !is_corrected;
    if is_known && is_unsure && updated.environment != current.environment {
        return Ok(Applied::Unsure);
    }
    if is_linux_asked || updated.environment != current.environment {
        put_in_linux(daemon, &current, &mut updated, decision.instead).await?;
    }
    if is_known && updated.environment == current.environment {
        return Ok(Applied::unchanged(current, is_guess));
    }
    let account = match save(daemon, &updated, &region, found).await {
        Ok(Some(account)) => account,
        Ok(None) => {
            put_back(daemon, &current).await;
            return Ok(Applied::Outdated);
        }
        Err(error) => {
            put_back(daemon, &current).await;
            return Err(error);
        }
    };
    let is_changed = account.environment != current.environment;
    tracing::info!(instance = %id, is_changed, "the exit of the account's proxy confirmed its time zone");
    if let Some(handle) = daemon.instances.get(id) {
        handle.config_changed(account.clone(), false);
    }
    let view = instance_view(daemon, account.clone()).await;
    daemon.instances.tell_changed(&view);
    daemon.regions.tell();
    Ok(Applied::Settled {
        account: Box::new(account),
        is_guess,
    })
}

fn is_about(daemon: &Daemon, found: &Found, account: &Instance) -> bool {
    account.proxy_id == Some(found.proxy) && daemon.regions.is_current(found)
}

fn with(current: &Instance, decision: &Decision, follow: RegionFollow) -> Instance {
    let mut updated = current.clone();
    updated.environment.timezone = decision.timezone.clone();
    if follow == RegionFollow::Both
        && let Some(locale) = &decision.locale
    {
        updated.environment.locale = locale.clone();
    }
    updated
}

/// Saves only the time zone and language. `None` when the account is no longer the one they
/// were found for: a restore writes accounts without waiting for anyone.
async fn save(
    daemon: &Daemon,
    updated: &Instance,
    region: &Region,
    found: &Found,
) -> Result<Option<Instance>, ApiError> {
    if !daemon.regions.is_current(found) {
        return Ok(None);
    }
    let (id, environment) = (updated.id, updated.environment.clone());
    let (follow, proxy) = (region.follow, found.proxy);
    daemon
        .store
        .call(move |store| {
            let Some((mut account, region)) = store.region(id)? else {
                return Ok(None);
            };
            if region.follow != follow || account.proxy_id != Some(proxy) {
                return Ok(None);
            }
            if account.environment != environment {
                account.environment = environment;
                account.updated_at = Timestamp::now();
            }
            let region = Region {
                confirmed_by: Some(proxy),
                ..region
            };
            store.update_with_region(&account, &region).map(Some)
        })
        .await
}

/// Nobody said whether an account from before the daemon kept it follows its proxy. Its time
/// zone does from now on; its language stays, and its owner may still say otherwise.
pub(super) async fn assume(daemon: &Daemon, id: InstanceId) -> Result<(), ApiError> {
    let lock = daemon.instance_update_lock(id);
    let _updating = lock.lock().await;
    let is_assumed = daemon
        .store
        .call(move |store| {
            let Some((account, region)) = store.region(id)? else {
                return Ok(false);
            };
            if region.follow != RegionFollow::Undecided {
                return Ok(false);
            }
            let region = Region {
                follow: RegionFollow::Timezone,
                before: Some(account.environment.timezone.clone()),
                ..region
            };
            store.update_with_region(&account, &region)?;
            Ok(true)
        })
        .await?;
    if is_assumed {
        tracing::info!(instance = %id, "nobody said whether the account follows its proxy; its time zone does");
    }
    Ok(())
}

/// Linux takes the change first, at once when it runs and otherwise when it starts. A time zone
/// it does not know becomes `instead`, the country's; a language it does not have stays as it was.
async fn put_in_linux(
    daemon: &Daemon,
    current: &Instance,
    updated: &mut Instance,
    instead: Option<Timezone>,
) -> Result<(), ApiError> {
    let Some(account) = daemon
        .instances
        .get(updated.id)
        .and_then(|handle| handle.account().cloned())
    else {
        return Ok(());
    };
    let mut others = instead.into_iter();
    loop {
        let Err(error) = account.set_environment(updated).await else {
            return Ok(());
        };
        if error.code == ErrorCode::InvalidTimezone
            && let Some(timezone) = others.next()
        {
            updated.environment.timezone = timezone;
        } else if error.code == ErrorCode::InvalidLocale
            && updated.environment.locale != current.environment.locale
        {
            updated.environment.locale = current.environment.locale.clone();
        } else {
            put_back(daemon, current).await;
            return Err(error);
        }
    }
}

/// Puts the account's time zone and language back into its Linux.
async fn put_back(daemon: &Daemon, previous: &Instance) {
    let account = daemon
        .instances
        .get(previous.id)
        .and_then(|handle| handle.account().cloned());
    if let Some(account) = account
        && let Err(error) = account.set_environment(previous).await
    {
        tracing::warn!(instance = %previous.id, code = %error.code, "could not put back the time zone and language");
    }
}
