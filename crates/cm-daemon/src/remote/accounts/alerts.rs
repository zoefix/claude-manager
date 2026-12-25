//! When the phones and the desk hear that an account reached a usage limit, and that it is back:
//! once each, per account and window, across restarts (the database keeps what was told). A limit
//! is reached while a current reading of its window says so; it is back once no current reading
//! does, because the window reset or a later reading has room. A limit first heard of long after
//! it was read is kept without a notification, so that its end is still told.
//!
//! Each provider's limits stand apart: a reading of one says nothing of another's.

use std::collections::BTreeMap;

use cm_model::{InstanceId, Provider};
use cm_proto::{CodexQuota, CodexQuotaWindow, CodexWindowKind};
use cm_remote::api::{
    CODEX_FIVE_HOUR, CODEX_OTHER, CODEX_WEEKLY, CODEX_WORKSPACE, QuotaSpan, is_quota_kind,
};
use cm_store::QuotaAlertRecord;
use jiff::{SignedDuration, Timestamp};

use crate::team::UsageWindow;

/// A reached limit read longer ago than this is not news any more.
const FRESH: SignedDuration = SignedDuration::from_hours(1);
/// The plain name of [`CODEX_WORKSPACE`]: what the company or the workspace lets its people use, a
/// limit without an end that anybody says.
pub(crate) const WORKSPACE: &str = "workspace";

/// What is told about one account's window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct QuotaAlert {
    pub(crate) account: InstanceId,
    /// The account's name, as the notification's title.
    pub(crate) name: String,
    /// The window as the phones' contract names it: Claude's as Claude Code does, another
    /// provider's with whose it is ([`whose`]).
    pub(crate) kind: String,
    pub(crate) event: AlertEvent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AlertEvent {
    /// Reached, until then.
    Reached {
        until: Timestamp,
    },
    /// Reached, and nobody says until when.
    ReachedUndated,
    Restored,
}

impl AlertEvent {
    /// When what was reached is over, where that is known.
    pub(crate) fn until(self) -> Option<Timestamp> {
        match self {
            Self::Reached { until } => Some(until),
            Self::ReachedUndated | Self::Restored => None,
        }
    }
}

/// Whose window `kind` is, and that window's plain name: Claude Code's, or `other` for one of
/// another length.
pub(crate) fn whose(kind: &str) -> (Provider, &str) {
    let name = match kind {
        CODEX_FIVE_HOUR => "five_hour",
        CODEX_WEEKLY => "seven_day",
        CODEX_OTHER => "other",
        CODEX_WORKSPACE => WORKSPACE,
        claudes => return (Provider::Claude, claudes),
    };
    (Provider::Codex, name)
}

/// `window` of Codex's as the phones' contract names it.
pub(super) fn codex_kind(window: CodexWindowKind) -> &'static str {
    match window {
        CodexWindowKind::FiveHour => CODEX_FIVE_HOUR,
        CodexWindowKind::Weekly => CODEX_WEEKLY,
        CodexWindowKind::Other => CODEX_OTHER,
    }
}

/// What was told, by account and window.
#[derive(Debug, Default)]
pub(super) struct Alerts {
    told: BTreeMap<(InstanceId, String), QuotaAlertRecord>,
}

/// What one look at an account's windows came to: the records to keep, and what to tell.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Outcome {
    pub(super) records: Vec<QuotaAlertRecord>,
    pub(super) alerts: Vec<QuotaAlert>,
}

/// A limit that is reached now.
#[derive(Debug)]
struct Limited {
    kind: String,
    until: Option<Timestamp>,
    observed_at: Timestamp,
}

impl Alerts {
    pub(super) fn load(records: Vec<QuotaAlertRecord>) -> Self {
        Self {
            told: records
                .into_iter()
                .map(|record| ((record.instance, record.kind.clone()), record))
                .collect(),
        }
    }

    pub(super) fn forget(&mut self, account: InstanceId) {
        self.told.retain(|(told, _), _| *told != account);
    }

    /// The accounts with a limit told and not yet back.
    pub(super) fn open(&self) -> Vec<InstanceId> {
        let mut open: Vec<InstanceId> = self
            .told
            .values()
            .filter(|record| record.restored_at.is_none())
            .map(|record| record.instance)
            .collect();
        open.dedup();
        open
    }

    /// When the next of Codex's limits told ends, after `now`. Those of Claude's end with the
    /// readings `crate::team` keeps.
    pub(super) fn next_end(&self, now: Timestamp) -> Option<Timestamp> {
        self.told
            .values()
            .filter(|record| record.restored_at.is_none())
            .filter(|record| whose(&record.kind).0 == Provider::Codex)
            .filter_map(|record| record.until)
            .filter(|until| *until > now)
            .min()
    }

    /// What `windows`, the usage of the account's Claude now, mean against what was told. The
    /// caller keeps the records before it tells anyone: a crash in between loses a notification
    /// rather than repeating one.
    pub(super) fn observe(
        &mut self,
        account: InstanceId,
        name: &str,
        windows: &[UsageWindow],
        now: Timestamp,
    ) -> Outcome {
        let limited: Vec<Limited> = windows
            .iter()
            .filter(|window| window.is_limited && is_alerted(&window.kind))
            .map(|window| Limited {
                kind: window.kind.clone(),
                until: Some(window.limited_until),
                observed_at: window.observed_at,
            })
            .collect();
        self.compare(Provider::Claude, account, name, &limited, now)
    }

    /// The same of what the account's Codex said last; `None` while nothing is known of it, as
    /// when nobody or somebody else is signed in: what was told before ends unsaid then.
    pub(super) fn observe_codex(
        &mut self,
        account: InstanceId,
        name: &str,
        quota: Option<&CodexQuota>,
        now: Timestamp,
    ) -> Outcome {
        let limited = quota.map(|quota| self.limits_of(account, quota, now));
        let mut outcome = self.compare(
            Provider::Codex,
            account,
            name,
            &limited.unwrap_or_default(),
            now,
        );
        if quota.is_none() {
            outcome.alerts.clear();
        }
        outcome
    }

    /// The limits that hold by `quota`, which may have been read long ago.
    fn limits_of(&self, account: InstanceId, quota: &CodexQuota, now: Timestamp) -> Vec<Limited> {
        let observed_at = quota.read_at.unwrap_or(now);
        let mut limited = Vec::new();
        if quota.is_workspace_limit {
            limited.push(Limited {
                kind: CODEX_WORKSPACE.to_owned(),
                until: None,
                observed_at,
            });
        }
        let is_full = |window: &&CodexQuotaWindow| quota.is_reached && window.percent >= 100;
        for window in quota.windows.iter().filter(is_full) {
            let kind = codex_kind(window.kind).to_owned();
            let told = self
                .told
                .get(&(account, kind.clone()))
                .filter(|record| record.restored_at.is_none());
            if quota.is_workspace_limit && told.is_none() {
                // That one is what was reached.
                continue;
            }
            // One that does not say when it ends is over by then, or is the one already told.
            let until = window.resets_at.or(told.and_then(|record| record.until));
            let Some(until) = until.filter(|until| *until > now) else {
                continue;
            };
            if let Some(same) = limited.iter_mut().find(|limit| limit.kind == kind) {
                same.until = same.until.max(Some(until));
                continue;
            }
            limited.push(Limited {
                kind,
                until: Some(until),
                observed_at,
            });
        }
        limited
    }

    /// Of `provider`'s limits in the account `limited` are all that hold now.
    fn compare(
        &mut self,
        provider: Provider,
        account: InstanceId,
        name: &str,
        limited: &[Limited],
        now: Timestamp,
    ) -> Outcome {
        let mut outcome = Outcome::default();
        for Limited {
            kind,
            until,
            observed_at,
        } in limited
        {
            let key = (account, kind.clone());
            match self.told.get_mut(&key) {
                Some(record) if record.restored_at.is_none() => {
                    if record.until != *until {
                        record.until = *until;
                        outcome.records.push(record.clone());
                    }
                }
                _ => {
                    let record = QuotaAlertRecord {
                        instance: account,
                        kind: kind.clone(),
                        reached_at: now,
                        until: *until,
                        restored_at: None,
                    };
                    if *observed_at + FRESH >= now {
                        outcome.alerts.push(QuotaAlert {
                            account,
                            name: name.to_owned(),
                            kind: kind.clone(),
                            event: until.map_or(AlertEvent::ReachedUndated, |until| {
                                AlertEvent::Reached { until }
                            }),
                        });
                    }
                    outcome.records.push(record.clone());
                    self.told.insert(key, record);
                }
            }
        }
        for ((told, kind), record) in &mut self.told {
            let is_looked_at = *told == account && whose(kind).0 == provider;
            let is_still = limited.iter().any(|limit| limit.kind == *kind);
            if !is_looked_at || record.restored_at.is_some() || is_still {
                continue;
            }
            record.restored_at = Some(now);
            outcome.records.push(record.clone());
            outcome.alerts.push(QuotaAlert {
                account,
                name: name.to_owned(),
                kind: kind.clone(),
                event: AlertEvent::Restored,
            });
        }
        outcome
    }
}

/// Windows the phones hear of: the subscription's, by Claude Code's plain names.
fn is_alerted(kind: &str) -> bool {
    is_quota_kind(kind) && QuotaSpan::of_kind(kind) != QuotaSpan::Unknown
}

#[cfg(test)]
#[path = "alerts_tests.rs"]
mod tests;
