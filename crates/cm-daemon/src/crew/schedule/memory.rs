//! This computer's and the accounts' memory before a pass, with the leaf code of the old
//! scheduler (`team::scheduler::host`): what started within a minute may not show in a reading
//! yet and is counted besides.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{CrewShortage, CrewTaskState, InstanceState, TeamMemberRef};
use jiff::SignedDuration;
use tokio::time::Instant;

use super::plan::{AccountRoom, Room};
use crate::crew::Crew;
use crate::team::scheduler::health::{CONNECTING, Connections};
use crate::team::scheduler::host::{HostRoom, WARMUP, linux_memory};

/// Room the person's goal could not get is left for it this long, unless it asks again.
const WANTED_FOR: Duration = Duration::from_secs(15);
/// What a task of a member usually takes is read anew after this long.
const USUAL_FOR: Duration = Duration::from_secs(60);

#[derive(Debug, Default)]
pub(in crate::crew) struct Memory {
    /// What started lately, with what each takes.
    recent: Mutex<VecDeque<(Instant, u64)>>,
    /// What the person's goals wait for: nothing else takes it.
    wanted: Mutex<HashMap<String, (Instant, u64)>>,
    /// See [`Crew::hold_agents`].
    is_holding_agents: AtomicBool,
    /// See [`Crew::hold_passes`].
    held: AtomicUsize,
    /// What a task of each card usually takes, and when that was read.
    usual: Mutex<HashMap<String, (Instant, Option<SignedDuration>)>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Memory {
    pub(super) fn took(&self, now: Instant, cost: u64) {
        if cost > 0 {
            lock(&self.recent).push_back((now, cost));
        }
    }

    fn warming(&self, now: Instant) -> u64 {
        let mut recent = lock(&self.recent);
        while recent
            .front()
            .is_some_and(|(at, _)| now.duration_since(*at) > WARMUP)
        {
            recent.pop_front();
        }
        recent.iter().map(|(_, cost)| cost).sum()
    }

    pub(super) fn hold(&self) {
        self.held.fetch_add(1, Ordering::SeqCst);
    }

    pub(super) fn release(&self) {
        self.held.fetch_sub(1, Ordering::SeqCst);
    }

    pub(super) fn is_held(&self) -> bool {
        self.held.load(Ordering::SeqCst) > 0
    }

    /// What is known of those cards, and which of them must be read.
    pub(super) fn usual(
        &self,
        members: BTreeSet<String>,
        now: Instant,
    ) -> (HashMap<String, SignedDuration>, Vec<String>) {
        let usual = lock(&self.usual);
        let mut known = HashMap::new();
        let mut wanted = Vec::new();
        for member in members {
            match usual.get(&member) {
                Some((read, each)) if now.saturating_duration_since(*read) < USUAL_FOR => {
                    known.extend(each.map(|each| (member, each)));
                }
                _ => wanted.push(member),
            }
        }
        (known, wanted)
    }

    pub(super) fn remember_usual(&self, member: &str, each: Option<SignedDuration>, now: Instant) {
        lock(&self.usual).insert(member.to_owned(), (now, each));
    }

    fn want(&self, goal: &str, now: Instant, cost: u64) {
        lock(&self.wanted).insert(goal.to_owned(), (now, cost));
    }

    fn unwant(&self, goal: &str) {
        lock(&self.wanted).remove(goal);
    }

    /// What goals but `asking` wait for.
    fn wanted(&self, now: Instant, asking: Option<&str>) -> u64 {
        let mut wanted = lock(&self.wanted);
        wanted.retain(|_, (at, _)| now.saturating_duration_since(*at) <= WANTED_FOR);
        wanted
            .iter()
            .filter(|(goal, _)| Some(goal.as_str()) != asking)
            .map(|(_, (_, cost))| cost)
            .sum()
    }

    /// The room for one that asks: a person's goal, else anything (`None`).
    pub(super) async fn read(
        &self,
        crew: &Crew,
        accounts: &[InstanceId],
        asking: Option<&str>,
    ) -> Room {
        let capacities = futures::future::join_all(
            accounts
                .iter()
                .map(|account| crew.linux.read_capacity(*account)),
        )
        .await;
        let memory = {
            let linux = std::sync::Arc::clone(&crew.linux);
            tokio::task::spawn_blocking(move || linux.host_memory())
                .await
                .ok()
                .flatten()
        };
        let sizes = crew.account_memory(accounts).await;
        let now = Instant::now();
        let (agents, connecting) = crew.running(now);
        let rooms = accounts
            .iter()
            .zip(capacities)
            .map(|(account, capacity)| {
                let is_up = matches!(
                    crew.linux.state(*account),
                    InstanceState::Running | InstanceState::Starting { .. }
                );
                let room = AccountRoom {
                    capacity,
                    connections: Connections {
                        open: crew.linux.mcp_connections(*account),
                        connecting: connecting.get(account).copied().unwrap_or(0),
                    },
                    boot: if is_up {
                        0
                    } else {
                        sizes.get(account).copied().map_or(0, linux_memory)
                    },
                };
                (*account, room)
            })
            .collect();
        Room {
            host: HostRoom::new(
                memory,
                self.warming(now).saturating_add(self.wanted(now, asking)),
                agents,
            ),
            accounts: rooms,
            is_holding_agents: self.is_holding_agents.load(Ordering::Relaxed),
            ..Room::default()
        }
    }
}

impl Crew {
    /// Agents on this computer start nothing new, or may again (`open_files`); what runs goes on.
    pub(crate) fn hold_agents(&self, is_held: bool) {
        self.memory
            .is_holding_agents
            .store(is_held, Ordering::Relaxed);
        self.kick();
    }

    /// See [`crate::crew::lead_port::CrewForLead::admit_lead`]. The person's own may always start
    /// while no account's Linux runs, so it never waits for memory other programs hold, and one
    /// whose Linux runs already starts at once.
    pub(in crate::crew) async fn lead_short_of(
        &self,
        goal: &str,
        account: InstanceId,
        is_person: bool,
    ) -> Option<CrewShortage> {
        let _passing = self.passing.lock().await;
        let asking = is_person.then_some(goal);
        let room = self.memory.read(self, &[account], asking).await;
        let boot = room.accounts.get(&account).map_or(0, |room| room.boot);
        let mut short = room.short_for(&TeamMemberRef::Account(account), 0);
        if short.is_some() && is_person && (boot == 0 || !self.runs_any_linux().await) {
            short = None;
        }
        let now = Instant::now();
        if short.is_none() {
            self.memory.unwant(goal);
            self.memory.took(now, boot);
        } else if is_person {
            self.memory.want(goal, now, boot);
        }
        if let Some(short) = short {
            tracing::info!(goal, instance = %account, is_person, ?short, "a goal's lead waits for memory");
        }
        short
    }

    async fn runs_any_linux(&self) -> bool {
        self.store
            .call(|store| store.list_instances())
            .await
            .unwrap_or_default()
            .iter()
            .any(|instance| {
                matches!(
                    self.linux.state(instance.id),
                    InstanceState::Running | InstanceState::Starting { .. }
                )
            })
    }

    /// How many agents' runs go on, and each account's runs that just began.
    fn running(&self, now: Instant) -> (usize, std::collections::HashMap<InstanceId, usize>) {
        let state = self.state();
        let mut agents = 0;
        let mut connecting = std::collections::HashMap::new();
        for task in state.tasks.values() {
            let Some(run) = &task.live.run else { continue };
            match task.worker.account() {
                None => agents += 1,
                Some(account) => {
                    let is_new = now.saturating_duration_since(run.began) < CONNECTING;
                    if task.state == CrewTaskState::Working && is_new {
                        *connecting.entry(account).or_insert(0) += 1;
                    }
                }
            }
        }
        (agents, connecting)
    }

    /// Agents' runs on this computer, and the tasks that wait for its memory.
    pub(crate) fn host_load(&self) -> (u32, u32) {
        let state = self.state();
        let count = |is_it: fn(&crate::crew::board::Task) -> bool| {
            let count = state.tasks.values().filter(|task| is_it(task)).count();
            u32::try_from(count).unwrap_or(u32::MAX)
        };
        let agents =
            count(|task| task.live.run.is_some() && matches!(task.worker, TeamMemberRef::Agent(_)));
        let waiting = count(|task| {
            task.state == CrewTaskState::Waiting
                && task
                    .live
                    .wait
                    .as_ref()
                    .is_some_and(|wait| wait.short == Some(CrewShortage::Computer))
        });
        (agents, waiting)
    }

    async fn account_memory(
        &self,
        accounts: &[InstanceId],
    ) -> std::collections::HashMap<InstanceId, u32> {
        if accounts.is_empty() {
            return std::collections::HashMap::new();
        }
        self.store
            .call(|store| store.list_instances())
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|instance| (instance.id, instance.resources.memory_mib))
            .collect()
    }
}
