//! Whether a sign-in is so close to its limit that nothing new starts on it (`docs/crew.md`), and
//! whether one has what a new task needs.

use jiff::Timestamp;

use super::SignIn;
use crate::crew::board::Task;
use crate::crew::news::UsedUp;
use crate::crew::{Crew, State};

impl State {
    /// `Some` while a new start of the task is held for its sign-in's usage: until when, as
    /// far as known. A task that started before goes on.
    pub(in crate::crew) fn quota_hold(&self, task: &Task) -> Option<Option<Timestamp>> {
        if task.started_at.is_some() {
            return None;
        }
        self.capacity.quota.of(&self.sign_in(task))
    }
}

impl Crew {
    /// Whether the usage of its sign-in keeps the task from starting.
    pub(in crate::crew) fn used_up(
        &self,
        state: &State,
        task: &Task,
        now: Timestamp,
    ) -> Option<UsedUp> {
        if self.limit_of(state, &state.sign_in(task), now).is_some() {
            return Some(UsedUp::AtLimit);
        }
        state.quota_hold(task).map(|_| UsedUp::Nearly)
    }

    /// Whether nothing known keeps a new task on `sign_in` from starting: it works, neither rests
    /// nor is held.
    pub(in crate::crew) fn takes_new(
        &self,
        state: &State,
        sign_in: &SignIn,
        now: Timestamp,
    ) -> bool {
        self.rest_of(state, sign_in, now).is_none()
            && self.sign_in_problem(sign_in).is_none()
            && state.capacity.quota.of(sign_in).is_none()
    }
}
