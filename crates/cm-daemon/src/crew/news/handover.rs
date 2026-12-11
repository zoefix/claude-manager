//! A goal's handover page (`docs/crew.md`〈駕駛員對話〉), built from what Claude Manager keeps and
//! nothing a model says: what a new lead conversation of the goal starts from, and what the
//! person sees of it (`crew.handover`), with the notes its leads wrote before a planned switch.

mod page;

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};

use cm_proto::{
    ApiError, CrewAskKind, CrewClosedHow, CrewHandover, CrewHandoverAnswer, CrewHandoverMerge,
    CrewJob, CrewJobState, CrewTaskState, CrewWatchState,
};
use cm_store::CrewAskRecord;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::Deserialize;

use self::page::{Facts, compose};
use crate::crew::Crew;
use crate::crew::board::Task;
use crate::crew::board::record::{from_json, from_word};

/// The goal's latest asks looked at for those settled today.
const ASKS_LOOKED_AT: u32 = 100;
/// The project's tasks that changed today looked at for those merged.
const TASKS_LOOKED_AT: u32 = 1000;
/// Of what a member said last, the end the page may tell; the page cuts it shorter.
const WORDS_KEPT: usize = 1000;

/// What of an ask's body the page needs.
#[derive(Deserialize)]
struct Asked {
    text: String,
}

impl Crew {
    /// `crew.handover`, at the app or on a phone.
    pub(crate) async fn handover(&self, goal: &str) -> Result<CrewHandover, ApiError> {
        let Facts { mut page, .. } = self.handover_facts(goal).await?;
        if let Some(lead) = self.lead() {
            let kept = lead.handover(goal).await;
            page.notes = kept.notes;
            page.planned = kept.planned;
        }
        Ok(page)
    }

    /// The page as a new lead conversation of `goal` reads it; empty when the goal is not known.
    pub(in crate::crew) async fn handover_text(&self, goal: &str) -> String {
        match self.handover_facts(goal).await {
            Ok(facts) => compose(&facts),
            Err(_) => String::new(),
        }
    }

    /// Where `goal` stands, without its leads' notes; its landing, and what its members said
    /// last.
    async fn handover_facts(&self, goal: &str) -> Result<Facts, ApiError> {
        let view = self.goal_view(goal)?;
        let now = Timestamp::now();
        let today = day_start(now);
        // A closed task leaves the state once nothing of it runs: the store has it.
        let project = view.project.clone();
        let changed = self
            .store
            .call(move |store| store.crew_tasks_changed_since(&project, today, TASKS_LOOKED_AT))
            .await
            .unwrap_or_default();
        let mut of_today: BTreeMap<String, Task> = changed
            .into_iter()
            .filter_map(Task::from_record)
            .filter(|task| task.goal == goal)
            .map(|task| (task.id.clone(), task))
            .collect();
        let mut tasks = Vec::new();
        let mut words = HashMap::new();
        {
            let state = self.state();
            for task in state.tasks.values().filter(|task| task.goal == goal) {
                of_today.insert(task.id.clone(), task.clone());
                if task.state != CrewTaskState::Closed {
                    tasks.push(task.view(state.about(task, self.is_live(&task.worker))));
                    if let Some(said) = &task.live.last_words {
                        words.insert(task.id.clone(), ending(said, WORDS_KEPT));
                    }
                }
            }
        }
        tasks.sort_by(|left, right| right.since.cmp(&left.since).then(right.id.cmp(&left.id)));
        let mut merged: Vec<CrewHandoverMerge> = of_today
            .values()
            .filter_map(|task| {
                let closed = task.closed.as_ref()?;
                let is_merged = task.state == CrewTaskState::Closed
                    && closed.how == CrewClosedHow::Merged
                    && closed.at >= today;
                is_merged.then(|| CrewHandoverMerge {
                    task: task.id.clone(),
                    title: task.title.clone(),
                    member_name: task.member_name.clone(),
                    at: closed.at,
                })
            })
            .collect();
        merged.sort_by_key(|merge| Reverse(merge.at));
        // The pilot's own, and its members' waits.
        let (mut watches, mut waits): (Vec<_>, Vec<_>) = self
            .watches(&view.project)
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|watch| watch.goal == goal && watch.state == CrewWatchState::Pending)
            .partition(|watch| watch.task.is_none());
        watches.sort_by_key(|watch| watch.deadline);
        waits.sort_by_key(|watch| watch.deadline);
        let mut jobs: Vec<CrewJob> = self
            .jobs(&view.project)
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|job| job.goal.as_deref() == Some(goal) && job.state == CrewJobState::Running)
            .collect();
        jobs.sort_by_key(|job| Reverse(job.started_at));
        let mut asks = view.asks.clone();
        asks.sort_by_key(|ask| Reverse(ask.at));
        let wanted = goal.to_owned();
        let records = self
            .store
            .call(move |store| store.crew_goal_asks(&wanted, ASKS_LOOKED_AT))
            .await
            .unwrap_or_default();
        let mut answered: Vec<CrewHandoverAnswer> = records
            .into_iter()
            .filter_map(|record| settled(record, today))
            .collect();
        answered.sort_by_key(|answer| Reverse(answer.at));
        // A project with its own queue lands nothing here.
        let landing = view.landing.filter(|_| !self.goal_hands_in(goal));
        let page = CrewHandover {
            goal: goal.to_owned(),
            at: now,
            tasks,
            watches,
            waits,
            jobs,
            asks,
            answered,
            merged,
            notes: Vec::new(),
            planned: None,
        };
        Ok(Facts {
            page,
            landing,
            words,
        })
    }
}

/// The last `most` characters of `text`.
fn ending(text: &str, most: usize) -> String {
    let count = text.chars().count();
    text.chars().skip(count.saturating_sub(most)).collect()
}

/// Midnight of `now`'s day on this computer.
fn day_start(now: Timestamp) -> Timestamp {
    now.to_zoned(TimeZone::system())
        .start_of_day()
        .map_or(now, |start| start.timestamp())
}

/// An ask the person answered or dismissed since `today`: not a report's line the daemon set
/// aside, nor the notice of a goal another lead opened, which goes once the person saw the goal.
fn settled(record: CrewAskRecord, today: Timestamp) -> Option<CrewHandoverAnswer> {
    let at = record.answered_at.filter(|at| *at >= today)?;
    if record.state == "open" || record.answered_by.as_deref() != Some("user") {
        return None;
    }
    let kind =
        from_word::<CrewAskKind>(&record.kind).filter(|kind| *kind != CrewAskKind::NewGoal)?;
    let asked = from_json::<Asked>(&record.body)?;
    Some(CrewHandoverAnswer {
        id: record.id,
        kind,
        text: asked.text,
        answer: record.answer.filter(|_| record.state == "answered"),
        at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn time(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    #[test]
    fn what_a_member_said_last_keeps_its_end() {
        assert_eq!(ending("abcdef", 3), "def");
        assert_eq!(ending("長い話", 10), "長い話");
    }

    #[test]
    fn only_asks_settled_today_count() {
        let today = time("2026-12-07T00:00:00Z");
        let record = |state: &str, answered_at: Option<&str>| CrewAskRecord {
            id: "k1".into(),
            goal: "oabc12".into(),
            task: None,
            kind: "question".into(),
            body: r#"{"text":"Ship it?","options":["Yes","No"]}"#.into(),
            state: state.into(),
            answer: Some("Yes".into()),
            answered_by: Some("user".into()),
            created_at: today,
            answered_at: answered_at.map(time),
        };
        let answered = settled(record("answered", Some("2026-12-07T08:00:00Z")), today);
        assert_eq!(answered.and_then(|it| it.answer), Some("Yes".into()));
        assert!(settled(record("answered", Some("2026-12-06T23:00:00Z")), today).is_none());
        assert!(settled(record("open", None), today).is_none());
        let dismissed = settled(record("dismissed", Some("2026-12-07T08:00:00Z")), today);
        assert_eq!(dismissed.map(|it| it.answer), Some(None));
        let set_aside = CrewAskRecord {
            kind: "report".into(),
            answered_by: None,
            ..record("dismissed", Some("2026-12-07T08:00:00Z"))
        };
        assert!(
            settled(set_aside, today).is_none(),
            "the daemon set it aside"
        );
        let seen = CrewAskRecord {
            kind: "new_goal".into(),
            ..record("dismissed", Some("2026-12-07T08:00:00Z"))
        };
        assert!(
            settled(seen, today).is_none(),
            "a new goal's notice is no answer"
        );
    }
}
