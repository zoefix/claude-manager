//! Claude Code's first-time setup as clients see it: Linux's provisioning step, with the
//! installer's progress during the `claudeCode` step.
//!
//! A new step is reported at once. Progress alone is reported at most once a second, and while
//! the installer waits to try again, the seconds left count down once a second.

use std::time::Duration;

use cm_instance::{InstallProgress, Provisioning};
use cm_proto::SetupState;
use tokio::time::Instant;

use super::mapping;
use crate::runtime::CommandName;

/// The least time between two reports that differ only in progress.
const PROGRESS_INTERVAL: Duration = Duration::from_secs(1);

pub(super) struct SetupReport {
    /// Names the account in errors.
    account: CommandName,
    /// `None` while Linux is not ready.
    provisioning: Option<Provisioning>,
    progress: Option<InstallProgress>,
    /// When the installer tries again, while it waits to.
    retry_at: Option<Instant>,
    sent: Option<SetupState>,
    sent_at: Option<Instant>,
}

impl SetupReport {
    pub(super) fn new(account: CommandName) -> Self {
        Self {
            account,
            provisioning: None,
            progress: None,
            retry_at: None,
            sent: None,
            sent_at: None,
        }
    }

    /// Linux's provisioning, or `None` when Linux is not (or no longer) ready.
    pub(super) fn provisioning(&mut self, provisioning: Option<&Provisioning>) {
        if provisioning.is_none() {
            self.sent = None;
            self.sent_at = None;
        }
        self.provisioning = provisioning.cloned();
    }

    pub(super) fn progress(&mut self, progress: Option<InstallProgress>, now: Instant) {
        let is_new_wait = match (&self.progress, &progress) {
            (_, None) => false,
            (Some(previous), Some(next)) => {
                next.retry_in.is_some()
                    && (previous.retry_in.is_none() || previous.attempt != next.attempt)
            }
            (None, Some(next)) => next.retry_in.is_some(),
        };
        if is_new_wait {
            self.retry_at = progress
                .and_then(|progress| progress.retry_in)
                .map(|wait| now + wait);
        } else if progress.is_none_or(|progress| progress.retry_in.is_none()) {
            self.retry_at = None;
        }
        self.progress = progress;
    }

    /// What to report now, if anything changed and it is due.
    pub(super) fn due(&mut self, now: Instant) -> Option<SetupState> {
        let current = self.current(now)?;
        if self.sent.as_ref() == Some(&current) {
            return None;
        }
        let is_new_step = self
            .sent
            .as_ref()
            .is_none_or(|sent| without_progress(sent) != without_progress(&current));
        let is_progress_due = self
            .sent_at
            .is_none_or(|sent_at| now >= sent_at + PROGRESS_INTERVAL);
        if !is_new_step && !is_progress_due {
            return None;
        }
        self.sent = Some(current.clone());
        self.sent_at = Some(now);
        Some(current)
    }

    /// When to look again: a change waits out its second, and a countdown ticks each second.
    pub(super) fn next_check(&self, now: Instant) -> Option<Instant> {
        let sent_at = self.sent_at?;
        let is_waiting =
            self.current(now) != self.sent || self.retry_at.is_some_and(|retry_at| retry_at > now);
        is_waiting.then(|| sent_at + PROGRESS_INTERVAL)
    }

    fn current(&self, now: Instant) -> Option<SetupState> {
        let provisioning = self.provisioning.as_ref()?;
        let retry_left = self
            .retry_at
            .map(|retry_at| retry_at.saturating_duration_since(now));
        let progress = self
            .progress
            .as_ref()
            .map(|progress| mapping::install_progress(progress, retry_left));
        Some(mapping::setup(provisioning, progress, &self.account.get()))
    }
}

fn without_progress(state: &SetupState) -> SetupState {
    match state {
        SetupState::Running { step, .. } => SetupState::Running {
            step: *step,
            progress: None,
        },
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use cm_instance::ProvisionStep;
    use cm_proto::{SetupProgress, SetupStep};

    use super::*;

    fn downloading(attempt: u32, bytes: u64) -> InstallProgress {
        InstallProgress {
            attempt,
            bytes,
            bytes_per_second: 1000,
            retry_in: None,
            file: None,
        }
    }

    fn progress_of(state: &SetupState) -> Option<SetupProgress> {
        match state {
            SetupState::Running { progress, .. } => *progress,
            _ => None,
        }
    }

    #[test]
    fn steps_go_out_at_once_and_progress_once_a_second() {
        let start = Instant::now();
        let mut report = SetupReport::new("claude1".into());
        assert_eq!(report.due(start), None, "nothing before Linux is ready");
        report.provisioning(Some(&Provisioning::Running(ProvisionStep::ClaudeCode)));
        assert_eq!(
            report.due(start),
            Some(SetupState::Running {
                step: SetupStep::ClaudeCode,
                progress: None
            })
        );
        report.progress(Some(downloading(1, 10)), start);
        assert_eq!(report.due(start), None, "too soon after the last report");
        let later = start + Duration::from_millis(400);
        report.progress(Some(downloading(1, 20)), later);
        assert_eq!(report.due(later), None);
        assert_eq!(report.next_check(later), Some(start + PROGRESS_INTERVAL));
        let second = start + PROGRESS_INTERVAL;
        let sent = report.due(second).unwrap();
        assert_eq!(progress_of(&sent).unwrap().bytes, 20, "the newest wins");
        assert_eq!(report.next_check(second), None, "nothing waits");

        // A new step does not wait for its second.
        report.progress(None, second);
        report.provisioning(Some(&Provisioning::Done));
        assert_eq!(report.due(second), Some(SetupState::Done));
        report.provisioning(None);
        assert_eq!(report.due(second), None);
    }

    #[test]
    fn a_retry_counts_down_each_second() {
        let start = Instant::now();
        let mut report = SetupReport::new("claude1".into());
        report.provisioning(Some(&Provisioning::Running(ProvisionStep::ClaudeCode)));
        report.progress(Some(downloading(1, 5_000)), start);
        report.due(start);
        let stalled = start + Duration::from_secs(5);
        let waiting = InstallProgress {
            bytes_per_second: 0,
            retry_in: Some(Duration::from_secs(10)),
            ..downloading(1, 5_000)
        };
        report.progress(Some(waiting), stalled);
        let first = progress_of(&report.due(stalled).unwrap()).unwrap();
        assert_eq!(first.retry_in_seconds, Some(10));
        assert_eq!(first.bytes_per_second, 0);
        assert_eq!(
            report.next_check(stalled),
            Some(stalled + PROGRESS_INTERVAL)
        );
        // The same wait sent again keeps its deadline.
        report.progress(Some(waiting), stalled + Duration::from_millis(500));
        let tick = stalled + Duration::from_secs(3);
        let counted = progress_of(&report.due(tick).unwrap()).unwrap();
        assert_eq!(counted.retry_in_seconds, Some(7));

        let retried = stalled + Duration::from_secs(10);
        report.progress(Some(downloading(2, 0)), retried);
        let next = progress_of(&report.due(retried).unwrap()).unwrap();
        assert_eq!((next.attempt, next.retry_in_seconds), (2, None));
        assert_eq!(report.next_check(retried), None);
    }
}
