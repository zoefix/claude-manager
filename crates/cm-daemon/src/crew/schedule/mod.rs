//! Starting waiting tasks (`docs/crew.md`〈規則〉): in order, each when what it waits for is
//! there. The member of a task is never chosen here, but where the person turned on that one
//! whose account is used up goes to the next ([`next_account`]).

mod memory;
mod moved;
mod next_account;
pub(super) mod plan;
mod queue;
pub(super) mod stuck;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{CrewEventKind, CrewTaskState, CrewWaitReason, CrewWiderFolder, TeamMemberRef};
use jiff::{SignedDuration, Timestamp};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

pub(super) use self::memory::Memory;
use self::moved::Moves;
use self::plan::Waits;
use super::Crew;
use super::board::state::Event;
use super::folder::{self, Need};
use super::workers::SignIn;

/// How often tasks that wait for memory are looked at again.
const MEMORY_EVERY: Duration = Duration::from_secs(15);
/// The longest sleep between passes while something waits.
const LONGEST: Duration = Duration::from_secs(60);
/// Of how many of a member's latest tasks a usual duration is taken.
const SAMPLES: u32 = 20;

/// While one is held, passes decide nothing: its holder passes once when done with many tasks.
pub(super) struct PassHold(Arc<Crew>);

impl Drop for PassHold {
    fn drop(&mut self) {
        self.0.memory.release();
    }
}

impl Crew {
    pub(super) fn hold_passes(self: &Arc<Self>) -> PassHold {
        self.memory.hold();
        PassHold(Arc::clone(self))
    }

    pub(super) fn start_scheduler(self: &Arc<Self>, shutdown: CancellationToken) {
        let crew = Arc::clone(self);
        tokio::spawn(async move {
            crew.restore_scopes().await;
            crew.restore_lineups().await;
            crew.restore_lead_first().await;
        });
        let crew = Arc::clone(self);
        let mut moves = Moves::new(self.events.subscribe());
        tokio::spawn(async move {
            loop {
                moves.go_on(&crew).await;
                let next = crew.pass().await;
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    () = crew.wake.notified() => {}
                    () = moves.ended() => {}
                    () = sleep_until(next) => {}
                }
            }
        });
    }

    /// Starts what can start; when to look again by itself.
    pub(super) async fn pass(self: &Arc<Self>) -> Option<Instant> {
        let crew = Arc::clone(self);
        self.finish(async move { crew.pass_now().await })
            .await
            .flatten()
    }

    async fn pass_now(self: &Arc<Self>) -> Option<Instant> {
        let _passing = self.passing.lock().await;
        if self.is_closing() || self.memory.is_held() {
            return None;
        }
        self.go_to_next_accounts().await;
        let tasks = self.waiting_now();
        if tasks.is_empty() {
            return None;
        }
        let workers: BTreeSet<TeamMemberRef> = tasks.values().cloned().collect();
        let workers: Vec<TeamMemberRef> = workers.into_iter().collect();
        self.tell_newly_stuck().await;
        let usual = self.usual_durations().await;
        let room = plan::Room {
            // One that came to wait since, or for another, has its own pass: nothing was read
            // for it.
            tasks: Some(tasks),
            ..self.read_room(workers.clone()).await
        };
        let now = Timestamp::now();
        let (admitted, changed, next) = {
            let mut state = self.state();
            let rests = self.rests(&state, now);
            let mut decisions = plan::decide(&state, &room, &rests, self.engine.get().is_some());
            queue::describe(&state, &mut decisions, &usual, now);
            let mut admitted = Vec::new();
            let mut changed = Vec::new();
            let mut waits = Waits::default();
            for (id, decision) in decisions {
                let Some(task) = state.tasks.get_mut(&id) else {
                    continue;
                };
                match decision {
                    None => {
                        if task.apply(Event::Start, now).is_ok() {
                            admitted.push(id);
                        }
                    }
                    Some(wait) => {
                        waits.add(&wait);
                        if task.live.wait.as_ref() != Some(&wait) {
                            task.live.wait = Some(wait);
                            changed.push(id);
                        }
                    }
                }
            }
            (admitted, changed, waits.next(now))
        };
        for id in changed {
            self.publish_task(&id);
        }
        let mut booted = HashSet::new();
        for id in admitted {
            let cost = room.cost_of(self, &id, &mut booted);
            self.memory.took(Instant::now(), cost);
            self.launch(&id).await;
            // A verification that starts: its author says so (`review::verify`).
            self.verify_follows(&id).await;
        }
        next
    }

    /// What a task of each card with waiting tasks usually takes, read at most once a minute.
    async fn usual_durations(&self) -> HashMap<String, SignedDuration> {
        let members: BTreeSet<String> = self
            .state()
            .tasks
            .values()
            .filter(|task| task.state == CrewTaskState::Waiting)
            .filter_map(|task| task.member.clone())
            .collect();
        let now = Instant::now();
        let (mut usual, wanted) = self.memory.usual(members, now);
        if wanted.is_empty() {
            return usual;
        }
        let read = self
            .store
            .call(move |store| {
                wanted
                    .into_iter()
                    .map(|member| {
                        let seconds = store.crew_member_run_seconds(&member, SAMPLES)?;
                        Ok((member, seconds))
                    })
                    .collect::<Result<Vec<_>, cm_store::StoreError>>()
            })
            .await;
        for (member, seconds) in read.unwrap_or_default() {
            let each = queue::typical(seconds);
            self.memory.remember_usual(&member, each, now);
            usual.extend(each.map(|each| (member, each)));
        }
        usual
    }

    /// The tasks that wait, with their workers.
    fn waiting_now(&self) -> HashMap<String, TeamMemberRef> {
        self.state()
            .tasks
            .values()
            .filter(|task| task.state == CrewTaskState::Waiting)
            .map(|task| (task.id.clone(), task.worker.clone()))
            .collect()
    }

    /// Until when each sign-in the waiting tasks need rests; `None` inside is without a known
    /// end.
    fn rests(&self, state: &super::State, now: Timestamp) -> HashMap<SignIn, Option<Timestamp>> {
        state
            .tasks
            .values()
            .filter(|task| task.state == CrewTaskState::Waiting)
            .map(|task| state.sign_in(task))
            .collect::<HashSet<SignIn>>()
            .into_iter()
            .filter_map(|sign_in| {
                let until = self.rest_of(state, &sign_in, now)?;
                Some((sign_in, until))
            })
            .collect()
    }

    /// What was working when the last daemon ended goes on in its conversation, unless all
    /// work is paused; the scheduler staggers it as memory allows.
    pub(super) async fn resume_after_restart(&self) {
        let stopped: Vec<String> = {
            let mut state = self.state();
            let now = Timestamp::now();
            state
                .tasks
                .values_mut()
                .filter(|task| task.state == CrewTaskState::Working)
                .filter_map(|task| {
                    task.apply(Event::Wait, now).ok()?;
                    Some(task.id.clone())
                })
                .collect()
        };
        for id in &stopped {
            self.keep(id).await;
            self.note(
                id,
                CrewEventKind::Retried,
                None,
                Some("Claude Manager was restarted; it goes on in its conversation".into()),
            )
            .await;
        }
        if !stopped.is_empty() {
            tracing::info!(count = stopped.len(), "tasks go on after a restart");
        }
    }

    /// What there is room for, read now: the workers' accounts, and those whose Linux makes the
    /// tasks' places.
    async fn read_room(&self, workers: Vec<TeamMemberRef>) -> plan::Room {
        let goals: BTreeSet<String> = {
            let state = self.state();
            state
                .tasks
                .values()
                .filter(|task| task.state == CrewTaskState::Waiting && task.usable_run().is_none())
                .map(|task| task.goal.clone())
                .collect()
        };
        let git = self.git_accounts(goals).await;
        let accounts: BTreeSet<InstanceId> = workers
            .iter()
            .filter_map(TeamMemberRef::account)
            .chain(git.values().copied())
            .collect();
        let accounts: Vec<InstanceId> = accounts.into_iter().collect();
        plan::Room {
            git,
            wider: self.read_wider().await,
            ..self.memory.read(self, &accounts, None).await
        }
    }

    /// The account whose Linux makes the places of each goal's tasks.
    async fn git_accounts(&self, goals: BTreeSet<String>) -> HashMap<String, InstanceId> {
        let mut git = HashMap::new();
        for goal in goals {
            if let Ok(found) = self.goal_git(&goal)
                && let Some(account) = self.repos.account(found).await
            {
                git.insert(goal, account);
            }
        }
        git
    }

    /// The folders only the person gives, for the accounts of tasks that wait. One that cannot
    /// be read now is asked for as the task starts.
    async fn read_wider(&self) -> HashMap<(String, InstanceId), CrewWiderFolder> {
        let wanted: HashSet<(String, InstanceId)> = {
            let state = self.state();
            state
                .tasks
                .values()
                .filter(|task| task.state == CrewTaskState::Waiting && task.usable_run().is_none())
                .filter_map(|task| Some((task.goal.clone(), task.worker.account()?)))
                .collect()
        };
        self.wider_for(wanted).await
    }

    /// The same for each goal's tasks on an account.
    async fn wider_for(
        &self,
        wanted: HashSet<(String, InstanceId)>,
    ) -> HashMap<(String, InstanceId), CrewWiderFolder> {
        if wanted.is_empty() {
            return HashMap::new();
        }
        let Ok(records) = self.store.call(|store| store.list_folders()).await else {
            return HashMap::new();
        };
        wanted
            .into_iter()
            .filter_map(|(goal, account)| {
                let git = self.goal_git(&goal).ok()?;
                let place = git.placed.repository.as_ref().unwrap_or(&git.folder);
                match folder::need(Path::new(place), &git.folders, &records, account) {
                    Need::Wider(record) => {
                        let name = self.state().account_name(account);
                        let wider = CrewWiderFolder {
                            folder: record.folder.id,
                            path: record.folder.path.clone(),
                            account,
                            name: name.unwrap_or_default(),
                        };
                        Some(((goal, account), wider))
                    }
                    Need::Nothing | Need::Give(_) | Need::NotShared => None,
                }
            })
            .collect()
    }
}

async fn sleep_until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at.min(Instant::now() + LONGEST)).await,
        None => std::future::pending().await,
    }
}

impl Waits {
    fn next(&self, now: Timestamp) -> Option<Instant> {
        let clock = Instant::now();
        let rest = self.earliest_rest.map(|until| {
            let left = until.duration_since(now).unsigned_abs();
            clock + left + Duration::from_secs(1)
        });
        let memory = self.needs_memory.then(|| clock + MEMORY_EVERY);
        let any = self.any.then(|| clock + LONGEST);
        [rest, memory, any].into_iter().flatten().min()
    }

    fn add(&mut self, wait: &cm_proto::CrewWait) {
        self.any = true;
        self.needs_memory |= wait.reason == CrewWaitReason::Memory;
        if matches!(wait.reason, CrewWaitReason::Resting | CrewWaitReason::Quota)
            && let Some(until) = wait.until
        {
            self.earliest_rest = Some(self.earliest_rest.map_or(until, |kept| kept.min(until)));
        }
    }
}
