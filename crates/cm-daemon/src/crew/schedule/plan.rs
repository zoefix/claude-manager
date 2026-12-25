//! Which waiting tasks start now, and what each of the others waits for.

use std::collections::{HashMap, HashSet};

use cm_model::InstanceId;
use cm_proto::{
    CrewClosedHow, CrewShortage, CrewTaskState, CrewWait, CrewWaitReason, CrewWiderFolder,
    TeamMemberRef, TeamRestReason,
};
use jiff::Timestamp;

use super::super::State;
use super::super::board::Task;
use super::super::handin;
use super::super::workers::{Kind, SignIn, Worker};
use crate::team::scheduler::health::{Connections, room_hold};
use crate::team::scheduler::host::{AGENT_MEMORY, HostRoom};
use crate::team::scheduler::plan::WorkerKey;

/// When the tasks that wait are looked at again by themselves.
#[derive(Debug, Default)]
pub(in crate::crew) struct Waits {
    pub(super) any: bool,
    pub(super) needs_memory: bool,
    pub(super) earliest_rest: Option<Timestamp>,
}

/// What an account's Linux has left.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct AccountRoom {
    pub(super) capacity: Option<crate::team::linux::LinuxCapacity>,
    pub(super) connections: Connections,
    /// What booting it takes; none while it runs.
    pub(super) boot: u64,
}

/// What this computer and the accounts' Linux have left, as read before a pass.
#[derive(Debug, Default)]
pub(in crate::crew) struct Room {
    pub(super) host: HostRoom,
    pub(super) accounts: HashMap<InstanceId, AccountRoom>,
    /// This computer is close to its limit of open files: agents on it start nothing new.
    pub(super) is_holding_agents: bool,
    /// By goal, the account whose Linux makes its tasks' places.
    pub(super) git: HashMap<String, InstanceId>,
    /// The waiting tasks it was read for, with their workers; `None` is any.
    pub(super) tasks: Option<HashMap<String, TeamMemberRef>>,
    /// By goal and account, the folder wider than the project the account would need.
    pub(super) wider: HashMap<(String, InstanceId), CrewWiderFolder>,
}

impl Room {
    /// What a start on the task's worker takes before a reading shows it; the Linux of
    /// `booted` are counted already.
    pub(super) fn cost_of(
        &self,
        crew: &super::Crew,
        task: &str,
        booted: &mut HashSet<InstanceId>,
    ) -> u64 {
        let state = crew.state();
        let Some(task) = state.tasks.get(task) else {
            return 0;
        };
        let program = match task.worker {
            TeamMemberRef::Agent(_) => AGENT_MEMORY,
            TeamMemberRef::Account(_) | TeamMemberRef::Codex(_) | TeamMemberRef::Unknown => 0,
        };
        self.boots(task)
            .filter(|(account, _)| booted.insert(*account))
            .fold(program, |cost, (_, boot)| cost.saturating_add(boot))
    }

    /// The accounts whose Linux a start on the task boots, and what that takes: its worker's,
    /// and the one that makes its place.
    fn boots(&self, task: &Task) -> impl Iterator<Item = (InstanceId, u64)> {
        let worker = task.worker.account();
        let git = self.git.get(&task.goal).copied();
        worker
            .into_iter()
            .chain(git.filter(|git| Some(*git) != worker))
            .map(|account| {
                let boot = self.accounts.get(&account).map_or(0, |room| room.boot);
                (account, boot)
            })
            .filter(|(_, boot)| *boot > 0)
    }

    /// What only the person gives the task's account.
    fn wider_for(&self, task: &Task) -> Option<CrewWait> {
        let account = task.worker.account()?;
        let wider = self.wider.get(&(task.goal.clone(), account))?;
        Some(CrewWait {
            wider: Some(wider.clone()),
            ..CrewWait::of(CrewWaitReason::Folder)
        })
    }

    /// What the task is short of to start, after `starting` others on its account.
    fn short_of(&self, task: &Task, starting: usize) -> Option<CrewShortage> {
        if self.is_holding_agents && matches!(task.worker, TeamMemberRef::Agent(_)) {
            return Some(CrewShortage::Files);
        }
        let fits = self
            .boots(task)
            .all(|(account, boot)| self.host.admits_account(account, boot));
        if fits {
            self.short_for(&task.worker, starting)
        } else {
            Some(CrewShortage::Computer)
        }
    }

    /// What one more run on `worker` is short of, after `starting` of the account's.
    pub(super) fn short_for(
        &self,
        worker: &TeamMemberRef,
        starting: usize,
    ) -> Option<CrewShortage> {
        let fits = match worker.account() {
            None => self.host.admits_agent(),
            Some(account) => {
                let room = self.accounts.get(&account).copied().unwrap_or_default();
                match room_hold(room.capacity, room.connections, starting) {
                    Some(TeamRestReason::ConnectionsFull) => {
                        return Some(CrewShortage::Connections);
                    }
                    Some(_) => return Some(CrewShortage::Linux),
                    None => self.host.admits_account(account, room.boot),
                }
            }
        };
        (!fits).then_some(CrewShortage::Computer)
    }

    fn took(&self, task: &Task) {
        if let TeamMemberRef::Agent(agent) = &task.worker {
            self.host.took(&WorkerKey::Agent(agent.clone()), 0);
        }
        for (account, boot) in self.boots(task) {
            self.host.took(&WorkerKey::Account(account), boot);
        }
    }
}

/// Every waiting task in the order they start: `None` starts now, `Some` is what it waits for.
pub(super) fn decide(
    state: &State,
    room: &Room,
    rests: &HashMap<SignIn, Option<Timestamp>>,
    has_engine: bool,
) -> Vec<(String, Option<CrewWait>)> {
    let mut waiting: Vec<&Task> = state
        .tasks
        .values()
        .filter(|task| task.state == CrewTaskState::Waiting && !task.live.is_closing)
        .filter(|task| {
            room.tasks
                .as_ref()
                .is_none_or(|tasks| tasks.get(&task.id) == Some(&task.worker))
        })
        .collect();
    waiting.sort_by_key(|task| (task.rank, task.seq));
    // An agent's trouble is its every model family's.
    let is_trying = |sign_in: &SignIn| {
        [sign_in.clone(), sign_in.base()].iter().any(|sign_in| {
            state
                .workers
                .get(sign_in)
                .is_some_and(crate::crew::workers::Worker::is_trying)
        })
    };
    // Sign-ins whose one task is under way.
    let mut tried: HashSet<SignIn> = HashSet::new();
    let mut seats: HashMap<&str, u32> = HashMap::new();
    let mut capacities: HashMap<(&str, &str), u32> = HashMap::new();
    for task in state
        .tasks
        .values()
        .filter(|task| task.state == CrewTaskState::Working)
    {
        let sign_in = state.sign_in(task);
        if is_trying(&sign_in) {
            tried.insert(sign_in);
        }
        if let Some(member) = task.member.as_deref() {
            *seats.entry(member).or_default() += 1;
        }
        for capacity in used(state, task) {
            *capacities.entry(capacity).or_default() += 1;
        }
    }
    // In each account's Linux, of both that work there.
    let mut starting: HashMap<InstanceId, usize> = HashMap::new();
    let mut decisions = Vec::with_capacity(waiting.len());
    for task in waiting {
        let account = task.worker.account();
        let started = account.and_then(|account| starting.get(&account).copied());
        let started = started.unwrap_or(0);
        let sign_in = state.sign_in(task);
        let wait = wait_of(state, task, &seats, &capacities, rests.get(&sign_in))
            .or_else(|| {
                tried
                    .contains(&sign_in)
                    .then(|| CrewWait::of(CrewWaitReason::Resting))
            })
            .or_else(|| {
                if task.usable_run().is_some() {
                    return None;
                }
                if let Some(wait) = room.wider_for(task) {
                    return Some(wait);
                }
                let short = room.short_of(task, started)?;
                Some(CrewWait {
                    short: Some(short),
                    ..CrewWait::of(CrewWaitReason::Memory)
                })
            })
            // Only what nothing else holds waits for the pause.
            .or_else(|| {
                state
                    .paused
                    .is_some()
                    .then(|| CrewWait::of(CrewWaitReason::Paused))
            })
            // A run told to end is still going, or nothing can run yet.
            .or_else(|| {
                let is_ending = task.live.run.as_ref().is_some_and(|run| run.is_ending);
                (is_ending || !has_engine).then(|| CrewWait::of(CrewWaitReason::Seat))
            });
        if wait.is_none() {
            if is_trying(&sign_in) {
                tried.insert(sign_in);
            }
            if let Some(member) = task.member.as_deref() {
                *seats.entry(member).or_default() += 1;
            }
            for capacity in used(state, task) {
                *capacities.entry(capacity).or_default() += 1;
            }
            if task.usable_run().is_none() {
                if let Some(account) = account {
                    *starting.entry(account).or_default() += 1;
                }
                room.took(task);
            }
        }
        decisions.push((task.id.clone(), wait));
    }
    decisions
}

fn wait_of(
    state: &State,
    task: &Task,
    seats: &HashMap<&str, u32>,
    capacities: &HashMap<(&str, &str), u32>,
    rest: Option<&Option<Timestamp>>,
) -> Option<CrewWait> {
    if let Some(hold) = &task.live.hold {
        return Some(CrewWait {
            condition: Some(hold.condition.clone()),
            watch: Some(hold.watch.clone()),
            until: Some(hold.deadline),
            ..CrewWait::of(CrewWaitReason::Condition)
        });
    }
    let missing = missing(state, task);
    if !missing.is_empty() {
        let is_handed_in = missing
            .iter()
            .all(|id| state.tasks.get(id).is_some_and(handin::is_pending));
        let reason = if is_handed_in {
            CrewWaitReason::HandIn
        } else {
            CrewWaitReason::Dependency
        };
        return Some(CrewWait {
            tasks: missing,
            ..CrewWait::of(reason)
        });
    }
    if task.live.is_chat_busy {
        let (position, queue) = state.chat_place(&task.id).unzip();
        return Some(CrewWait {
            position,
            queue,
            ..CrewWait::of(CrewWaitReason::Chats)
        });
    }
    if let Some(until) = rest {
        // What it waits for is no limit's reset: the pilot is told what keeps its worker.
        let problem = match state.workers.get(&state.sign_in(task).base()) {
            Some(Worker {
                kind: Kind::Unavailable { problem, .. },
                ..
            }) => Some(*problem),
            _ => None,
        };
        return Some(CrewWait {
            until: *until,
            problem,
            ..CrewWait::of(CrewWaitReason::Resting)
        });
    }
    if let Some(until) = state.quota_hold(task) {
        return Some(CrewWait {
            until,
            ..CrewWait::of(CrewWaitReason::Quota)
        });
    }
    let has_seat = state.card(task).is_some_and(|card| {
        !card.is_held && seats.get(card.id.as_str()).copied().unwrap_or(0) < card.seats
    });
    if !has_seat {
        return Some(CrewWait::of(CrewWaitReason::Seat));
    }
    let project = state.project(&task.project)?;
    used(state, task)
        .into_iter()
        .find(|capacity| {
            let limit = project
                .view
                .capacities
                .iter()
                .find(|found| found.name == capacity.1)
                .map_or(u32::MAX, |found| found.limit);
            capacities.get(capacity).copied().unwrap_or(0) >= limit
        })
        .map(|(_, name)| CrewWait {
            capacity: Some(name.to_owned()),
            ..CrewWait::of(CrewWaitReason::Capacity)
        })
}

/// The tasks it depends on that are not merged, accepted or kept, nor let go of while handed in.
pub(super) fn missing(state: &State, task: &Task) -> Vec<String> {
    let mut seen = HashSet::new();
    task.depends_on
        .iter()
        .filter(|id| seen.insert(id.as_str()))
        .filter(|id| match state.tasks.get(*id) {
            Some(other) if handin::lets_go(other) => false,
            Some(other) => {
                other.state != CrewTaskState::Closed
                    || other
                        .closed
                        .as_ref()
                        .is_none_or(|closed| closed.how == CrewClosedHow::Discarded)
            }
            None => state
                .closed
                .get(*id)
                .is_none_or(|how| *how == CrewClosedHow::Discarded),
        })
        .cloned()
        .collect()
}

/// The project's capacities the task takes; one the project no longer has takes nothing.
pub(super) fn used<'a>(state: &'a State, task: &'a Task) -> Vec<(&'a str, &'a str)> {
    let Some(project) = state.project(&task.project) else {
        return Vec::new();
    };
    task.uses
        .iter()
        .filter_map(|name| {
            project.view.capacities.iter().find(|capacity| {
                super::super::directory::validate::is_same_name(&capacity.name, name)
            })
        })
        .map(|capacity| (task.project.as_str(), capacity.name.as_str()))
        .collect()
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
