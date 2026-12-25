//! What 駕駛員 hears (`docs/crew.md`〈規則〉 7): a task that asks, is done or stopped, a member that
//! cannot work, a lineup decided, a pause. Kept until its conversation read it; what comes
//! within three seconds comes as one; what can wait comes at the project's pace ([`pace`]);
//! nothing 駕駛員 did itself comes back.

mod board_lines;
mod board_text;
mod handover;
mod kinds;
mod open;
mod pace;
mod tell;
#[cfg(test)]
mod tests;
pub(super) mod text;
mod verify_text;

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use cm_proto::DEFAULT_CREW_NEWS_MINUTES;
use jiff::Timestamp;
use tokio::time::Instant;

pub(in crate::crew) use self::kinds::{KeptWhy, MergedTask, News, Sent, UsedUp, VerifyStep};
use self::pace::{Last, Pace};

use super::Crew;
use super::board::record::from_json;
use super::lead_port::LeadNews;

/// News that come this close together are told as one.
const TOGETHER: Duration = Duration::from_secs(3);
/// Most news kept for one goal; the oldest go.
const MAX_KEPT: usize = 500;
/// Most news of one telling.
const MAX_TOLD: usize = 50;

struct Waiting {
    id: i64,
    news: News,
    wakes: bool,
    /// When it came.
    since: Instant,
}

/// News not read yet, by goal, when each goal's 駕駛員 is to be woken for them, and when its
/// news that can wait last went in.
#[derive(Default)]
pub(super) struct Desk {
    news: Mutex<HashMap<String, Vec<Waiting>>>,
    due: Mutex<HashMap<String, Instant>>,
    last: Mutex<HashMap<String, Last>>,
}

impl Desk {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Vec<Waiting>>> {
        self.news.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn last_of(&self, goal: &str) -> Last {
        let last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        last.get(goal).copied().unwrap_or_default()
    }
}

/// When news kept since `at` came, by the clock of this daemon.
fn came(at: Timestamp, (now, clock): (Instant, Timestamp)) -> Instant {
    let waited = Duration::try_from(clock.duration_since(at)).unwrap_or_default();
    now.checked_sub(waited).unwrap_or(now)
}

impl Crew {
    /// Reads the news an earlier daemon kept: what it held back goes in as soon as it can.
    pub(super) async fn load_news(&self) -> Result<(), cm_proto::ApiError> {
        let records = self.store.call(|store| store.crew_news(None)).await?;
        let now = (Instant::now(), Timestamp::now());
        let mut kept: HashMap<String, Vec<Waiting>> = HashMap::new();
        for record in records {
            if let Some(news) = from_json(&record.body) {
                kept.entry(record.goal).or_default().push(Waiting {
                    id: record.id,
                    news,
                    wakes: record.wakes,
                    since: came(record.at, now),
                });
            }
        }
        *self.news.lock() = kept;
        Ok(())
    }

    pub(super) async fn tell(&self, goal: &str, news: News, wakes: bool) {
        let record = news.record(goal, wakes);
        let id = match self
            .store
            .call(move |store| store.add_crew_news(&record))
            .await
        {
            Ok(id) => id,
            Err(error) => {
                tracing::warn!(goal, code = %error.code, "could not keep news for a lead");
                return;
            }
        };
        let dropped = {
            let mut desk = self.news.lock();
            let waiting = desk.entry(goal.to_owned()).or_default();
            let mut dropped = Vec::new();
            // A pause nobody heard of is over.
            if matches!(news, News::Paused { paused: false, .. }) {
                waiting.retain(|old| {
                    let is_over = matches!(old.news, News::Paused { paused: true, .. });
                    if is_over {
                        dropped.push(old.id);
                    }
                    !is_over
                });
            }
            waiting.push(Waiting {
                id,
                news,
                wakes,
                since: Instant::now(),
            });
            let extra = waiting.len().saturating_sub(MAX_KEPT);
            dropped.extend(waiting.drain(..extra).map(|old| old.id));
            dropped
        };
        if !dropped.is_empty() {
            let _ = self
                .store
                .call(move |store| store.remove_crew_news(&dropped))
                .await;
        }
        if wakes {
            self.wake_soon(goal);
        }
    }

    /// How far apart the goal's news that can wait goes in.
    fn pace(&self, goal: &str) -> Pace {
        let state = self.state();
        let minutes = state
            .goals
            .get(goal)
            .and_then(|goal| state.project(&goal.project))
            .map_or(DEFAULT_CREW_NEWS_MINUTES, |project| {
                project.view.news_minutes
            });
        Pace(minutes)
    }

    /// Wakes the goal's 駕駛員 in three seconds, with everything that came by then, for what may
    /// go in now; for what the pace holds back, once it may.
    fn wake_soon(&self, goal: &str) {
        self.wake_when_due(goal, true);
    }

    fn wake_when_due(&self, goal: &str, is_soon: bool) {
        let (pace, last, now) = (self.pace(goal), self.news.last_of(goal), Instant::now());
        let (is_due, next) = {
            let desk = self.news.lock();
            let Some(waiting) = desk.get(goal) else {
                return;
            };
            let is_due = is_soon && pace::wakes_now(waiting, pace, last, now);
            (is_due, pace::next(waiting, pace, last, now))
        };
        let soon = is_due.then_some(now + TOGETHER);
        if let Some(at) = soon.into_iter().chain(next).min() {
            self.wake_at(goal, at);
        }
    }

    /// Wakes the goal's 駕駛員 at `at`, unless it is woken sooner; then the next time is looked
    /// for anew.
    fn wake_at(&self, goal: &str, at: Instant) {
        {
            let mut due = self.news.due.lock().unwrap_or_else(PoisonError::into_inner);
            if due.get(goal).is_some_and(|due| *due <= at) {
                return;
            }
            due.insert(goal.to_owned(), at);
        }
        let Some(crew) = self.arc() else { return };
        let goal = goal.to_owned();
        tokio::spawn(async move {
            tokio::time::sleep_until(at).await;
            let is_due = {
                let mut due = crew.news.due.lock().unwrap_or_else(PoisonError::into_inner);
                let is_due = due.get(&goal) == Some(&at);
                if is_due {
                    due.remove(&goal);
                }
                is_due
            };
            if is_due {
                crew.wake_lead(&goal);
                crew.wake_when_due(&goal, false);
            }
        });
    }

    fn wake_lead(&self, goal: &str) {
        let wakes = self
            .news
            .lock()
            .get(goal)
            .is_some_and(|waiting| waiting.iter().any(|news| news.wakes));
        let is_archived = self
            .state()
            .goals
            .get(goal)
            .is_none_or(|goal| goal.is_archived);
        if wakes
            && !is_archived
            && let Some(lead) = self.lead()
        {
            lead.news(goal);
        }
    }

    /// Every goal with news waiting, once something can read them.
    pub(super) fn wake_leads(&self) {
        let goals: Vec<String> = self.news.lock().keys().cloned().collect();
        for goal in goals {
            self.wake_lead(&goal);
        }
    }

    /// The project's pace changed: its goals' news goes by the new one.
    pub(super) fn news_paced(&self, project: &str) {
        let goals: Vec<String> = {
            let state = self.state();
            let goals = state.goals.values();
            goals
                .filter(|goal| goal.project == project)
                .map(|goal| goal.id.clone())
                .collect()
        };
        for goal in goals {
            self.wake_soon(&goal);
        }
    }

    /// The goal's news as one text, oldest first; the same until [`Crew::news_told`].
    pub(super) fn news_for(&self, goal: &str) -> Option<LeadNews> {
        self.news_picked(goal, false, |waiting| (0..waiting.len()).collect())
    }

    /// What of the goal's news goes in now, in the middle of a turn (`is_turn_on`) or between
    /// turns, at its project's pace; until [`Crew::news_told`] it only grows.
    pub(super) fn news_now(&self, goal: &str, is_turn_on: bool) -> Option<LeadNews> {
        let (pace, last, now) = (self.pace(goal), self.news.last_of(goal), Instant::now());
        self.news_picked(goal, pace.is_tiered(), |waiting| {
            pace::chosen(waiting, pace, last, now, is_turn_on)
        })
    }

    /// All the goal's news, as the lead asked for it (`tasks` with news): it counts as told, and
    /// the pace goes on as it was.
    pub(super) async fn pull_news(&self, goal: &str) -> Option<String> {
        let pace = self.pace(goal);
        let news = self.news_picked(goal, pace.is_tiered(), |waiting| pace::all(waiting, pace))?;
        self.news_gone(goal, news.ids, false).await;
        Some(news.text)
    }

    /// Those of the goal's news `pick` takes, in its order, as one text. Kept `together`, a
    /// command several tasks ask to run is shown once.
    fn news_picked(
        &self,
        goal: &str,
        together: bool,
        pick: impl FnOnce(&[Waiting]) -> Vec<usize>,
    ) -> Option<LeadNews> {
        let desk = self.news.lock();
        let waiting = desk.get(goal)?;
        let picked = pick(waiting);
        if picked.is_empty() {
            return None;
        }
        let news = picked.iter().map(|&at| &waiting[at].news);
        let (text, told) = if together {
            text::worded_together(news, MAX_TOLD, picked.len())
        } else {
            text::worded(news, MAX_TOLD, picked.len())
        };
        Some(LeadNews {
            ids: picked[..told]
                .iter()
                .filter_map(|&at| u64::try_from(waiting[at].id).ok())
                .collect(),
            text,
            wakes: picked.iter().any(|&at| waiting[at].wakes),
        })
    }

    /// Claude Code took news `ids`: they count as told, and what can wait waits a gap again.
    pub(super) async fn news_told(&self, goal: &str, ids: Vec<u64>) {
        self.news_gone(goal, ids, true).await;
    }

    async fn news_gone(&self, goal: &str, ids: Vec<u64>, went_in: bool) {
        let ids: Vec<i64> = ids
            .into_iter()
            .filter_map(|id| i64::try_from(id).ok())
            .collect();
        let (tiers, has_more) = {
            let mut desk = self.news.lock();
            let Some(waiting) = desk.get_mut(goal) else {
                return;
            };
            let mut tiers = Vec::new();
            waiting.retain(|news| {
                let is_told = ids.contains(&news.id);
                if is_told {
                    tiers.push(news.news.tier());
                }
                !is_told
            });
            let has_more = waiting.iter().any(|news| news.wakes);
            if waiting.is_empty() {
                desk.remove(goal);
            }
            (tiers, has_more)
        };
        if went_in && !tiers.is_empty() {
            let now = Instant::now();
            let mut last = self
                .news
                .last
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let last = last.entry(goal.to_owned()).or_default();
            for tier in tiers {
                last.went_in(tier, now);
            }
        }
        // Told or taken: the next time to wake for is looked for anew.
        self.news
            .due
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(goal);
        let removed = self
            .store
            .call(move |store| store.remove_crew_news(&ids))
            .await;
        if let Err(error) = removed {
            tracing::warn!(goal, code = %error.code, "could not let go of news a lead read");
        }
        if has_more {
            self.wake_soon(goal);
        }
    }

    /// The conversion's note, told once.
    pub(super) fn take_converted(&self, goal: &str) -> Option<String> {
        let (id, text) = {
            let mut desk = self.news.lock();
            let waiting = desk.get_mut(goal)?;
            let at = waiting
                .iter()
                .position(|news| matches!(news.news, News::Converted { .. }))?;
            let found = waiting.remove(at);
            let News::Converted { text, tasks, more } = found.news else {
                return None;
            };
            let note = text::converted(&text, &tasks, more, &text::boundary());
            (found.id, note)
        };
        let store = self.store.clone();
        tokio::spawn(async move {
            let _ = store.call(move |store| store.remove_crew_news(&[id])).await;
        });
        Some(text)
    }
}
