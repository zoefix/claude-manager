//! The daemon's accounts for the phones. It follows what the overview shows (the accounts'
//! status, their proxies, the member's pass, the conversations held for them, the usage their
//! Claude Code reports) and stirs the sessions that watch; it takes the usage the held
//! conversations report into the readings every account shares; and it decides, from those
//! readings and from what each account's Codex says of its own, when a usage limit was reached or
//! is back, keeping what it told.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, Weak};

use async_trait::async_trait;
use cm_proto::{ApiError, Event, UsageQuery};
use cm_remote::api::{
    AccountDetail, AccountResources, AccountStop, AccountSummary, AccountsOverview,
    ComputerPlatform, ComputerSummary, StopSeen, limits,
};
use jiff::{SignedDuration, Timestamp};
use tokio::sync::broadcast;

use super::Accounts;
use super::alerts::{Alerts, QuotaAlert};
use super::stop::{self, Stopped};
use super::summary::{Facts, language_of, sign_ins_of, summary_of};
use crate::chat_host::HostSignal;
use crate::codex::CodexAccounts;
use crate::daemon::Daemon;
use crate::team::SessionLimit;

/// After a window's reset, its readings are looked at again this much later.
const AFTER_RESET: SignedDuration = SignedDuration::from_secs(1);

pub(crate) struct DaemonAccounts {
    computer_name: String,
    daemon: OnceLock<Weak<Daemon>>,
    changes: broadcast::Sender<()>,
    alerts: broadcast::Sender<QuotaAlert>,
    is_keeping_awake: AtomicBool,
    #[cfg(all(feature = "fake", unix))]
    pub(crate) fake: super::fake::Overlay,
}

impl DaemonAccounts {
    pub(crate) fn new(computer_name: String) -> Self {
        Self {
            computer_name,
            daemon: OnceLock::new(),
            changes: broadcast::channel(16).0,
            alerts: broadcast::channel(64).0,
            is_keeping_awake: AtomicBool::new(false),
            #[cfg(all(feature = "fake", unix))]
            fake: super::fake::Overlay::default(),
        }
    }

    fn daemon(&self) -> Result<Arc<Daemon>, ApiError> {
        self.daemon
            .get()
            .and_then(Weak::upgrade)
            .ok_or_else(|| ApiError::internal("the daemon is stopping"))
    }

    /// Wakes the sessions that watch; nobody watching costs nothing.
    pub(crate) fn stir(&self) {
        let _ = self.changes.send(());
    }

    fn computer(&self) -> ComputerSummary {
        ComputerSummary {
            name: self.computer_name.clone(),
            platform: if cfg!(windows) {
                ComputerPlatform::Windows
            } else {
                ComputerPlatform::Mac
            },
            app_version: cm_proto::VERSION.to_owned(),
            is_keeping_awake: self.is_keeping_awake.load(Ordering::Relaxed),
        }
    }

    async fn summaries(
        &self,
        daemon: &Arc<Daemon>,
        language: &str,
    ) -> Result<Vec<AccountSummary>, ApiError> {
        let views = crate::views::instance_views(daemon).await?;
        let proxies = daemon.store.call(|store| store.list_proxies()).await?;
        let language = language_of(language);
        let now = Timestamp::now();
        let asking_to_sign_in: Vec<cm_model::InstanceId> = daemon
            .logins
            .pending()
            .into_iter()
            .map(|request| request.instance)
            .collect();
        Ok(views
            .iter()
            .take(limits::MAX_OVERVIEW_ACCOUNTS)
            .map(|view| {
                #[cfg(all(feature = "fake", unix))]
                let view = &self.fake.applied(view);
                let windows = daemon.team.usage_of(view.instance.id, now);
                let proxy_name = view
                    .instance
                    .proxy_id
                    .and_then(|id| proxies.iter().find(|proxy| proxy.id == id))
                    .map(|proxy| proxy.name.as_str().to_owned());
                summary_of(&Facts {
                    view,
                    proxy_name,
                    windows: &windows,
                    codex_quota: daemon.codex.quota(view.instance.id),
                    work: daemon.chat_hosts.work_of(view.instance.id),
                    start_blocked: daemon.auth.permit(&view.instance).err(),
                    is_asking_to_sign_in: asking_to_sign_in.contains(&view.instance.id),
                    language,
                    now,
                })
            })
            .collect())
    }

    async fn summary(
        &self,
        daemon: &Arc<Daemon>,
        account: cm_chat_proto::InstanceId,
        language: &str,
    ) -> Result<AccountSummary, ApiError> {
        self.summaries(daemon, language)
            .await?
            .into_iter()
            .find(|summary| summary.id == account)
            .ok_or_else(|| ApiError::not_found("account", account.to_string()))
    }
}

#[async_trait]
impl Accounts for DaemonAccounts {
    async fn overview(&self, language: &str) -> Result<AccountsOverview, ApiError> {
        let daemon = self.daemon()?;
        Ok(AccountsOverview {
            computer: self.computer(),
            accounts: self.summaries(&daemon, language).await?,
        })
    }

    async fn detail(
        &self,
        account: cm_chat_proto::InstanceId,
        language: &str,
    ) -> Result<AccountDetail, ApiError> {
        let daemon = self.daemon()?;
        let summary = self.summary(&daemon, account, language).await?;
        if summary.codex.is_some() {
            // While a phone shows the account, what its Codex used is read again now and then.
            let id = cm_model::InstanceId::from(account.as_uuid());
            daemon.codex.need_quota(id);
        }
        let resources = if matches!(summary.run.state, cm_remote::api::AccountState::Running) {
            resources(&daemon, account).await
        } else {
            None
        };
        let sign_ins = crate::views::instance_views(&daemon)
            .await?
            .iter()
            .find(|view| view.instance.id.as_uuid() == account.as_uuid())
            .map(sign_ins_of)
            .unwrap_or_default();
        Ok(AccountDetail {
            account: Box::new(summary),
            resources,
            sign_ins,
        })
    }

    async fn stop(
        &self,
        account: cm_chat_proto::InstanceId,
        seen: StopSeen,
        language: &str,
    ) -> Result<AccountStop, ApiError> {
        let daemon = self.daemon()?;
        let id = cm_model::InstanceId::from(account.as_uuid());
        match stop::stop(&daemon, id, seen).await? {
            Stopped::Changed(work) => Ok(AccountStop::Changed { work }),
            Stopped::Began | Stopped::Already => Ok(AccountStop::Stopping {
                account: Box::new(self.summary(&daemon, account, language).await?),
            }),
        }
    }

    fn changes(&self) -> broadcast::Receiver<()> {
        self.changes.subscribe()
    }

    fn alerts(&self) -> broadcast::Receiver<QuotaAlert> {
        self.alerts.subscribe()
    }
}

/// What the account's Linux uses now, measured for this request (`instance.usage`).
async fn resources(
    daemon: &Arc<Daemon>,
    account: cm_chat_proto::InstanceId,
) -> Option<AccountResources> {
    let usage = crate::meters::get(
        daemon,
        UsageQuery {
            instance: account.to_string(),
            linux: false,
        },
    )
    .await
    .ok()?;
    Some(super::resources::of(&usage, Timestamp::now()))
}

/// Starts following the accounts for the phones, once the readings the daemon kept are loaded:
/// before then every limit told would look as if it were back.
pub(crate) fn follow(daemon: &Arc<Daemon>) {
    let accounts = Arc::clone(&daemon.remote_accounts);
    let _ = accounts.daemon.set(Arc::downgrade(daemon));
    let weak = Arc::downgrade(daemon);
    let shutdown = daemon.shutdown.clone();
    let mut events = daemon.events.subscribe();
    let mut usage = daemon.team.accounts_usage();
    let mut hosts = daemon.chat_hosts.signals();
    let mut codex = daemon.codex.changes();
    tokio::spawn(async move {
        let mut alerts = match weak.upgrade() {
            Some(daemon) => match daemon.store.call(|store| store.quota_alerts()).await {
                Ok(records) => Alerts::load(records),
                Err(error) => {
                    tracing::warn!(code = %error.code, "could not read the usage limits told");
                    Alerts::default()
                }
            },
            None => return,
        };
        let mut looked_at = accounts.look_at_usage(&weak, &mut alerts).await;
        loop {
            let next = weak.upgrade().and_then(|daemon| {
                // Since the last look, not since now: every event starts this wait again, and an
                // account's traffic is told each second, also right after a reset.
                let ends = [
                    daemon.team.usage_next_change(looked_at),
                    alerts.next_end(looked_at),
                ];
                let at = ends.into_iter().flatten().min()?;
                Some(tokio::time::Instant::now() + until_look(at, Timestamp::now()))
            });
            tokio::select! {
                () = shutdown.cancelled() => return,
                Ok(()) = usage.changed() => {
                    looked_at = accounts.look_at_usage(&weak, &mut alerts).await;
                    accounts.stir();
                }
                event = events.recv() => match event {
                    Ok(Event::InstanceRemoved(removed)) => {
                        alerts.forget(removed.id);
                        accounts.stir();
                    }
                    Ok(Event::RemoteChanged(status)) => {
                        let was = accounts
                            .is_keeping_awake
                            .swap(status.is_keeping_awake, Ordering::Relaxed);
                        if was != status.is_keeping_awake {
                            accounts.stir();
                        }
                    }
                    Ok(event) if is_shown(&event) => accounts.stir(),
                    Ok(_) => {}
                    Err(broadcast::error::RecvError::Lagged(_)) => accounts.stir(),
                    Err(broadcast::error::RecvError::Closed) => return,
                },
                signal = hosts.recv() => match signal {
                    Ok(HostSignal::Usage { instance, limits }) => {
                        let Some(daemon) = weak.upgrade() else { return };
                        tokio::spawn(async move {
                            let limits: Vec<SessionLimit<'_>> = limits
                                .iter()
                                .map(|limit| SessionLimit {
                                    kind: &limit.kind,
                                    percent_used: limit.percent_used,
                                    resets_at: limit.resets_at.as_deref(),
                                })
                                .collect();
                            daemon.team.observe_session_usage(instance, &limits).await;
                        });
                    }
                    Ok(HostSignal::Work) | Err(broadcast::error::RecvError::Lagged(_)) => {
                        accounts.stir();
                    }
                    Err(broadcast::error::RecvError::Closed) => return,
                },
                changed = codex.recv() => match changed {
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {
                        looked_at = accounts.look_at_usage(&weak, &mut alerts).await;
                        accounts.stir();
                    }
                    Err(broadcast::error::RecvError::Closed) => return,
                },
                () = until(next) => {
                    looked_at = accounts.look_at_usage(&weak, &mut alerts).await;
                    accounts.stir();
                }
            }
        }
    });
}

/// How long from `now` until the readings of a window that resets at `at` are looked at.
fn until_look(at: Timestamp, now: Timestamp) -> std::time::Duration {
    let wait = now.duration_until(at) + AFTER_RESET;
    wait.max(SignedDuration::ZERO).unsigned_abs()
}

async fn until(at: Option<tokio::time::Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// Events about what the overview shows.
fn is_shown(event: &Event) -> bool {
    matches!(
        event,
        Event::InstanceChanged(_)
            | Event::InstanceStatus(_)
            | Event::ProxyChanged(_)
            | Event::ProxyRemoved(_)
            | Event::ProxyHealth(_)
            | Event::AuthChanged(_)
            | Event::ChatHostChanged(_)
            | Event::ChatHostRemoved(_)
            | Event::LoginRequested(_)
            | Event::LoginFinished(_)
    )
}

impl DaemonAccounts {
    /// Looks at every account's usage against what was told, keeps what changed and tells it.
    /// The moment it was looked at.
    async fn look_at_usage(&self, daemon: &Weak<Daemon>, alerts: &mut Alerts) -> Timestamp {
        let Some(daemon) = daemon.upgrade() else {
            return Timestamp::now();
        };
        let Ok(instances) = daemon.store.call(|store| store.list_instances()).await else {
            tracing::warn!("could not read the accounts for their usage limits");
            return Timestamp::now();
        };
        for open in alerts.open() {
            if instances.iter().all(|instance| instance.id != open) {
                alerts.forget(open);
            }
        }
        let now = Timestamp::now();
        let mut records = Vec::new();
        let mut told = Vec::new();
        for instance in &instances {
            let (id, name) = (instance.id, instance.name.as_str());
            let windows = daemon.team.usage_of(id, now);
            let mut claude = alerts.observe(id, name, &windows, now);
            if !instance.has_claude {
                // It went, and what was told of it ends unsaid, as with Codex.
                claude.alerts.clear();
            }
            let codex = daemon.codex.quota(id);
            let codex = alerts.observe_codex(id, name, codex.as_ref(), now);
            for outcome in [claude, codex] {
                records.extend(outcome.records);
                told.extend(outcome.alerts);
            }
        }
        if records.is_empty() {
            return now;
        }
        let saved = daemon
            .store
            .call(move |store| {
                for record in &records {
                    store.save_quota_alert(record)?;
                }
                Ok(())
            })
            .await;
        if let Err(error) = saved {
            tracing::warn!(code = %error.code, "could not keep the usage limits told");
        }
        for alert in told {
            tracing::info!(account = %alert.account, kind = %alert.kind, event = ?alert.event, "an account's usage limit changed");
            let _ = self.alerts.send(alert);
        }
        now
    }
}

#[cfg(test)]
mod tests {
    use cm_model::{InstanceId, LoginRequestId};
    use cm_proto::{LoginFinished, LoginOutcome, LoginRequest};

    use super::*;

    #[test]
    fn a_reset_is_looked_at_a_second_later_also_when_that_wait_begins_again() {
        let at = |millis| Timestamp::from_millisecond(millis).expect("a time");
        let waits = |now| until_look(at(10_000), at(now)).as_millis();
        assert_eq!(waits(4_000), 7_000);
        // Begun again in the second between: the look is still to come.
        assert_eq!(waits(10_400), 600);
        assert_eq!(waits(12_000), 0);
    }

    #[test]
    fn a_sign_in_asked_for_or_ended_wakes_the_watchers() {
        let instance = InstanceId::generate();
        let request_id = LoginRequestId::generate();
        assert!(is_shown(&Event::LoginRequested(LoginRequest {
            request_id,
            instance,
            url: "https://claude.ai/oauth/authorize".to_owned(),
            created_at: Timestamp::UNIX_EPOCH,
            browser: None,
        })));
        assert!(is_shown(&Event::LoginFinished(LoginFinished {
            request_id,
            instance,
            outcome: LoginOutcome::Dismissed,
        })));
    }
}
