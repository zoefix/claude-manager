//! What an account waits for before its Linux starts: a time zone that its owner chose, or that
//! the exit of the proxy it has now confirmed. Until then nothing can open in it.

use std::iter;
use std::sync::Arc;
use std::time::Duration;

use cm_instance::ProxyKind;
use cm_model::{Instance, InstanceId, ProxyId};
use cm_proto::{ApiError, BootPhase, ErrorCode};
use cm_store::{Region, RegionFollow};
use tokio::sync::watch;
use tokio::time::{Instant, sleep, sleep_until, timeout, timeout_at};
use tokio_util::sync::CancellationToken;

use super::apply::{Applied, apply, apply_in_linux, assume};
use super::{Found, Regions, stopping};
use crate::daemon::Daemon;
use crate::errors::proxy_not_set;
use crate::proxy_check;
use crate::runtime::{Account, ProgressFn};

/// How long an account that is up waits for Linux to take a time zone found just before.
const LAST_CHANGE_LIMIT: Duration = Duration::from_secs(20);

/// How often a Linux without the account's time zone is given it again, and how long that may
/// take in all: one that just started on a busy computer is slow, not broken.
const GIVEN_AGAIN: usize = 4;
const GIVEN_AGAIN_LIMIT: Duration = Duration::from_secs(120);

/// The last part of a start's time, kept to tell a proxy that is down from one that works but
/// lets nobody say where it exits.
const VERDICT_PART: u32 = 9;

/// An account that may start.
pub(crate) struct Admitted {
    /// As it is now.
    pub(crate) account: Instance,
    /// The answer that settled its time zone just now.
    found: Option<Found>,
}

impl Admitted {
    fn as_it_was(account: Instance) -> Self {
        Self {
            account,
            found: None,
        }
    }
}

impl Regions {
    /// Lets the account start once its time zone is settled. That takes `start_limit` at most,
    /// and ends when `cancel` fires.
    pub(crate) async fn admit(
        self: &Arc<Self>,
        account: &Instance,
        progress: &ProgressFn,
        cancel: &CancellationToken,
    ) -> Result<Admitted, ApiError> {
        if account.proxy_id.is_none() {
            return Err(proxy_not_set(&account.command()));
        }
        tokio::select! {
            biased;
            () = cancel.cancelled() => Err(ApiError::new(
                ErrorCode::Cancelled,
                "the start was cancelled",
            )),
            admitted = self.settled(account, progress) => admitted,
        }
    }

    async fn settled(
        self: &Arc<Self>,
        account: &Instance,
        progress: &ProgressFn,
    ) -> Result<Admitted, ApiError> {
        let Some(daemon) = self.daemon() else {
            // Only an actor on its own, as in tests, has no daemon.
            return if account.is_timezone_settled {
                Ok(Admitted::as_it_was(account.clone()))
            } else {
                Err(stopping())
            };
        };
        let id = account.id;
        let started = Instant::now();
        let end = started + self.timing.start_limit;
        let last_ask = end - self.timing.start_limit / VERDICT_PART;
        let said_by = started + self.timing.word_limit;
        let mut news = self.news.subscribe();
        let mut asked_early = None;
        let mut age = Some(self.timing.fresh);
        let mut failed: Option<ApiError> = None;
        let mut tries = 0;
        loop {
            news.mark_unchanged();
            let (account, region) = read(&daemon, id).await?;
            if account.is_timezone_settled {
                return Ok(Admitted::as_it_was(account));
            }
            let Some(proxy) = account.proxy_id else {
                return Err(proxy_not_set(&account.command()));
            };
            progress(BootPhase::CheckingProxy, None);
            if region.follow == RegionFollow::Undecided {
                // Asked already, so that waiting for the word costs no more time.
                if asked_early.replace(proxy) != Some(proxy) {
                    let regions = Arc::clone(self);
                    tokio::spawn(async move { regions.find(proxy, age).await });
                }
                tokio::select! {
                    _ = news.changed() => {}
                    () = sleep_until(said_by) => assume(&daemon, id).await?,
                }
                continue;
            }
            let answer = tokio::select! {
                answer = self.find(proxy, age) => answer,
                _ = news.changed() => {
                    age = Some(self.timing.fresh);
                    continue;
                }
                () = sleep_until(last_ask) => {
                    return Err(verdict(&daemon, &account, proxy, failed, end).await);
                }
            };
            let error = match answer {
                Ok(found) => match apply(&daemon, id, &found).await? {
                    Applied::Settled { account, .. } => {
                        return Ok(Admitted {
                            account: *account,
                            found: Some(found),
                        });
                    }
                    Applied::Outdated | Applied::Unsure => continue,
                    Applied::Unknown => location_unknown(&name_of(&daemon, proxy).await),
                },
                Err(error) if is_final(error.code) => return Err(error),
                Err(error) => error,
            };
            let wait = self.timing.retries[tries.min(1)];
            tries += 1;
            let next = Instant::now() + wait;
            if next >= last_ask {
                return Err(verdict(&daemon, &account, proxy, Some(error), end).await);
            }
            failed = Some(error);
            age = tokio::select! {
                _ = news.changed() => Some(self.timing.fresh),
                () = sleep_until(next) => None,
            };
        }
    }

    /// Asks again beside the start of an account whose time zone was settled before, so that a
    /// proxy that exits elsewhere by now changes it before the account is ready.
    pub(crate) fn beside(self: &Arc<Self>, admitted: Admitted) -> Beside {
        let Admitted { account, found } = admitted;
        let id = account.id;
        let is_asked = found.is_none() && account.follow_proxy_region != Some(false);
        let (state, shown) = watch::channel(Beginning::Written(found));
        let beside = Beside {
            id,
            command: account.command(),
            daemon: self.daemon(),
            shown,
            pauses: self.timing.retries,
        };
        if let (true, Some(proxy), Some(daemon)) = (is_asked, account.proxy_id, self.daemon()) {
            state.send_replace(Beginning::Asking);
            let regions = Arc::clone(self);
            tokio::spawn(async move {
                // Without an answer the account starts on what was confirmed before; `follow`
                // goes on asking.
                let Ok(found) = regions.find(proxy, Some(regions.timing.fresh)).await else {
                    return;
                };
                state.send_replace(Beginning::Writing);
                if let Err(error) = apply(&daemon, id, &found).await {
                    tracing::warn!(instance = %id, code = %error.code, "could not change the time zone while the account starts");
                }
                state.send_replace(Beginning::Written(Some(found)));
            });
        }
        beside
    }
}

/// How far the time zone is while Linux starts.
enum Beginning {
    Asking,
    Writing,
    /// In place, by this answer if there was one.
    Written(Option<Found>),
}

/// The time zone's part of a start, beside Linux's.
pub(crate) struct Beside {
    id: InstanceId,
    /// `claudeN`, which names the account in errors.
    command: String,
    daemon: Option<Arc<Daemon>>,
    shown: watch::Receiver<Beginning>,
    pauses: [Duration; 5],
}

impl Beside {
    /// Once `linux` is up: whatever was found by now is in place after this, by a name that
    /// Linux knows. An answer still on its way is not waited for. Fails when Linux does not take
    /// the account's time zone, as it would go on with an earlier one.
    pub(crate) async fn finish(mut self, linux: &Account) -> Result<(), ApiError> {
        let Some(daemon) = self.daemon.clone() else {
            return Ok(());
        };
        let id = self.id;
        if timeout(LAST_CHANGE_LIMIT, self.last_change(&daemon, linux))
            .await
            .is_err()
        {
            tracing::warn!(instance = %id, "Linux is slow to take the time zone");
        }
        if linux.has_timezone() {
            return Ok(());
        }
        tracing::warn!(instance = %id, "Linux is up without the account's time zone; giving it again");
        timeout(GIVEN_AGAIN_LIMIT, self.give_again(&daemon, linux))
            .await
            .unwrap_or_else(|_| Err(self.not_set()))
    }

    async fn last_change(&mut self, daemon: &Arc<Daemon>, linux: &Account) {
        let Some(found) = self.written().await else {
            return;
        };
        if linux.has_timezone() {
            return;
        }
        // Not by the name it was found by, maybe: this knows another one.
        if let Err(error) = apply_in_linux(daemon, self.id, &found).await {
            tracing::warn!(instance = %self.id, code = %error.code, "Linux did not take the time zone of the proxy's exit");
        }
    }

    async fn written(&mut self) -> Option<Found> {
        loop {
            match &*self.shown.borrow_and_update() {
                Beginning::Asking => return None,
                Beginning::Written(found) => return found.clone(),
                Beginning::Writing => {}
            }
            self.shown.changed().await.ok()?;
        }
    }

    async fn give_again(&self, daemon: &Daemon, linux: &Account) -> Result<(), ApiError> {
        for pause in iter::once(&Duration::ZERO).chain(&self.pauses[..GIVEN_AGAIN - 1]) {
            sleep(*pause).await;
            let lock = daemon.instance_update_lock(self.id);
            let _updating = lock.lock().await;
            let (account, _) = read(daemon, self.id).await?;
            let given = linux.set_environment(&account).await;
            // Only the language may have failed, which keeps nobody out.
            if linux.has_timezone() {
                return Ok(());
            }
            let Err(error) = given else {
                continue;
            };
            tracing::warn!(instance = %self.id, code = %error.code, "Linux did not take the account's time zone");
            // Its owner has to choose another one.
            if error.code == ErrorCode::InvalidTimezone
                && account.follow_proxy_region == Some(false)
            {
                return Err(error);
            }
        }
        Err(self.not_set())
    }

    fn not_set(&self) -> ApiError {
        ApiError::new(
            ErrorCode::TimezoneNotSet,
            "Linux did not take the account's time zone",
        )
        .with_param("account", &self.command)
    }
}

async fn read(daemon: &Daemon, id: InstanceId) -> Result<(Instance, Region), ApiError> {
    daemon
        .store
        .call(move |store| store.region(id))
        .await?
        .ok_or_else(|| ApiError::not_found("account", id))
}

/// Why an account does not start, once it is out of time: `failed` is how the last question
/// ended, if any did.
async fn verdict(
    daemon: &Daemon,
    account: &Instance,
    proxy: ProxyId,
    failed: Option<ApiError>,
    end: Instant,
) -> ApiError {
    let name = name_of(daemon, proxy).await;
    // Services that a proxy leaves unanswered look like a proxy that is down.
    if failed.as_ref().is_some_and(is_connected)
        || timeout_at(end, is_up(daemon, account, proxy)).await == Ok(true)
    {
        return location_unknown(&name);
    }
    failed.unwrap_or_else(|| {
        ApiError::new(
            ErrorCode::ProxyTimeout,
            "the proxy did not answer before the start gave up",
        )
        .with_param("proxy", name)
    })
}

/// Asks the proxy itself whether it connects.
async fn is_up(daemon: &Daemon, account: &Instance, proxy: ProxyId) -> bool {
    let endpoint = async {
        let (_, upstream) =
            crate::proxy_upstream::load(&daemon.store, &daemon.secrets, proxy).await?;
        daemon.proxy_cores.proxy_endpoint(proxy, upstream).await
    };
    let Ok(endpoint) = endpoint.await else {
        return false;
    };
    if endpoint.kind() == ProxyKind::Server {
        return proxy_check::is_server_up(&endpoint.config, account.default_provider()).await;
    }
    // The proxy engine accepts a connection before its node has said anything: only the
    // account's own gateway can tell.
    let runtime = daemon
        .instances
        .get(account.id)
        .and_then(|handle| handle.account().cloned());
    match runtime {
        Some(runtime) => runtime.is_proxy_up(account).await,
        None => false,
    }
}

/// Whether the failed check itself says that the proxy connects.
fn is_connected(error: &ApiError) -> bool {
    match error.code {
        ErrorCode::ProxyLocationUnknown | ErrorCode::ExitIpUnavailable => true,
        // With a reason the proxy spoke and refused the service; without one it is no proxy.
        ErrorCode::ProxyRejected => error.param("reason").is_some(),
        _ => false,
    }
}

/// The name errors give the proxy; a hidden one's says nothing about it.
async fn name_of(daemon: &Daemon, proxy: ProxyId) -> String {
    let found = daemon.store.call(move |store| store.any_proxy(proxy)).await;
    match found {
        Ok(Some((proxy, _))) => proxy.name.to_string(),
        _ => proxy.to_string(),
    }
}

fn location_unknown(proxy: &str) -> ApiError {
    ApiError::new(
        ErrorCode::ProxyLocationUnknown,
        "the proxy works, but nothing says where it exits",
    )
    .with_param("proxy", proxy)
}

/// Failures that trying again in a few seconds does not change.
fn is_final(code: ErrorCode) -> bool {
    matches!(
        code,
        ErrorCode::ProxyAuthFailed
            | ErrorCode::ProxyLinkInvalid
            | ErrorCode::ProxyFrontInvalid
            | ErrorCode::KeychainDenied
            | ErrorCode::KeychainFailed
            | ErrorCode::NotFound
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_proxy_that_answered_is_said_to_connect() {
        let error = |code| ApiError::new(code, "why").with_param("proxy", "Tokyo");
        assert!(is_connected(&error(ErrorCode::ExitIpUnavailable)));
        assert!(is_connected(
            &error(ErrorCode::ProxyRejected).with_param("reason", "2")
        ));
        for code in [
            ErrorCode::ProxyRejected,
            ErrorCode::ProxyUnreachable,
            ErrorCode::ProxyTimeout,
            ErrorCode::ProxyFrontUnreachable,
        ] {
            assert!(!is_connected(&error(code)), "{code}");
        }
    }

    #[test]
    fn a_start_tries_again_what_may_still_come_right() {
        for code in [
            ErrorCode::ProxyUnreachable,
            ErrorCode::ProxyTimeout,
            ErrorCode::ProxyRejected,
            ErrorCode::ProxyCoreFailed,
            ErrorCode::ExitIpUnavailable,
            ErrorCode::ProxyFrontUnreachable,
        ] {
            assert!(!is_final(code), "{code}");
        }
        assert!(is_final(ErrorCode::ProxyAuthFailed));
        assert!(is_final(ErrorCode::KeychainDenied));
    }
}
