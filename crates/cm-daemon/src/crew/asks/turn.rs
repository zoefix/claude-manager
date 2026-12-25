//! What the leads' conversations do just now: a card waiting in one badges its goal, and this
//! computer stays awake while any lead or member works.

use std::sync::PoisonError;

use cm_proto::{CrewGoalState, CrewTaskState, TeamMemberRef};
use jiff::Timestamp;

use crate::crew::Crew;

impl Crew {
    /// The goal's lead is in a turn (`is_on`) or not, with a card waiting in its conversation
    /// since `card_since`.
    pub(in crate::crew) fn lead_turn(
        &self,
        goal: &str,
        is_on: bool,
        card_since: Option<Timestamp>,
    ) {
        let is_turn_changed = {
            let mut on_turn = self
                .asks
                .on_turn
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if is_on {
                on_turn.insert(goal.to_owned())
            } else {
                on_turn.remove(goal)
            }
        };
        let is_card_changed = self.state().goals.get_mut(goal).is_some_and(|found| {
            let is_changed = found.card_since != card_since;
            found.card_since = card_since;
            is_changed
        });
        if is_turn_changed || is_card_changed {
            self.publish_goal(goal);
        }
    }

    /// Whether the goal's lead is in a turn now.
    pub(crate) fn is_leading(&self, goal: &str) -> bool {
        self.asks
            .on_turn
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(goal)
    }

    /// The title of a goal that `worker` leads and is at: it starts there, is in a turn, or goes on
    /// by itself in a moment.
    pub(crate) fn goal_at_hand(&self, worker: &TeamMemberRef) -> Option<String> {
        let led = self.lead()?.leading(worker);
        led.into_iter().find_map(|id| {
            let (title, is_about_to) = {
                let state = self.state();
                let goal = state.goals.get(&id)?;
                let is_starting = goal.state == CrewGoalState::Starting;
                (goal.title.clone(), is_starting || goal.goes_on_at.is_some())
            };
            (is_about_to || self.is_leading(&id)).then_some(title)
        })
    }

    /// Whether a member works, a lead is in a turn, or a lead's job runs that started recently
    /// enough to keep this computer awake.
    pub(crate) fn is_busy(&self) -> bool {
        let is_leading = !self
            .asks
            .on_turn
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty();
        if is_leading {
            return true;
        }
        let goals: Vec<String> = {
            let state = self.state();
            if state
                .tasks
                .values()
                .any(|task| task.state == CrewTaskState::Working)
            {
                return true;
            }
            state.goals.keys().cloned().collect()
        };
        let now = Timestamp::now();
        goals
            .iter()
            .any(|goal| self.has_job_keeping_awake(goal, now))
    }
}
