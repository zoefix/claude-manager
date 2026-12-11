//! A goal's handover page (`docs/crew.md`〈駕駛員對話〉), built from what Claude Manager keeps and
//! nothing a model says: what a new lead conversation of the goal starts from, and what the
//! person sees of it (`crew.handover`), with the notes its leads wrote before a planned switch.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use cm_proto::{
    ApiError, CrewAskKind, CrewClosedHow, CrewHandover, CrewHandoverAnswer, CrewHandoverMerge,
    CrewJob, CrewJobState, CrewLanding, CrewLandingState, CrewTaskState, CrewWatchState,
};
use cm_store::CrewAskRecord;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::Deserialize;

use super::board_lines::{decision_line, thread_line};
use super::open::{ask_line, at, listed, task_line, watch_line};
use super::text::boundary;
use crate::crew::Crew;
use crate::crew::board::Task;
use crate::crew::board::record::{from_json, from_word, word};
use crate::crew::jobs::without_secrets;

/// Most bytes of the page.
const MAX_BYTES: usize = 8 * 1024;
/// The goal's latest asks looked at for those settled today.
const ASKS_LOOKED_AT: u32 = 100;
/// The project's tasks that changed today looked at for those merged.
const TASKS_LOOKED_AT: u32 = 1000;
const MAX_TITLE_CHARS: usize = 60;
const MAX_COMMAND_CHARS: usize = 120;
const MAX_ANSWER_CHARS: usize = 300;

/// What of an ask's body the page needs.
#[derive(Deserialize)]
struct Asked {
    text: String,
}

impl Crew {
    /// `crew.handover`, at the app or on a phone.
    pub(crate) async fn handover(&self, goal: &str) -> Result<CrewHandover, ApiError> {
        let (mut page, _) = self.handover_facts(goal).await?;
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
            Ok((page, landing)) => compose(&page, landing.as_ref()),
            Err(_) => String::new(),
        }
    }

    /// Where `goal` stands, without its leads' notes, and its landing.
    async fn handover_facts(
        &self,
        goal: &str,
    ) -> Result<(CrewHandover, Option<CrewLanding>), ApiError> {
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
        {
            let state = self.state();
            for task in state.tasks.values().filter(|task| task.goal == goal) {
                of_today.insert(task.id.clone(), task.clone());
                if task.state != CrewTaskState::Closed {
                    tasks.push(task.view(state.about(task, self.is_live(&task.worker))));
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
        let mut watches: Vec<_> = self
            .watches(&view.project)
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|watch| {
                watch.goal == goal && watch.task.is_none() && watch.state == CrewWatchState::Pending
            })
            .collect();
        watches.sort_by_key(|watch| watch.deadline);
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
        let mut threads = self.passed_threads(goal).await;
        threads.reverse();
        let decisions = self.board_decisions(goal);
        let page = CrewHandover {
            goal: goal.to_owned(),
            at: now,
            tasks,
            watches,
            jobs,
            asks,
            answered,
            merged,
            notes: Vec::new(),
            planned: None,
            threads,
            decisions,
        };
        Ok((page, landing))
    }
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

/// The page in words, newest first in each part, as much as fits: first what waits for the
/// lead or the person, then what goes on by itself.
fn compose(page: &CrewHandover, landing: Option<&CrewLanding>) -> String {
    let mark = boundary();
    let tasks = |state: CrewTaskState| {
        page.tasks
            .iter()
            .filter(|task| task.state == state)
            .map(|task| task_line(task, &page.tasks))
            .collect()
    };
    let asks = page.asks.iter().map(|ask| ask_line(ask, &mark)).collect();
    let watches = page.watches.iter().map(watch_line).collect();
    let jobs = page.jobs.iter().map(job_line).collect();
    let landing = landing.and_then(landing_line).into_iter().collect();
    let answered = page
        .answered
        .iter()
        .map(|answer| answer_line(answer, &mark))
        .collect();
    let merged = page.merged.iter().map(merge_line).collect();
    let threads = page
        .threads
        .iter()
        .map(|thread| thread_line(thread, &mark))
        .collect();
    let decisions = page
        .decisions
        .iter()
        .map(|post| decision_line(post, &mark))
        .collect();
    listed(
        &[
            ("Tasks that ask:", tasks(CrewTaskState::Asking)),
            ("Board threads passed up:", threads),
            ("Tasks done, not closed:", tasks(CrewTaskState::Done)),
            ("Tasks stopped:", tasks(CrewTaskState::Stopped)),
            ("Waiting for the person:", asks),
            ("Decisions pinned on the board (keep to them):", decisions),
            ("Tasks at work:", tasks(CrewTaskState::Working)),
            ("Tasks waiting:", tasks(CrewTaskState::Waiting)),
            ("You watch (timers too):", watches),
            ("Jobs running:", jobs),
            ("Landing:", landing),
            ("The person answered today:", answered),
            ("Merged today:", merged),
        ],
        MAX_BYTES,
    )
}

fn job_line(job: &CrewJob) -> String {
    let whose = job
        .task
        .as_deref()
        .map_or_else(|| "yours".to_owned(), |task| format!("of {task}"));
    let command = crate::team::stream::clean(&without_secrets(&job.command), MAX_COMMAND_CHARS);
    format!(
        "- {} ({whose}): `{command}`, since {}",
        job.id,
        at(job.started_at)
    )
}

fn landing_line(landing: &CrewLanding) -> Option<String> {
    let into = &landing.into;
    match landing.state {
        CrewLandingState::Open if landing.ahead > 0 => Some(format!(
            "- the goal's branch is {} commits ahead of {into}, not landed",
            landing.ahead
        )),
        CrewLandingState::Blocked => Some(format!(
            "- landing into {into} is blocked{}",
            landing
                .problem
                .map(|problem| format!(" ({})", word(&problem)))
                .unwrap_or_default()
        )),
        CrewLandingState::Landing => Some(format!("- landing into {into}")),
        CrewLandingState::Landed => landing
            .at
            .map(|landed| format!("- landed into {into} at {}", at(landed))),
        CrewLandingState::Open => None,
    }
}

fn answer_line(answer: &CrewHandoverAnswer, mark: &str) -> String {
    let what = match answer.kind {
        CrewAskKind::Report => "a report's line",
        _ => "your question",
    };
    let asked = crate::team::stream::clean(&answer.text, MAX_ANSWER_CHARS).replace(mark, "·");
    let said = answer.answer.as_deref().map_or_else(
        || "dismissed".to_owned(),
        |said| {
            let said = crate::team::stream::clean(said, MAX_ANSWER_CHARS).replace(mark, "·");
            format!("answered “{said}”")
        },
    );
    format!("- {what} “{asked}”: {said} ({})", at(answer.at))
}

fn merge_line(merge: &CrewHandoverMerge) -> String {
    format!(
        "- {} “{}” ({}) at {}",
        merge.task,
        crate::team::stream::clean(&merge.title, MAX_TITLE_CHARS),
        merge.member_name,
        at(merge.at)
    )
}

#[cfg(test)]
mod tests {
    use cm_proto::{CrewAsk, CrewCondition, CrewUrgency, CrewWatch};

    use super::*;

    fn page() -> CrewHandover {
        CrewHandover {
            goal: "oabc12".into(),
            at: Timestamp::UNIX_EPOCH,
            tasks: Vec::new(),
            watches: Vec::new(),
            jobs: Vec::new(),
            asks: Vec::new(),
            answered: Vec::new(),
            merged: Vec::new(),
            notes: Vec::new(),
            planned: None,
            threads: Vec::new(),
            decisions: Vec::new(),
        }
    }

    fn time(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    #[test]
    fn nothing_kept_is_nothing_said() {
        assert_eq!(compose(&page(), None), "");
    }

    #[test]
    fn the_page_says_each_part_newest_first_and_leaves_secrets_out() {
        let key = format!("ghp_{}", "a1".repeat(18));
        let page = CrewHandover {
            watches: vec![CrewWatch {
                id: "w1".into(),
                project: "gabc12".into(),
                goal: "oabc12".into(),
                task: None,
                condition: CrewCondition::Time {
                    at: time("2026-12-07T09:00:00Z"),
                },
                note: Some("look at the deploy".into()),
                deadline: time("2026-12-07T09:00:00Z"),
                state: CrewWatchState::Pending,
                detail: None,
                at: time("2026-12-07T07:00:00Z"),
                ended_at: None,
            }],
            jobs: vec![CrewJob {
                id: "c1.d1".into(),
                project: "gabc12".into(),
                goal: Some("oabc12".into()),
                task: Some("t0002".into()),
                command: format!("GITHUB_TOKEN={key} ./deploy.sh"),
                is_detached: true,
                state: CrewJobState::Running,
                exit_code: None,
                started_at: time("2026-12-07T07:30:00Z"),
                ended_at: None,
                tail: None,
                pid: Some(42),
                log: None,
            }],
            asks: vec![CrewAsk {
                id: "k1".into(),
                goal: "oabc12".into(),
                task: None,
                kind: CrewAskKind::Question,
                text: "Ship it on Friday?".into(),
                options: vec!["Yes".into(), "No".into()],
                recommended: None,
                at: time("2026-12-07T06:00:00Z"),
                urgency: CrewUrgency::Normal,
                due: None,
                reminded: None,
            }],
            answered: vec![
                CrewHandoverAnswer {
                    id: "k3".into(),
                    kind: CrewAskKind::Question,
                    text: "Keep the old API?".into(),
                    answer: Some("No".into()),
                    at: time("2026-12-07T05:00:00Z"),
                },
                CrewHandoverAnswer {
                    id: "k2".into(),
                    kind: CrewAskKind::Report,
                    text: "Restart the server".into(),
                    answer: None,
                    at: time("2026-12-07T04:00:00Z"),
                },
            ],
            merged: vec![CrewHandoverMerge {
                task: "t0001".into(),
                title: "Login form".into(),
                member_name: "Codex".into(),
                at: time("2026-12-07T03:00:00Z"),
            }],
            ..page()
        };
        let text = compose(&page, None);
        let order = [
            "Waiting for the person:\n- you asked with ask_user",
            "You watch (timers too):\n- w1: the time",
            "your note: look at the deploy",
            "Jobs running:\n- c1.d1 (of t0002): `",
            "The person answered today:\n- your question “Keep the old API?”: answered “No”",
            "- a report's line “Restart the server”: dismissed",
            "Merged today:\n- t0001 “Login form” (Codex) at",
        ];
        let mut from = 0;
        for part in order {
            let found = text[from..].find(part);
            assert!(found.is_some(), "{part:?} after {from} in {text}");
            from += found.unwrap_or_default();
        }
        assert!(!text.contains(&key), "{text}");
    }

    #[test]
    fn a_long_page_is_cut_and_says_how_much_more_there_is() {
        let merged = (0..400)
            .map(|number| CrewHandoverMerge {
                task: format!("t{number:04}"),
                title: "長".repeat(30),
                member_name: "Codex".into(),
                at: Timestamp::UNIX_EPOCH,
            })
            .collect();
        let text = compose(&CrewHandover { merged, ..page() }, None);
        assert!(text.len() <= MAX_BYTES, "{}", text.len());
        assert!(text.ends_with("more: `tasks` lists them all."), "{text}");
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
