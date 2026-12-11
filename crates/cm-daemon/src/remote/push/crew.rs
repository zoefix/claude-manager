//! When something of 協作 happened that a phone may hear of (remote.md, 協作的通知), from the
//! crew's own events:
//!
//! - a task newly needs the person (`next: you`), as the app's reminder has it
//!   (`features/crew/attention/needsYou.ts`): another question of the same task is another need,
//!   each is told once, and none of before the daemon started;
//! - a goal itself newly waits for the person;
//! - a member of some project newly cannot work at all;
//! - 駕駛員 finished a turn that read the person's words, and nobody saw it;
//! - a goal asks the person something, or a lineup waits ([`super::crew_decisions`]);
//! - a thread of a goal's board is handed to the person (`crew.inbox`'s `thread`): told once
//!   for each new one, never with what was posted, taken down once none waits;
//! - something serious went wrong ([`super::crew_alerts`]);
//! - settled: take down what went out.
//!
//! What a goal waits for is kept once it was told ([`Told`]): a goal that still waits for it after
//! the daemon started again is no news, until it went on meanwhile.
//!
//! What needs the person must still do so five seconds later, as a conversation's does.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::time::Duration;

use cm_proto::{CrewGoal, CrewGoalState, CrewNext, CrewTask, CrewWorkerState, TeamMemberRef};
use cm_remote::api::CrewGoalNeed;
use jiff::Timestamp;
use tokio::time::Instant;

use super::crew_alerts::Alerts;
use super::crew_decisions::Decisions;
use super::crew_news::need_since;
pub(crate) use super::crew_news::{News, Subject, Told, need_key};
use super::policy::NEEDS_YOU_AFTER;
use crate::remote::crew::view::need_of;

/// Lineups, board threads, workers, alerts and projects: what is not one task's or goal's wait.
#[path = "crew_needs.rs"]
mod needs;

/// After 駕駛員's turn ended, whether it was seen is looked at this much later.
const SEEN_AFTER: Duration = Duration::from_secs(2);
/// Needs remembered as told.
const MAX_TOLD: usize = 4000;

struct TaskNeed {
    key: String,
    project: String,
}

/// What is known of the crew, and what waits to be told.
pub(crate) struct CrewPolicy {
    started: Timestamp,
    is_seeded: bool,
    told: HashSet<String>,
    told_order: VecDeque<String>,
    tasks: HashMap<String, TaskNeed>,
    /// What each goal waits for, and its project.
    goals: HashMap<String, (CrewGoalNeed, String)>,
    /// What each goal waits for that was told, and whether that is yet to be kept.
    told_goals: Told,
    is_told_new: bool,
    /// Of it, what an earlier daemon told and this one saw nothing of yet.
    before: Told,
    /// Goals whose 駕駛員 answered, and their projects.
    replied: HashMap<String, String>,
    decisions: Decisions,
    /// Of each goal, its project and the board threads handed to the person.
    threads: HashMap<String, (String, BTreeSet<String>)>,
    alerts: Alerts,
    workers: Option<HashMap<TeamMemberRef, CrewWorkerState>>,
    checks: BTreeMap<Subject, Instant>,
}

impl Default for CrewPolicy {
    fn default() -> Self {
        Self {
            started: Timestamp::now(),
            is_seeded: false,
            told: HashSet::new(),
            told_order: VecDeque::new(),
            tasks: HashMap::new(),
            goals: HashMap::new(),
            told_goals: Told::new(),
            is_told_new: false,
            before: Told::new(),
            replied: HashMap::new(),
            decisions: Decisions::default(),
            threads: HashMap::new(),
            alerts: Alerts::default(),
            workers: None,
            checks: BTreeMap::new(),
        }
    }
}

impl CrewPolicy {
    /// How things stood as the daemon started: nothing of it is news.
    pub(crate) fn seed(&mut self, tasks: &[CrewTask], goals: &[CrewGoal]) {
        if std::mem::replace(&mut self.is_seeded, true) {
            return;
        }
        for task in tasks {
            let at = need_since(task);
            if at < self.started {
                let key = need_key(task);
                self.tell(&key);
                self.tasks.insert(
                    task.id.clone(),
                    TaskNeed {
                        key,
                        project: task.project.clone(),
                    },
                );
            }
        }
        let is_there = |id: &String| goals.iter().any(|goal| goal.id == *id);
        self.before.retain(|id, _| is_there(id));
        self.is_told_new |= self.told_goals.len() != self.before.len();
        self.told_goals.clone_from(&self.before);
        for goal in goals {
            self.decisions.goal(goal, self.started);
            let Some(need) = need_of(goal) else {
                continue;
            };
            let was_told = self.before.remove(&goal.id) == Some(need);
            if was_told || goal.updated_at < self.started {
                self.goals
                    .insert(goal.id.clone(), (need, goal.project.clone()));
            }
        }
    }

    /// What an earlier daemon told, before anything else is heard.
    pub(crate) fn restore(&mut self, told: Told) {
        self.told_goals.clone_from(&told);
        self.before = told;
    }

    /// What is to be kept of what was told, when that changed.
    pub(crate) fn take_told(&mut self) -> Option<Told> {
        std::mem::take(&mut self.is_told_new).then(|| self.told_goals.clone())
    }

    /// The goal went on: what it waits for next is news.
    fn went_on(&mut self, goal: &str) {
        self.before.remove(goal);
        self.is_told_new |= self.told_goals.remove(goal).is_some();
    }

    pub(crate) fn is_seeded(&self) -> bool {
        self.is_seeded
    }

    fn tell(&mut self, key: &str) -> bool {
        if !self.told.insert(key.to_owned()) {
            return false;
        }
        self.told_order.push_back(key.to_owned());
        if self.told_order.len() > MAX_TOLD
            && let Some(oldest) = self.told_order.pop_front()
        {
            self.told.remove(&oldest);
        }
        true
    }

    /// What the change of a task settles.
    pub(crate) fn task(&mut self, task: &CrewTask, now: Instant) -> Option<Subject> {
        let subject = Subject::Task(task.id.clone());
        if task.next != CrewNext::You {
            self.checks.remove(&subject);
            return self.tasks.remove(&task.id).map(|_| subject);
        }
        let key = need_key(task);
        let is_known = self
            .tasks
            .get(&task.id)
            .is_some_and(|known| known.key == key);
        if !is_known {
            let at = need_since(task);
            if at < self.started {
                self.tell(&key);
            } else if !self.told.contains(&key) {
                self.checks.insert(subject, now + NEEDS_YOU_AFTER);
            }
            self.tasks.insert(
                task.id.clone(),
                TaskNeed {
                    key,
                    project: task.project.clone(),
                },
            );
        }
        None
    }

    /// Events were missed: `needing` are all tasks that need the person now, `goals` all that are
    /// not archived. What is of no other any more is settled.
    pub(crate) fn missed(
        &mut self,
        needing: &[CrewTask],
        goals: &[CrewGoal],
        now: Instant,
    ) -> Vec<Subject> {
        let gone: Vec<String> = self
            .tasks
            .keys()
            .filter(|id| needing.iter().all(|task| task.id != **id))
            .cloned()
            .collect();
        let mut settled = Vec::new();
        for id in gone {
            self.tasks.remove(&id);
            let subject = Subject::Task(id);
            self.checks.remove(&subject);
            settled.push(subject);
        }
        for task in needing {
            settled.extend(self.task(task, now));
        }
        let is_gone = |id: &String| goals.iter().all(|goal| goal.id != *id);
        let gone: HashSet<String> = self
            .goals
            .keys()
            .chain(self.replied.keys())
            .chain(self.told_goals.keys())
            .chain(self.decisions.goals().map(|(goal, _)| goal))
            .chain(self.threads.keys())
            .filter(|id| is_gone(id))
            .cloned()
            .collect();
        for id in gone {
            settled.extend(self.goal_gone(&id));
        }
        for goal in goals {
            settled.extend(self.goal(goal, now));
        }
        settled
    }

    /// The goal is archived, or is no more.
    fn goal_gone(&mut self, id: &str) -> Vec<Subject> {
        self.replied.remove(id);
        self.went_on(id);
        let mut settled = vec![Subject::Reply(id.to_owned())];
        if self.goals.remove(id).is_some() {
            settled.insert(0, Subject::Goal(id.to_owned()));
        }
        if self.decisions.remove(id) {
            settled.push(Subject::Decision(id.to_owned()));
        }
        if self.threads.remove(id).is_some() {
            settled.push(Subject::Thread(id.to_owned()));
        }
        for subject in &settled {
            self.checks.remove(subject);
        }
        settled
    }

    /// What the change of a goal settles.
    pub(crate) fn goal(&mut self, goal: &CrewGoal, now: Instant) -> Vec<Subject> {
        if goal.is_archived {
            return self.goal_gone(&goal.id);
        }
        let mut settled = self.waits(goal, now);
        let change = self.decisions.goal(goal, self.started);
        settled.extend(self.decided(&goal.id, change, now));
        settled
    }

    /// What the change of what a goal waits for settles.
    fn waits(&mut self, goal: &CrewGoal, now: Instant) -> Vec<Subject> {
        let subject = Subject::Goal(goal.id.clone());
        match need_of(goal) {
            None => {
                self.checks.remove(&subject);
                let was_known = self.goals.remove(&goal.id).is_some();
                // As the daemon starts it says nothing yet: only a lead that took it up went on.
                if was_known || goal.state == CrewGoalState::Running {
                    self.went_on(&goal.id);
                }
                was_known.then_some(subject).into_iter().collect()
            }
            Some(need) => {
                let before = self
                    .goals
                    .insert(goal.id.clone(), (need, goal.project.clone()));
                let was_told = self.before.remove(&goal.id) == Some(need);
                let is_new = before.is_none_or(|(before, _)| before != need);
                if is_new && !was_told {
                    self.checks.insert(subject, now + NEEDS_YOU_AFTER);
                }
                Vec::new()
            }
        }
    }

    /// What is to be told now, unless it no longer holds.
    pub(crate) fn due(&mut self, now: Instant) -> Vec<Subject> {
        let due: Vec<Subject> = self
            .checks
            .iter()
            .filter(|(_, at)| **at <= now)
            .map(|(subject, _)| subject.clone())
            .collect();
        due.into_iter()
            .filter(|subject| {
                self.checks.remove(subject);
                match subject {
                    Subject::Task(id) => {
                        let Some(key) = self.tasks.get(id).map(|need| need.key.clone()) else {
                            return false;
                        };
                        self.tell(&key)
                    }
                    Subject::Goal(id) => {
                        let Some((need, _)) = self.goals.get(id) else {
                            return false;
                        };
                        self.is_told_new |=
                            self.told_goals.insert(id.clone(), *need) != Some(*need);
                        true
                    }
                    Subject::Worker(_)
                    | Subject::Reply(_)
                    | Subject::Decision(_)
                    | Subject::Thread(_)
                    | Subject::Alert(_) => self.still_holds(subject),
                }
            })
            .collect()
    }

    /// Whether what `subject` told still needs the person.
    pub(crate) fn still_holds(&self, subject: &Subject) -> bool {
        match subject {
            Subject::Task(id) => self.tasks.contains_key(id),
            Subject::Goal(id) => self.goals.contains_key(id),
            Subject::Decision(id) => self.decisions.has(id),
            Subject::Thread(id) => self.threads.contains_key(id),
            Subject::Reply(_) | Subject::Alert(_) => true,
            Subject::Worker(worker) => self
                .workers
                .as_ref()
                .is_some_and(|workers| workers.get(worker) == Some(&CrewWorkerState::Unavailable)),
        }
    }

    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        self.checks.values().min().copied()
    }
}

#[cfg(test)]
#[path = "crew_tests.rs"]
mod tests;
