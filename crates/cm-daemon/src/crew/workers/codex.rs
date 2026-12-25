//! An account's Codex as a worker: what its usage says, and what keeps it from working, both as
//! the account's own Codex was last read (`crate::codex`). None of it goes into the accounts'
//! usage book, which is Claude's: a limit of one never rests the other.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cm_model::{InstanceId, Provider};
use cm_proto::{
    CodexQuota, CodexQuotaWindow, CodexSetup, CodexSignIn, CodexStatus, CodexWindowKind,
    CrewGoalState, CrewProblem, CrewTaskState, CrewWaitReason, ErrorCode, TeamMemberRef,
    TeamQuotaReading, TeamQuotaSource, TeamQuotaWindow,
};
use jiff::{SignedDuration, Timestamp};
use tokio::sync::broadcast;

use super::Stood;
use crate::codex::CodexAccounts;
use crate::crew::{Crew, State};
use crate::team::quota::book::nearly_full_at;

/// How long a reading counts that says no reset, as Claude's do.
const UNDATED: SignedDuration = SignedDuration::from_mins(30);

/// What the crew asks of the accounts' Codex.
pub(in crate::crew) struct Codex {
    accounts: Arc<dyn CodexAccounts>,
    /// When each was told to go on against what was read before (`crew.endRest`).
    lifted: Mutex<HashMap<InstanceId, Timestamp>>,
}

impl Codex {
    pub(in crate::crew) fn new(accounts: Arc<dyn CodexAccounts>) -> Self {
        Self {
            accounts,
            lifted: Mutex::default(),
        }
    }

    fn lifted(&self) -> MutexGuard<'_, HashMap<InstanceId, Timestamp>> {
        self.lifted.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Each account whose sign-in or usage changed.
    pub(super) fn changes(&self) -> broadcast::Receiver<InstanceId> {
        self.accounts.changes()
    }

    /// What its latest reading says at `now`. Asks nothing of anybody.
    pub(super) fn stood(&self, account: InstanceId, now: Timestamp) -> Stood {
        let lifted = self.lifted().get(&account).copied();
        let quota = self.accounts.quota(account);
        quota
            .map(|quota| stood(&quota, lifted, now))
            .unwrap_or_default()
    }

    /// What was read so far of what holds it back counts no more.
    pub(super) fn lift(&self, account: InstanceId) {
        self.lifted().insert(account, Timestamp::now());
    }

    /// What keeps it from working, as last seen; what nobody read yet keeps it from nothing.
    pub(super) fn problem(&self, account: InstanceId) -> Option<CrewProblem> {
        problem(self.accounts.status(account).as_ref())
    }

    /// OpenAI refused its sign-in: it is read again soon.
    pub(super) fn doubt(&self, account: InstanceId) {
        self.accounts.doubt_sign_in(account);
    }
}

impl Crew {
    /// What the readings of `account`'s Codex say, each window with when it runs out at the rate
    /// it is used.
    pub(super) fn codex_stood(&self, account: InstanceId, now: Timestamp) -> Stood {
        let mut stood = self.codex.stood(account, now);
        let worker = TeamMemberRef::Codex(account);
        self.team.forecast_windows(&worker, &mut stood.windows, now);
        stood
    }

    /// Has the usage of each account whose Codex is at work, or waits for it, read now and then
    /// while its Linux runs, and of those its work goes on with by itself. Of no other: their
    /// Codex rests while nobody needs it.
    pub(super) fn keep_codex_read(&self) {
        let needed = self.state().codex_at_work();
        for account in needed {
            self.codex.accounts.need_quota(account);
        }
    }
}

impl State {
    fn codex_at_work(&self) -> HashSet<InstanceId> {
        let of = |worker: &TeamMemberRef| match worker {
            TeamMemberRef::Codex(account) => Some(*account),
            TeamMemberRef::Account(_) | TeamMemberRef::Agent(_) | TeamMemberRef::Unknown => None,
        };
        let tasks = self.tasks.values().filter(|task| match task.state {
            CrewTaskState::Working => true,
            CrewTaskState::Waiting => task.live.wait.as_ref().is_some_and(|wait| {
                matches!(wait.reason, CrewWaitReason::Resting | CrewWaitReason::Quota)
            }),
            _ => false,
        });
        let goals = self.goals.values().filter(|goal| {
            matches!(goal.state, CrewGoalState::Running | CrewGoalState::Waiting)
                && !goal.is_archived
        });
        let mut found: HashSet<InstanceId> = tasks
            .filter_map(|task| of(&task.worker))
            .chain(goals.filter_map(|goal| of(goal.lead.as_ref()?)))
            .collect();
        for project in &self.projects {
            if !project.switches_accounts(Provider::Codex) {
                continue;
            }
            let cards = project.view.members.iter();
            let accounts: HashSet<InstanceId> = cards.filter_map(|card| of(&card.worker)).collect();
            if !accounts.is_disjoint(&found) {
                found.extend(accounts);
            }
        }
        found
    }
}

/// Until when `quota` says that a limit is used up, where it says an end.
pub(in crate::crew) fn limited_until(quota: &CodexQuota, now: Timestamp) -> Option<Timestamp> {
    stood(quota, None, now).limited.flatten()
}

fn stood(quota: &CodexQuota, lifted: Option<Timestamp>, now: Timestamp) -> Stood {
    let Some(read_at) = quota.read_at else {
        return Stood::default();
    };
    let is_undated_current = read_at + UNDATED > now;
    let is_lifted = lifted.is_some_and(|at| at >= read_at);
    let is_full = |window: &CodexQuotaWindow| quota.is_reached && window.percent >= 100;
    let current = quota
        .windows
        .iter()
        .filter(|window| window.resets_at.map_or(is_undated_current, |at| at > now));
    let mut limits = Vec::new();
    let mut windows = Vec::new();
    for window in current {
        let class = match window.kind {
            CodexWindowKind::FiveHour => TeamQuotaWindow::FiveHour,
            CodexWindowKind::Weekly | CodexWindowKind::Other => TeamQuotaWindow::Weekly,
        };
        // Full, and Codex works on: credits carry it.
        let is_limited = is_full(window);
        let is_forgiven = is_lifted && (is_limited || window.percent >= nearly_full_at(class));
        if is_limited && !is_forgiven {
            limits.push(window.resets_at);
        }
        windows.push(TeamQuotaReading {
            window: class,
            minutes: window.minutes,
            name: None,
            source: Some(TeamQuotaSource::AgentCommand),
            used_percent: (!is_forgiven).then_some(window.percent),
            resets_at: window.resets_at,
            is_limited: is_limited && !is_forgiven,
            is_stale: false,
            observed_at: read_at,
            runs_out_at: None,
        });
    }
    // What the company or the workspace allows is of no window: nobody says when that is over.
    let is_of_no_window =
        quota.is_workspace_limit || (quota.is_reached && !quota.windows.iter().any(is_full));
    if is_of_no_window && is_undated_current && !is_lifted {
        limits.push(None);
    }
    let limited = (!limits.is_empty()).then(|| {
        let ends: Option<Vec<Timestamp>> = limits.into_iter().collect();
        ends.and_then(|ends| ends.into_iter().max())
    });
    Stood { windows, limited }
}

fn problem(status: Option<&CodexStatus>) -> Option<CrewProblem> {
    let Some(status) = status else {
        // It was taken out of the account.
        return Some(CrewProblem::ProgramMissing);
    };
    if let CodexSetup::Failed { error } = &status.setup {
        return Some(if error.code == ErrorCode::CodexNotInstalled {
            CrewProblem::ProgramMissing
        } else {
            CrewProblem::CannotStart
        });
    }
    matches!(
        status.sign_in,
        CodexSignIn::SignedOut | CodexSignIn::LeftBehind | CodexSignIn::Ended { .. }
    )
    .then_some(CrewProblem::SignedOut)
}

#[cfg(test)]
mod tests {
    use cm_proto::ApiError;
    use pretty_assertions::assert_eq;

    use super::*;

    const HOUR: SignedDuration = SignedDuration::from_hours(1);

    fn now() -> Timestamp {
        "2026-12-05T08:00:00Z".parse().unwrap()
    }

    fn window(minutes: u32, percent: u8, resets_at: Option<Timestamp>) -> CodexQuotaWindow {
        CodexQuotaWindow {
            kind: CodexWindowKind::of(Some(minutes)),
            percent,
            resets_at,
            minutes: Some(minutes),
        }
    }

    fn quota(windows: Vec<CodexQuotaWindow>, is_reached: bool, read_at: Timestamp) -> CodexQuota {
        CodexQuota {
            windows,
            is_reached,
            is_workspace_limit: false,
            plan: None,
            read_at: Some(read_at),
        }
    }

    fn shares(stood: &Stood) -> Vec<(TeamQuotaWindow, Option<u8>, bool)> {
        let windows = stood.windows.iter();
        windows
            .map(|reading| (reading.window, reading.used_percent, reading.is_limited))
            .collect()
    }

    #[test]
    fn a_full_window_limits_it_until_the_last_of_them_resets() {
        use TeamQuotaWindow::{FiveHour, Weekly};
        let (soon, late) = (now() + HOUR, now() + HOUR * 50);
        let both = |five: u8, week: u8| {
            vec![
                window(300, five, Some(soon)),
                window(10_080, week, Some(late)),
            ]
        };
        let free = stood(&quota(both(40, 91), false, now()), None, now());
        assert_eq!(
            shares(&free),
            [(FiveHour, Some(40), false), (Weekly, Some(91), false)]
        );
        assert_eq!(free.limited, None);
        let one = stood(&quota(both(100, 91), true, now()), None, now());
        assert_eq!(one.limited, Some(Some(soon)));
        assert_eq!(
            shares(&one),
            [(FiveHour, Some(100), true), (Weekly, Some(91), false)]
        );
        let two = stood(&quota(both(100, 100), true, now()), None, now());
        assert_eq!(two.limited, Some(Some(late)));
        // Once the window started afresh, what was read of it says nothing.
        let later = stood(&quota(both(100, 91), true, now()), None, soon);
        assert_eq!(later.limited, None);
        assert_eq!(shares(&later), [(Weekly, Some(91), false)]);
    }

    #[test]
    fn credits_carry_it_past_a_full_window() {
        let windows = vec![window(300, 100, Some(now() + HOUR))];
        let stood = stood(&quota(windows, false, now()), None, now());
        assert_eq!(stood.limited, None);
        assert_eq!(stood.windows[0].used_percent, Some(100));
    }

    #[test]
    fn what_names_no_reset_counts_for_half_an_hour() {
        let workspace = quota(
            vec![window(300, 20, Some(now() + HOUR))],
            true,
            now() - SignedDuration::from_mins(29),
        );
        assert_eq!(stood(&workspace, None, now()).limited, Some(None));
        let later = now() + SignedDuration::from_mins(2);
        assert_eq!(stood(&workspace, None, later).limited, None);
        let undated = quota(vec![window(300, 100, None)], true, now());
        assert_eq!(stood(&undated, None, now()).limited, Some(None));
        let later = stood(&undated, None, now() + UNDATED);
        assert_eq!((later.limited, later.windows.len()), (None, 0));
    }

    #[test]
    fn what_the_workspace_allows_outlasts_a_full_window() {
        let full = quota(vec![window(300, 100, Some(now() + HOUR))], true, now());
        assert_eq!(stood(&full, None, now()).limited, Some(Some(now() + HOUR)));
        let capped = CodexQuota {
            is_workspace_limit: true,
            ..full
        };
        assert_eq!(stood(&capped, None, now()).limited, Some(None));
        assert_eq!(limited_until(&capped, now()), None);
    }

    #[test]
    fn what_was_lifted_reads_as_unread_until_it_is_read_again() {
        let windows = || {
            vec![
                window(300, 100, Some(now() + HOUR)),
                window(10_080, 40, Some(now() + HOUR * 50)),
            ]
        };
        let old = quota(windows(), true, now() - HOUR);
        let lifted = stood(&old, Some(now()), now());
        assert_eq!(lifted.limited, None);
        let shares: Vec<_> = lifted.windows.iter().map(|one| one.used_percent).collect();
        assert_eq!(shares, [None, Some(40)]);
        let again = quota(windows(), true, now() + SignedDuration::from_secs(1));
        assert_eq!(
            stood(&again, Some(now()), now() + SignedDuration::from_secs(2)).limited,
            Some(Some(now() + HOUR))
        );
    }

    #[test]
    fn what_is_known_of_it_says_whether_it_can_work() {
        let status = |setup: CodexSetup, sign_in: CodexSignIn| CodexStatus {
            setup,
            version: None,
            sign_in,
            signing_in: None,
        };
        let failed = |code: ErrorCode| CodexSetup::Failed {
            error: ApiError::new(code, "no"),
        };
        let signed_in = CodexSignIn::SignedIn {
            email: None,
            plan: None,
            is_key: false,
        };
        assert_eq!(problem(None), Some(CrewProblem::ProgramMissing));
        for (known, expected) in [
            (status(CodexSetup::Waiting, CodexSignIn::Unread), None),
            (status(CodexSetup::Ready, signed_in.clone()), None),
            (
                status(CodexSetup::Ready, CodexSignIn::SignedOut),
                Some(CrewProblem::SignedOut),
            ),
            (
                status(CodexSetup::Ready, CodexSignIn::Ended { email: None }),
                Some(CrewProblem::SignedOut),
            ),
            (
                status(CodexSetup::Waiting, CodexSignIn::LeftBehind),
                Some(CrewProblem::SignedOut),
            ),
            (
                status(failed(ErrorCode::CodexNotInstalled), signed_in.clone()),
                Some(CrewProblem::ProgramMissing),
            ),
            (
                status(failed(ErrorCode::CodexSettingsBroken), signed_in),
                Some(CrewProblem::CannotStart),
            ),
        ] {
            assert_eq!(problem(Some(&known)), expected, "{known:?}");
        }
    }
}
