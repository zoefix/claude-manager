//! What 駕駛員 hears (`docs/crew.md`〈規則〉 7): a task that asks, is done or stopped, a member that
//! cannot work, a lineup decided, a pause. Kept until its conversation read it; what comes
//! within three seconds comes as one; nothing 駕駛員 did itself comes back.

mod board_lines;
mod board_text;
mod handover;
mod kinds;
mod open;
mod tell;
pub(super) mod text;
mod verify_text;

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use tokio::time::Instant;

pub(in crate::crew) use self::kinds::{News, VerifyStep};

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
}

/// News not read yet, by goal, and when each goal's 駕駛員 is to be woken for them.
#[derive(Default)]
pub(super) struct Desk {
    news: Mutex<HashMap<String, Vec<Waiting>>>,
    due: Mutex<HashMap<String, Instant>>,
}

impl Desk {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Vec<Waiting>>> {
        self.news.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Crew {
    /// Reads the news an earlier daemon kept.
    pub(super) async fn load_news(&self) -> Result<(), cm_proto::ApiError> {
        let records = self.store.call(|store| store.crew_news(None)).await?;
        let mut kept: HashMap<String, Vec<Waiting>> = HashMap::new();
        for record in records {
            if let Some(news) = from_json(&record.body) {
                kept.entry(record.goal).or_default().push(Waiting {
                    id: record.id,
                    news,
                    wakes: record.wakes,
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
            if matches!(news, News::Paused { paused: false }) {
                waiting.retain(|old| {
                    let is_over = matches!(old.news, News::Paused { paused: true });
                    if is_over {
                        dropped.push(old.id);
                    }
                    !is_over
                });
            }
            waiting.push(Waiting { id, news, wakes });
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

    /// Wakes the goal's 駕駛員 in three seconds, with everything that came by then.
    fn wake_soon(&self, goal: &str) {
        {
            let mut due = self.news.due.lock().unwrap_or_else(PoisonError::into_inner);
            if due.contains_key(goal) {
                return;
            }
            due.insert(goal.to_owned(), Instant::now() + TOGETHER);
        }
        let Some(crew) = self.arc() else { return };
        let goal = goal.to_owned();
        tokio::spawn(async move {
            tokio::time::sleep(TOGETHER).await;
            crew.news
                .due
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&goal);
            crew.wake_lead(&goal);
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

    /// The goal's news as one text; the same until [`Crew::told`].
    pub(super) fn news_for(&self, goal: &str) -> Option<LeadNews> {
        self.news_where(goal, |_| true)
    }

    /// The news that cannot wait for the lead's turn to end.
    pub(super) fn urgent_news_for(&self, goal: &str) -> Option<LeadNews> {
        self.news_where(goal, News::is_urgent)
    }

    fn news_where(&self, goal: &str, is_wanted: impl Fn(&News) -> bool) -> Option<LeadNews> {
        let desk = self.news.lock();
        let waiting: Vec<&Waiting> = desk
            .get(goal)?
            .iter()
            .filter(|waiting| is_wanted(&waiting.news))
            .collect();
        if waiting.is_empty() {
            return None;
        }
        let news = waiting.iter().map(|waiting| &waiting.news);
        let (text, told) = text::worded(news, MAX_TOLD, waiting.len());
        let told = &waiting[..told];
        Some(LeadNews {
            ids: told
                .iter()
                .filter_map(|waiting| u64::try_from(waiting.id).ok())
                .collect(),
            text,
            wakes: waiting.iter().any(|news| news.wakes),
        })
    }

    pub(super) async fn news_told(&self, goal: &str, ids: Vec<u64>) {
        let ids: Vec<i64> = ids
            .into_iter()
            .filter_map(|id| i64::try_from(id).ok())
            .collect();
        let has_more = {
            let mut desk = self.news.lock();
            let Some(waiting) = desk.get_mut(goal) else {
                return;
            };
            waiting.retain(|news| !ids.contains(&news.id));
            let has_more = waiting.iter().any(|news| news.wakes);
            if waiting.is_empty() {
                desk.remove(goal);
            }
            has_more
        };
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
