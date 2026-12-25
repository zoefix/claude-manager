//! The accounts' usage: readings from what their sessions report, from the crew's runs, and
//! from `/usage` of the accounts on the crew's cards ([`probe`]). Kept in memory and in the
//! database across restarts; whoever follows [`UsageChanges`] hears when one changes.

pub(crate) mod book;
mod probe;
pub(crate) mod readings;
pub(super) mod scoped;
mod session;
mod trend;

use std::sync::PoisonError;

use cm_model::InstanceId;
use cm_proto::{TeamMemberRef, TeamQuotaReading};
use cm_store::TeamQuotaRecord;
use jiff::Timestamp;
use tokio::sync::watch;

pub(crate) use self::book::{QuotaBook, Reading, Standing};
pub(super) use self::probe::{Probes, usage_command};
pub(crate) use self::session::{SessionLimit, UsageWindow};
pub(crate) use self::trend::Trends;
use super::Team;

/// Tells whoever follows them that usage readings changed.
#[derive(Debug, Default)]
pub(super) struct UsageChanges {
    pub(super) accounts: watch::Sender<()>,
    pub(super) agents: watch::Sender<()>,
}

impl Team {
    /// Changes whenever an account's reading does.
    pub(crate) fn accounts_usage(&self) -> watch::Receiver<()> {
        self.usage.accounts.subscribe()
    }

    /// Changes whenever a reading of an agent on this computer does.
    pub(crate) fn agents_usage(&self) -> watch::Receiver<()> {
        self.usage.agents.subscribe()
    }

    /// Takes the readings the database kept, as the daemon starts, of the accounts that have
    /// Claude: an account's outlast it.
    pub(crate) async fn load_quota(&self) {
        let kept = self.store.call(|store| {
            let accounts = store.list_instances()?;
            let has_claude = |id: InstanceId| {
                let mut found = accounts.iter().filter(|account| account.id == id);
                found.any(|account| account.has_claude)
            };
            let mut records = store.team_quota()?;
            records.retain(|record| has_claude(record.instance));
            Ok(records)
        });
        let Ok(records) = kept.await else {
            tracing::warn!("could not read the accounts' usage readings");
            return;
        };
        let mut book = self.quota.lock().unwrap_or_else(PoisonError::into_inner);
        for record in records {
            book.observe(
                record.instance,
                &record.kind,
                Reading {
                    used_percent: record.used_percent,
                    resets_at: record.resets_at,
                    is_limited: record.is_limited,
                    observed_at: record.observed_at,
                },
            );
        }
    }

    /// What `account`'s usage means now, each window with when it runs out at the rate it is
    /// used.
    pub(crate) fn standing(&self, account: InstanceId) -> Standing {
        let now = Timestamp::now();
        let mut standing = self
            .quota
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .standing(account, now);
        self.forecast(&TeamMemberRef::Account(account), &mut standing.windows, now);
        standing
    }

    /// Notes `worker`'s windows as they read now, for when each runs out.
    pub(super) fn note_trends(&self, worker: &TeamMemberRef, windows: &[TeamQuotaReading]) {
        self.trends
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .note(&worker.key(), windows);
    }

    /// Says of each of `worker`'s `windows` when it runs out, as far as its readings tell.
    pub(super) fn forecast(
        &self,
        worker: &TeamMemberRef,
        windows: &mut [TeamQuotaReading],
        now: Timestamp,
    ) {
        let trends = self.trends.lock().unwrap_or_else(PoisonError::into_inner);
        let key = worker.key();
        for reading in windows {
            reading.runs_out_at = trends.runs_out(&key, reading, now);
        }
    }

    /// The windows that limit `worker` (in model family `family`, for an agent whose families
    /// each have their own usage) and run out before they reset at the rate they are used,
    /// soonest first.
    pub(crate) fn forecasts(
        &self,
        worker: &TeamMemberRef,
        family: Option<&str>,
        now: Timestamp,
    ) -> Vec<TeamQuotaReading> {
        let mut windows = match worker {
            TeamMemberRef::Account(account) => self
                .standing(*account)
                .windows
                .into_iter()
                .filter(|reading| reading.name.is_none())
                .collect(),
            TeamMemberRef::Agent(agent) => self.agent_limits(agent, family, now).windows,
            TeamMemberRef::Codex(_) | TeamMemberRef::Unknown => Vec::new(),
        };
        windows.retain(|reading| reading.runs_out_at.is_some());
        windows.sort_by_key(|reading| reading.runs_out_at);
        windows
    }

    /// Takes what `account`'s Claude Code said about its usage: kept and told.
    pub(super) async fn observe_quota(
        &self,
        account: InstanceId,
        readings: Vec<(String, Reading)>,
    ) {
        if readings.is_empty() {
            return;
        }
        let now = Timestamp::now();
        let (kept, before, after) = {
            let mut book = self.quota.lock().unwrap_or_else(PoisonError::into_inner);
            let before = book.standing(account, now);
            let kept: Vec<(String, Reading)> = readings
                .into_iter()
                .filter(|(kind, reading)| book.observe(account, kind, *reading))
                .collect();
            (kept, before, book.standing(account, now))
        };
        if kept.is_empty() {
            return;
        }
        self.note_trends(&TeamMemberRef::Account(account), &after.windows);
        self.save_readings(account, kept).await;
        self.usage.accounts.send_replace(());
        if before.state() != after.state() || before.limited != after.limited {
            tracing::info!(
                %account,
                state = ?after.state(),
                window = ?after.limited.map(|(window, _)| window),
                "an account's usage changed whether it takes tasks"
            );
        }
    }

    /// Has `account` try now despite a limit its readings say it is at, or close to: they read
    /// as not yet read until its Claude Code says again.
    pub(super) async fn lift_limit(&self, account: InstanceId) {
        let lifted = self
            .quota
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .lift(account, Timestamp::now());
        if lifted.is_empty() {
            return;
        }
        self.save_readings(account, lifted).await;
        self.usage.accounts.send_replace(());
    }

    async fn save_readings(&self, account: InstanceId, readings: Vec<(String, Reading)>) {
        let records: Vec<TeamQuotaRecord> = readings
            .into_iter()
            .map(|(kind, reading)| TeamQuotaRecord {
                instance: account,
                kind,
                used_percent: reading.used_percent,
                resets_at: reading.resets_at,
                is_limited: reading.is_limited,
                observed_at: reading.observed_at,
            })
            .collect();
        let saved = self
            .store
            .call(move |store| {
                for record in &records {
                    store.save_team_quota(record)?;
                }
                Ok(())
            })
            .await;
        if saved.is_err() {
            tracing::warn!(%account, "could not keep an account's usage reading");
        }
    }

    /// An account was deleted: its readings went with it in the database.
    pub(crate) fn forget_quota(&self, account: InstanceId) {
        self.quota
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .forget(account);
    }
}
