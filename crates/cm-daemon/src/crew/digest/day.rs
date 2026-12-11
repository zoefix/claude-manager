//! One day of a project on one page (`crew.digest`): what was merged and returned, what is at
//! work and waiting, what waits for the person, and each worker's quota.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use cm_proto::{
    ApiError, CrewClosedHow, CrewDay, CrewDigest, CrewDigestEntry, CrewDigestQuery,
    CrewDigestQuota, CrewHandInState, CrewTaskState, MAX_CREW_DIGEST_ENTRIES,
};
use jiff::{Timestamp, Zoned};

use crate::crew::Crew;
use crate::crew::board::Task;

/// Most tasks read of those that changed since the day began.
const MAX_READ: u32 = 5000;

impl Crew {
    /// `crew.digest`.
    pub(crate) async fn day_digest(&self, query: &CrewDigestQuery) -> Result<CrewDigest, ApiError> {
        let project = self.project(&query.project)?;
        let (from, to) = bounds(&Zoned::now(), query.day)?;
        let id = query.project.clone();
        let changed = self
            .store
            .call(move |store| store.crew_tasks_changed_since(&id, from, MAX_READ))
            .await?;
        let mut tasks: BTreeMap<String, Task> = changed
            .into_iter()
            .filter_map(Task::from_record)
            .map(|task| (task.id.clone(), task))
            .collect();
        // What is open is as the state has it; a hand-in's end changes no task's state.
        for task in self.state().tasks.values() {
            if task.project == query.project {
                tasks.insert(task.id.clone(), task.clone());
            }
        }
        let mut page = page(tasks.values(), query.day, from, to);
        page.project.clone_from(&query.project);
        page.boss = self.inbox(&query.project).await?.items;
        page.quota = self
            .workers()
            .await?
            .into_iter()
            .filter(|worker| {
                project
                    .view
                    .members
                    .iter()
                    .any(|member| member.worker == worker.worker)
            })
            .map(|worker| CrewDigestQuota {
                worker: worker.worker,
                name: worker.name,
                windows: worker.windows,
                holds_new_starts: worker.holds_new_starts,
            })
            .collect();
        Ok(page)
    }
}

/// The day's first moment and its last on this computer's clock; today's is now.
fn bounds(now: &Zoned, day: CrewDay) -> Result<(Timestamp, Timestamp), ApiError> {
    let failed = |_| ApiError::internal("could not work out the day");
    let today = now.start_of_day().map_err(failed)?;
    Ok(match day {
        CrewDay::Today => (today.timestamp(), now.timestamp()),
        CrewDay::Yesterday => {
            let yesterday = now
                .yesterday()
                .and_then(|then| then.start_of_day())
                .map_err(failed)?;
            (yesterday.timestamp(), today.timestamp())
        }
    })
}

/// The page's lists of those tasks, each latest first.
fn page<'a>(
    tasks: impl Iterator<Item = &'a Task>,
    day: CrewDay,
    from: Timestamp,
    to: Timestamp,
) -> CrewDigest {
    let within = |at: Timestamp| from <= at && at <= to;
    let mut page = CrewDigest {
        project: String::new(),
        day,
        from,
        to,
        merged: Vec::new(),
        returned: Vec::new(),
        working: Vec::new(),
        waiting: Vec::new(),
        boss: Vec::new(),
        quota: Vec::new(),
    };
    for task in tasks {
        let closed = task.closed.as_ref().filter(|closed| within(closed.at));
        let rejected = task
            .hand_in
            .as_ref()
            .filter(|hand_in| hand_in.state == CrewHandInState::Rejected && within(hand_in.at));
        if let Some(closed) = closed.filter(|closed| closed.how == CrewClosedHow::Merged) {
            page.merged
                .push(entry(task, closed.at, Some(closed.how), None));
        }
        if let Some(hand_in) = rejected {
            let reason = hand_in.reason.clone();
            page.returned.push(entry(task, hand_in.at, None, reason));
        } else if let Some(closed) = closed.filter(|closed| closed.how == CrewClosedHow::Discarded)
        {
            page.returned
                .push(entry(task, closed.at, Some(closed.how), None));
        }
        if day == CrewDay::Today {
            match task.state {
                CrewTaskState::Working => page.working.push(entry(task, task.since, None, None)),
                CrewTaskState::Waiting => page.waiting.push(entry(task, task.since, None, None)),
                _ => {}
            }
        }
    }
    for list in [
        &mut page.merged,
        &mut page.returned,
        &mut page.working,
        &mut page.waiting,
    ] {
        list.sort_by_key(|entry| Reverse(entry.at));
        list.truncate(MAX_CREW_DIGEST_ENTRIES);
    }
    page
}

fn entry(
    task: &Task,
    at: Timestamp,
    how: Option<CrewClosedHow>,
    reason: Option<String>,
) -> CrewDigestEntry {
    CrewDigestEntry {
        task: task.id.clone(),
        goal: task.goal.clone(),
        title: task.title.clone(),
        reference: task.reference.clone(),
        member_name: task.member_name.clone(),
        at,
        how,
        reason,
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::{CrewClosed, CrewHandIn, TeamActor};
    use jiff::civil::date;
    use jiff::tz::TimeZone;
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::crew::board::record::tests::task;

    fn at(hour: i8) -> Timestamp {
        date(2026, 3, 5)
            .at(hour, 0, 0, 0)
            .to_zoned(TimeZone::UTC)
            .unwrap()
            .timestamp()
    }

    #[test]
    fn a_day_runs_from_midnight_on_this_clock() {
        let now = date(2026, 3, 5)
            .at(9, 30, 0, 0)
            .to_zoned(TimeZone::fixed(jiff::tz::offset(8)))
            .unwrap();
        let (from, to) = bounds(&now, CrewDay::Today).unwrap();
        assert_eq!(from.to_string(), "2026-03-04T16:00:00Z");
        assert_eq!(to, now.timestamp());
        let (from, to) = bounds(&now, CrewDay::Yesterday).unwrap();
        assert_eq!(from.to_string(), "2026-03-03T16:00:00Z");
        assert_eq!(to.to_string(), "2026-03-04T16:00:00Z");
    }

    fn closed(id: &str, how: CrewClosedHow, hour: i8) -> Task {
        let mut task = task(id);
        task.state = CrewTaskState::Closed;
        task.closed = Some(CrewClosed {
            how,
            commit: None,
            by: TeamActor::Lead,
            at: at(hour),
            keeps_worktree: false,
            landed_at: None,
        });
        task
    }

    #[test]
    fn the_page_says_what_was_merged_returned_and_what_goes_on() {
        let mut rejected = task("trejec");
        rejected.state = CrewTaskState::Done;
        rejected.hand_in = Some(CrewHandIn {
            state: CrewHandInState::Rejected,
            id: None,
            position: None,
            reason: Some("tests fail".into()),
            commit: None,
            merged_commit: None,
            by_hand: false,
            is_released: false,
            at: at(3),
            checked_at: None,
            returned: 0,
        });
        let mut working = task("twork1");
        working.state = CrewTaskState::Working;
        let tasks = [
            closed("tmerg1", CrewClosedHow::Merged, 1),
            closed("tmerg2", CrewClosedHow::Merged, 2),
            closed("tdisc1", CrewClosedHow::Discarded, 4),
            closed("tkept1", CrewClosedHow::Kept, 5),
            closed("told01", CrewClosedHow::Merged, 23),
            rejected,
            working,
            task("twait1"),
        ];
        let ids = |list: &[CrewDigestEntry]| -> Vec<String> {
            list.iter().map(|entry| entry.task.clone()).collect()
        };
        let today = page(tasks.iter(), CrewDay::Today, at(0), at(12));
        assert_eq!(ids(&today.merged), ["tmerg2", "tmerg1"]);
        assert_eq!(ids(&today.returned), ["tdisc1", "trejec"]);
        assert_eq!(today.returned[1].reason.as_deref(), Some("tests fail"));
        assert_eq!(ids(&today.working), ["twork1"]);
        assert_eq!(ids(&today.waiting), ["twait1"]);
        let yesterday = page(tasks.iter(), CrewDay::Yesterday, at(0), at(12));
        assert!(yesterday.working.is_empty() && yesterday.waiting.is_empty());
    }
}
