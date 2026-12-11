//! What the board may cost (〈防吵與預算〉): every turn it causes counts for its goal's hour; at
//! 20 the goal's board reaches 駕駛員 only for the rest of the hour, and 駕駛員 and the person
//! hear of it once.

use std::sync::Arc;

use cm_proto::{ApiError, CREW_BOARD_TURNS_PER_HOUR, CrewBoardBudget, CrewBoardMode};
use cm_store::CrewBoardHour;
use jiff::{SignedDuration, Timestamp};

use super::BoardNews;
use crate::crew::Crew;
use crate::crew::goals::goal_not_found;
use crate::crew::news::News;

const HOUR: SignedDuration = SignedDuration::from_hours(1);

/// The start of the hour `now` is in, on this computer's clock.
pub(super) fn hour_of(now: Timestamp) -> Timestamp {
    let zoned = now.to_zoned(jiff::tz::TimeZone::system());
    let rounded = zoned.round(
        jiff::ZonedRound::new()
            .smallest(jiff::Unit::Hour)
            .mode(jiff::RoundMode::Trunc),
    );
    match rounded {
        Ok(start) => start.timestamp(),
        Err(_) => {
            let seconds = now.as_second();
            Timestamp::from_second(seconds - seconds.rem_euclid(3600)).unwrap_or(now)
        }
    }
}

/// The hour as it stands at `now`: an hour that passed counts nothing.
pub(super) fn current(kept: Option<CrewBoardHour>, now: Timestamp) -> CrewBoardHour {
    let hour = hour_of(now);
    match kept {
        Some(kept) if kept.hour == hour => kept,
        _ => CrewBoardHour {
            hour,
            turns: 0,
            is_told: false,
        },
    }
}

impl Crew {
    pub(super) fn budget_of(&self, goal: &str) -> Result<CrewBoardBudget, ApiError> {
        let state = self.state();
        let found = state.goals.get(goal).ok_or_else(|| goal_not_found(goal))?;
        let mode = state
            .project(&found.project)
            .map_or(CrewBoardMode::On, |project| project.view.board);
        let hour = current(state.board.hours.get(goal).copied(), Timestamp::now());
        Ok(CrewBoardBudget {
            turns: hour.turns,
            limit: CREW_BOARD_TURNS_PER_HOUR,
            mode,
            braked_until: (hour.turns >= CREW_BOARD_TURNS_PER_HOUR)
                .then(|| hour.hour.checked_add(HOUR).ok())
                .flatten(),
        })
    }

    /// The board as it works in the goal now: the project's setting, `lead_only` while braked.
    pub(super) fn board_mode(&self, goal: &str) -> CrewBoardMode {
        match self.budget_of(goal) {
            Ok(budget) if budget.braked_until.is_some() && budget.mode.is_on() => {
                CrewBoardMode::LeadOnly
            }
            Ok(budget) => budget.mode,
            Err(_) => CrewBoardMode::Off,
        }
    }

    pub(super) fn is_braked(&self, goal: &str) -> bool {
        self.budget_of(goal)
            .is_ok_and(|budget| budget.braked_until.is_some())
    }

    /// Whether the board of the task's goal used its turns for this hour.
    pub(in crate::crew) fn is_board_braked_for(&self, task: &str) -> bool {
        let goal = self.state().tasks.get(task).map(|task| task.goal.clone());
        goal.is_some_and(|goal| self.is_braked(&goal))
    }

    /// The board made the task take a turn.
    pub(in crate::crew) async fn board_turn_of(self: &Arc<Self>, task: &str) {
        let goal = self.state().tasks.get(task).map(|task| task.goal.clone());
        if let Some(goal) = goal {
            self.board_turn(&goal).await;
        }
    }

    /// One more turn the board caused in the goal; the brake as it reaches the limit, told once.
    pub(super) async fn board_turn(self: &Arc<Self>, goal: &str) {
        let now = Timestamp::now();
        let hour = {
            let mut state = self.state();
            if !state.goals.contains_key(goal) {
                return;
            }
            let mut hour = current(state.board.hours.get(goal).copied(), now);
            hour.turns = hour.turns.saturating_add(1);
            state.board.hours.insert(goal.to_owned(), hour);
            hour
        };
        let is_braked = hour.turns >= CREW_BOARD_TURNS_PER_HOUR;
        let tells = is_braked && !hour.is_told;
        let kept = CrewBoardHour {
            is_told: hour.is_told || tells,
            ..hour
        };
        self.state().board.hours.insert(goal.to_owned(), kept);
        let wanted = goal.to_owned();
        let saved = self
            .store
            .call(move |store| store.set_crew_board_hour(&wanted, &kept))
            .await;
        if let Err(error) = saved {
            tracing::warn!(goal, code = %error.code, "could not keep the board's turns");
        }
        if tells {
            tracing::info!(goal, "the board used its turns for the hour");
            if let Ok(until) = hour.hour.checked_add(HOUR) {
                let news = BoardNews::Braked {
                    turns: hour.turns,
                    until,
                };
                self.tell(goal, News::Board { board: news }, false).await;
            }
        }
        self.publish_budget(goal);
    }

    /// Puts back what the goals' boards cost this hour.
    pub(super) async fn restore_hours(&self) -> Result<(), ApiError> {
        let goals: Vec<String> = self.state().goals.keys().cloned().collect();
        let hours = self
            .store
            .call(move |store| {
                goals
                    .into_iter()
                    .map(|goal| Ok((store.crew_board_hour(&goal)?, goal)))
                    .collect::<Result<Vec<_>, cm_store::StoreError>>()
            })
            .await?;
        let mut state = self.state();
        for (hour, goal) in hours {
            if let Some(hour) = hour {
                state.board.hours.insert(goal, hour);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_hour_that_passed_counts_nothing() {
        let now = Timestamp::from_second(1_800_000_000).unwrap();
        let start = hour_of(now);
        assert!(start <= now && now.duration_since(start) < HOUR);
        let kept = CrewBoardHour {
            hour: start,
            turns: 7,
            is_told: false,
        };
        assert_eq!(current(Some(kept), now).turns, 7);
        let later = now.checked_add(HOUR).unwrap();
        assert_eq!(current(Some(kept), later).turns, 0);
    }
}
