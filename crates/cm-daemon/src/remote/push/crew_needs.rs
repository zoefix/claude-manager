//! What of 協作 needs the person beside a task's or a goal's own wait: lineups and asks
//! ([`super::super::crew_decisions`]), threads of a goal's board handed to the person, workers
//! that cannot work, alerts, and what goes with a project.

use std::collections::{BTreeSet, HashMap, HashSet};

use cm_proto::{CrewInbox, CrewInboxKind, CrewLineup, CrewWorker, CrewWorkerState};
use jiff::Timestamp;
use tokio::time::Instant;

use super::super::crew_alerts::Alert;
use super::super::crew_decisions::Change;
use super::super::policy::NEEDS_YOU_AFTER;
use super::{CrewPolicy, SEEN_AFTER, Subject};

impl CrewPolicy {
    /// What a lineup that was proposed or decided settles.
    pub(crate) fn lineup(&mut self, lineup: &CrewLineup, now: Instant) -> Option<Subject> {
        let change = self.decisions.lineup(lineup, self.started);
        self.decided(&lineup.goal, change, now)
    }

    /// What goes by a change of what a goal asks.
    pub(super) fn decided(&mut self, goal: &str, change: Change, now: Instant) -> Option<Subject> {
        let subject = Subject::Decision(goal.to_owned());
        match change {
            Change::New => {
                self.checks.insert(subject, now + NEEDS_YOU_AFTER);
                None
            }
            Change::Gone => {
                self.checks.remove(&subject);
                Some(subject)
            }
            Change::Same => None,
        }
    }

    /// What waits for the person in a project changed: a thread newly handed to them is told,
    /// and a goal none waits in any more settles. Threads that waited before the daemon started
    /// are no news.
    pub(crate) fn inbox(&mut self, inbox: &CrewInbox, now: Instant) -> Vec<Subject> {
        let mut found: HashMap<String, Vec<(String, Timestamp)>> = HashMap::new();
        for item in &inbox.items {
            if let (CrewInboxKind::Thread, Some(goal)) = (item.kind, &item.goal) {
                found
                    .entry(goal.clone())
                    .or_default()
                    .push((item.key.clone(), item.at));
            }
        }
        let goals: BTreeSet<String> = self
            .threads
            .iter()
            .filter(|(_, (project, _))| *project == inbox.project)
            .map(|(goal, _)| goal.clone())
            .chain(found.keys().cloned())
            .collect();
        let mut settled = Vec::new();
        for goal in goals {
            let subject = Subject::Thread(goal.clone());
            let now_waiting = found.remove(&goal).unwrap_or_default();
            let before = self.threads.remove(&goal).map(|(_, keys)| keys);
            if now_waiting.is_empty() {
                if before.is_some() {
                    self.checks.remove(&subject);
                    settled.push(subject);
                }
                continue;
            }
            let is_new = now_waiting.iter().any(|(key, at)| {
                *at >= self.started && before.as_ref().is_none_or(|before| !before.contains(key))
            });
            if is_new {
                self.checks.insert(subject, now + NEEDS_YOU_AFTER);
            }
            let keys = now_waiting.into_iter().map(|(key, _)| key).collect();
            self.threads.insert(goal, (inbox.project.clone(), keys));
        }
        settled
    }

    pub(crate) fn alert(&mut self, alert: Alert, now: Instant) {
        if self.alerts.is_news(alert, now) {
            self.checks
                .insert(Subject::Alert(alert), now + NEEDS_YOU_AFTER);
        }
    }

    /// Workers that just became unavailable are looked at again; those back settle what was
    /// told. The first list says only how things are.
    pub(crate) fn workers(&mut self, workers: &[CrewWorker], now: Instant) -> Vec<Subject> {
        let states = workers
            .iter()
            .map(|worker| (worker.worker.clone(), worker.state))
            .collect();
        let Some(before) = self.workers.replace(states) else {
            return Vec::new();
        };
        let mut settled = Vec::new();
        for worker in workers {
            let was = before.get(&worker.worker);
            let was_down = was == Some(&CrewWorkerState::Unavailable);
            let is_down = worker.state == CrewWorkerState::Unavailable;
            let subject = Subject::Worker(worker.worker.clone());
            if is_down && !was_down && was.is_some() {
                self.checks.insert(subject, now + NEEDS_YOU_AFTER);
            } else if was_down && !is_down {
                self.checks.remove(&subject);
                settled.push(subject);
            }
        }
        let gone = before
            .into_keys()
            .filter(|worker| workers.iter().all(|one| one.worker != *worker))
            .map(Subject::Worker);
        for subject in gone {
            self.checks.remove(&subject);
            settled.push(subject);
        }
        settled
    }

    pub(crate) fn project_removed(&mut self, project: &str) -> Vec<Subject> {
        let mut settled = Vec::new();
        self.tasks.retain(|id, need| {
            let is_kept = need.project != project;
            if !is_kept {
                settled.push(Subject::Task(id.clone()));
            }
            is_kept
        });
        for subject in &settled {
            self.checks.remove(subject);
        }
        let of_goals = self.goals.iter().map(|(id, (_, of))| (id, of));
        let of_threads = self.threads.iter().map(|(id, (of, _))| (id, of));
        let gone: HashSet<String> = of_goals
            .chain(&self.replied)
            .chain(self.decisions.goals())
            .chain(of_threads)
            .filter(|(_, of)| *of == project)
            .map(|(id, _)| id.clone())
            .collect();
        for id in gone {
            settled.extend(self.goal_gone(&id));
        }
        settled
    }

    pub(crate) fn answered(&mut self, goal: &str, project: &str, now: Instant) {
        self.replied.insert(goal.to_owned(), project.to_owned());
        self.checks
            .insert(Subject::Reply(goal.to_owned()), now + SEEN_AFTER);
    }
}
