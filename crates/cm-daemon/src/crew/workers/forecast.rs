//! When a sign-in's windows run out at the rate they are used (`docs/crew.md`〈額度快用完〉),
//! and the 駕駛員's word once one runs out within the hour, before it resets.

use cm_proto::{CrewTaskState, TeamMemberRef, TeamQuotaReading, TeamQuotaWindow};
use jiff::{SignedDuration, Timestamp, Unit};

use super::SignIn;
use crate::crew::directory::is_next_account;
use crate::crew::news::News;
use crate::crew::{Crew, State};

/// A window running out this soon is told of.
const SOON: SignedDuration = SignedDuration::from_hours(1);

impl Crew {
    /// The windows of `sign_in` that run out before they reset at the rate they are used,
    /// soonest first; none for an account's second sign-in, whose readings come from its runs
    /// alone.
    pub(crate) fn forecasts_of(&self, sign_in: &SignIn, now: Timestamp) -> Vec<TeamQuotaReading> {
        if sign_in.is_second {
            return Vec::new();
        }
        if let TeamMemberRef::Codex(account) = &sign_in.worker {
            let mut windows = self.codex_stood(*account, now).windows;
            windows.retain(|reading| reading.runs_out_at.is_some());
            windows.sort_by_key(|reading| reading.runs_out_at);
            return windows;
        }
        self.team
            .forecasts(&sign_in.worker, sign_in.family.as_deref(), now)
    }

    /// Each goal that works with `sign_in` hears once per window and reset when one runs out
    /// within the hour: which of its members, when, and which cards have room. Its 駕駛員 is
    /// woken when the goal has work on the sign-in.
    pub(super) async fn warn_of_running_out(&self, sign_in: &SignIn, now: Timestamp) {
        for reading in self.forecasts_of(sign_in, now) {
            let Some(runs_out_at) = reading.runs_out_at.filter(|at| *at <= now + SOON) else {
                continue;
            };
            let window = window_word(&reading);
            let key = format!("quota-runs-out:{}:{window}", sign_in.key());
            let mark = self.quota_mark(key.clone()).await;
            if mark
                .and_then(|mark| mark.parse::<Timestamp>().ok())
                .is_some_and(|until| now < until)
            {
                continue;
            }
            let told: Vec<(String, News, bool)> = {
                let state = self.state();
                let Some(mut name) = state.worker_name(&sign_in.worker) else {
                    continue;
                };
                if let Some(family) = &sign_in.family {
                    name = format!("{name} ({family})");
                }
                state
                    .goals_using(sign_in)
                    .into_iter()
                    .map(|hears| {
                        let has_work = state.tasks.values().any(|task| {
                            task.goal == hears.goal
                                && matches!(
                                    task.state,
                                    CrewTaskState::Working | CrewTaskState::Waiting
                                )
                                && state.sign_in(task) == *sign_in
                        });
                        let news = News::QuotaRunsOut {
                            worker: name.clone(),
                            window: window.clone(),
                            runs_out_at: runs_out_at.round(Unit::Minute).unwrap_or(runs_out_at),
                            resets_at: reading.resets_at,
                            members: hears.members,
                            room: self.room_in(&state, &hears.goal, sign_in, now),
                            left_to_user: hears.left_to_user,
                        };
                        (hears.goal, news, has_work)
                    })
                    .collect()
            };
            if told.is_empty() {
                continue;
            }
            self.keep_quota_mark(key, reading.resets_at.unwrap_or(runs_out_at + SOON))
                .await;
            tracing::info!(worker = %sign_in.key(), "a worker's usage runs out within the hour");
            for (goal, news, has_work) in told {
                self.tell(&goal, news, has_work).await;
            }
        }
    }

    /// The cards of `goal`'s project that could take more now: free seats, and a sign-in other
    /// than `except` that works, neither rests nor is held, and does not run out within the
    /// hour. None of another account's of the same agent where work goes there only as the user
    /// says (`Project::left_to_user`).
    fn room_in(&self, state: &State, goal: &str, except: &SignIn, now: Timestamp) -> Vec<String> {
        let Some(project) = state
            .goals
            .get(goal)
            .and_then(|goal| state.project(&goal.project))
        else {
            return Vec::new();
        };
        let is_left_to_user = project.left_to_user(&except.worker).is_some();
        project
            .view
            .members
            .iter()
            .filter(|card| !card.is_lead && !card.is_held)
            .filter(|card| !is_left_to_user || !is_next_account(&except.worker, &card.worker))
            .filter(|card| {
                let busy = state
                    .tasks
                    .values()
                    .filter(|task| {
                        task.member.as_deref() == Some(&card.id)
                            && task.state == CrewTaskState::Working
                    })
                    .count();
                usize::try_from(card.seats).is_ok_and(|seats| busy < seats)
            })
            .filter(|card| {
                let sign_in = state.card_sign_in(card);
                sign_in != *except
                    && self.takes_new(state, &sign_in, now)
                    && self
                        .forecasts_of(&sign_in, now)
                        .iter()
                        .all(|reading| reading.runs_out_at.is_none_or(|at| at > now + SOON))
            })
            .map(|card| card.name.clone())
            .collect()
    }
}

/// The window as told: its length, and the model family a named one is of.
fn window_word(reading: &TeamQuotaReading) -> String {
    let word = match reading.window {
        TeamQuotaWindow::FiveHour => "5-hour",
        TeamQuotaWindow::Weekly => "weekly",
    };
    match &reading.name {
        Some(name) => format!("{name} {word}"),
        None => word.to_owned(),
    }
}
