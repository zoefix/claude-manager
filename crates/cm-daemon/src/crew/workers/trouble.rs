//! A worker that cannot work, as a pilot reads it: since when, when it is tried again, whether it
//! comes back by itself; and a pilot's `wake` of one whose organization's settings did not load
//! (`docs/crew.md`〈失敗〉).

use std::time::Duration;

use cm_proto::{CrewProblem, TeamMemberRef};
use jiff::{SignedDuration, Timestamp};
use tokio::time::Instant;

use super::sign_in::is_persons;
use super::{Kind, SignIn};
use crate::crew::{Crew, State};

/// A pilot's `wake` has a worker whose organization's settings did not load tried again at
/// most this often.
pub(in crate::crew) const RETRY_EVERY: Duration = Duration::from_secs(5 * 60);

/// Whether a worker that cannot work comes back by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::crew) enum Recovers {
    /// It is checked again, later each time, and goes on once a check passes.
    ByItself,
    /// No check sees whether its organization's settings load now: one of its tasks tries
    /// again, later each time, and the person was told.
    MaybeByItself,
    /// Only the person ends it; it is checked again, later each time.
    NeedsPerson,
}

/// How a worker that cannot work stands.
#[derive(Debug, Clone)]
pub(in crate::crew) struct Trouble {
    /// What the problem said, in plain words.
    pub(in crate::crew) detail: String,
    pub(in crate::crew) since: Timestamp,
    /// When it is checked or tried again; none while one of its tasks tries now.
    pub(in crate::crew) next_try: Option<Timestamp>,
    pub(in crate::crew) recovers: Recovers,
}

/// How `sign_in`'s worker stands while it cannot work; none while it can, or only rests.
pub(in crate::crew) fn trouble(state: &State, sign_in: &SignIn) -> Option<Trouble> {
    let found = state.workers.get(&sign_in.base())?;
    let Kind::Unavailable {
        problem,
        since,
        check_at,
        is_trying,
        ..
    } = found.kind
    else {
        return None;
    };
    let recovers = match problem {
        CrewProblem::OrgSettings => Recovers::MaybeByItself,
        problem if is_persons(problem) => Recovers::NeedsPerson,
        _ => Recovers::ByItself,
    };
    let next_try = if is_trying {
        None
    } else {
        let left = check_at.saturating_duration_since(Instant::now());
        let left = SignedDuration::try_from(left).unwrap_or(SignedDuration::ZERO);
        Timestamp::now().checked_add(left).ok()
    };
    Some(Trouble {
        detail: found.detail.clone(),
        since,
        next_try,
        recovers,
    })
}

impl Crew {
    /// A worker whose organization's settings did not load is checked at once, so that one of
    /// its tasks tries: `None` when nothing like that holds it, `Some(false)` when a wake had it
    /// tried less than [`RETRY_EVERY`] ago.
    pub(super) fn retry_settings(&self, worker: &TeamMemberRef) -> Option<bool> {
        let mut state = self.state();
        let held: Vec<&mut Instant> = state
            .workers
            .iter_mut()
            .filter(|(sign_in, _)| sign_in.worker == *worker)
            .filter_map(|(_, found)| match &mut found.kind {
                Kind::Unavailable {
                    problem: CrewProblem::OrgSettings,
                    is_trying: false,
                    check_at,
                    ..
                } => Some(check_at),
                _ => None,
            })
            .collect();
        if held.is_empty() {
            return None;
        }
        if !self
            .limits
            .once_in(&format!("retry {}", worker.key()), RETRY_EVERY)
        {
            return Some(false);
        }
        let now = Instant::now();
        for check_at in held {
            *check_at = now;
        }
        Some(true)
    }
}
