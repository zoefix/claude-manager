//! Accounts and agents as the crew sees them: at a usage limit, or unable to work at all
//! (`docs/crew.md`〈失敗〉). Their tasks wait meanwhile and go on by themselves.

mod agents;
mod back;
mod chats;
mod choice;
mod codex;
mod families;
mod forecast;
mod hold;
mod quota;
mod sign_in;
mod trouble;
mod view;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use cm_model::{Instance, Provider};
use cm_proto::{
    ApiError, ClaudeEngine, CrewProblem, CrewWorker, EndTeamRest, TeamMemberRef, TeamQuotaReading,
};
use cm_store::CrewWorkerStateRecord;
use jiff::{SignedDuration, Timestamp};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

pub(crate) use self::agents::AgentReading;
pub(in crate::crew) use self::choice::Given;
pub(in crate::crew) use self::codex::{Codex, limited_until as codex_limited_until};
pub(crate) use self::sign_in::SignIn;
use self::sign_in::is_persons;
pub(in crate::crew) use self::trouble::{Recovers, trouble};
use super::board::record::{from_word, word};
use super::engine::ORG_SETTINGS_DETAIL;
use super::{Crew, State};
use crate::team::quota::Standing;

/// How long a worker rests when nothing says when its limit resets.
const UNKNOWN_REST: SignedDuration = SignedDuration::from_hours(1);
/// A rest that readings since say is over is tried again at most this often.
const READ_AGAIN: SignedDuration = SignedDuration::from_mins(30);
/// Waits before a worker that cannot work is checked again: longer each time it still cannot.
const FIRST_CHECK: Duration = Duration::from_secs(60);
const LAST_CHECK: Duration = Duration::from_secs(30 * 60);
const CHECK_EVERY: Duration = Duration::from_secs(15);

/// What a 駕駛員's `wake` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::crew) enum Wake {
    /// One of its tasks tries now.
    Tried,
    /// Nothing holds it that a wake ends.
    Nothing,
    /// Its organization's settings were tried less than [`trouble::RETRY_EVERY`] ago.
    TooSoon,
}

/// What a sign-in's latest readings say.
#[derive(Debug, Default, PartialEq, Eq)]
struct Stood {
    windows: Vec<TeamQuotaReading>,
    /// It is at a limit: until when, as far as known.
    limited: Option<Option<Timestamp>>,
}

impl From<Standing> for Stood {
    fn from(standing: Standing) -> Self {
        Self {
            limited: standing.limited.map(|(_, until)| Some(until)),
            windows: standing.windows,
        }
    }
}

/// What else keeps tasks from starting: quota nearly used up, and conversations all in use.
#[derive(Default)]
pub(super) struct Capacity {
    quota: quota::Holds,
    chats: chats::Waiting,
}

/// A worker at a limit, or that cannot work.
#[derive(Debug, Clone)]
pub(super) struct Worker {
    pub(super) kind: Kind,
    pub(super) detail: String,
    /// Goals whose 駕駛員 was told.
    pub(super) told: HashSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// `shown`: the reset its limit named; `since`: when it began.
    Resting {
        until: Timestamp,
        shown: Option<Timestamp>,
        since: Timestamp,
    },
    /// It rested for a limit whose end nobody named: one of its tasks tries first, and the rest
    /// go on once that got somewhere.
    Trying,
    Unavailable {
        problem: CrewProblem,
        /// When it first could not work, this time.
        since: Timestamp,
        check_at: Instant,
        wait: Duration,
        /// Its sign-in was seen ended: it is back as soon as that is over.
        is_seen_ended: bool,
        /// Its check passed and its tasks try again: it is back once one works.
        is_trying: bool,
    },
}

impl Worker {
    /// One task at a time may start on it.
    pub(super) fn is_trying(&self) -> bool {
        self.kind == Kind::Trying || self.is_trying_settings()
    }

    /// Settings its organization requires did not load, which no check can see: only a run
    /// tells whether they do now.
    fn is_trying_settings(&self) -> bool {
        matches!(
            self.kind,
            Kind::Unavailable {
                problem: CrewProblem::OrgSettings,
                is_trying: true,
                ..
            }
        )
    }

    /// Settings its organization requires do not load, whether or not a task tries now.
    pub(super) fn lacks_org_settings(&self) -> bool {
        matches!(
            self.kind,
            Kind::Unavailable {
                problem: CrewProblem::OrgSettings,
                ..
            }
        )
    }

    /// Only a person ends it.
    pub(super) fn needs_person(&self) -> bool {
        matches!(
            self.kind,
            Kind::Unavailable {
                problem,
                is_trying: false,
                ..
            } if is_persons(problem)
        )
    }
}

/// The workers an account is, Claude first, each with what the crew calls it.
fn account_workers(account: &Instance) -> impl Iterator<Item = (TeamMemberRef, String)> {
    let provided = Provider::ALL.into_iter().filter(|own| account.has(*own));
    provided.map(|own| (TeamMemberRef::of(account.id, own), account.worker_name(own)))
}

/// The workers' states an earlier daemon kept.
pub(super) fn recall(records: Vec<CrewWorkerStateRecord>) -> HashMap<SignIn, Worker> {
    records
        .into_iter()
        .filter_map(|record| {
            let kind = if record.state == "resting" {
                Kind::Resting {
                    until: record.until.unwrap_or(record.since + UNKNOWN_REST),
                    shown: record.until,
                    since: record.since,
                }
            } else {
                Kind::Unavailable {
                    problem: from_word(record.problem.as_deref()?)?,
                    since: record.since,
                    check_at: Instant::now() + FIRST_CHECK,
                    wait: FIRST_CHECK,
                    is_seen_ended: false,
                    is_trying: false,
                }
            };
            Some((
                SignIn::of_key(&record.worker)?,
                Worker {
                    kind,
                    detail: record.detail.unwrap_or_default(),
                    told: HashSet::new(),
                },
            ))
        })
        .collect()
}

impl Crew {
    /// Until when `worker` rests, if it does; `None` inside is without a known end. Its own
    /// readings of a limit count as a limit a task met.
    pub(in crate::crew) fn rest_of(
        &self,
        state: &State,
        sign_in: &SignIn,
        now: Timestamp,
    ) -> Option<Option<Timestamp>> {
        if let Some(Kind::Unavailable {
            is_trying: false, ..
        }) = state.workers.get(&sign_in.base()).map(|found| found.kind)
        {
            return Some(None);
        }
        self.limit_of(state, sign_in, now)
    }

    /// Until when the worker is at a usage limit, if it is.
    pub(super) fn limit_of(
        &self,
        state: &State,
        sign_in: &SignIn,
        now: Timestamp,
    ) -> Option<Option<Timestamp>> {
        let resting = |sign_in: &SignIn| match state.workers.get(sign_in).map(|found| found.kind) {
            // Without a known end it rests until one task is let through.
            Some(Kind::Resting { until, shown, .. }) if until > now || shown.is_none() => {
                Some(shown)
            }
            _ => None,
        };
        // A rest of the whole agent holds each of its model families too.
        let rest = resting(sign_in).or_else(|| {
            sign_in
                .family
                .is_some()
                .then(|| resting(&sign_in.base()))
                .flatten()
        });
        if rest.is_some() {
            return rest;
        }
        // An account's readings are Claude Code's own sign-in's.
        if sign_in.is_second {
            return None;
        }
        let until = self.read_limits(sign_in, now).limited?;
        until.is_none_or(|until| until > now).then_some(until)
    }

    /// What `sign_in`'s readings say of the windows that limit it.
    fn read_limits(&self, sign_in: &SignIn, now: Timestamp) -> Stood {
        match &sign_in.worker {
            TeamMemberRef::Account(account) => self.team.standing(*account).into(),
            TeamMemberRef::Codex(account) => self.codex_stood(*account, now),
            TeamMemberRef::Agent(agent) => self
                .team
                .agent_limits(agent, sign_in.family.as_deref(), now)
                .into(),
            TeamMemberRef::Unknown => Stood::default(),
        }
    }

    /// Whether readings taken after `since` say `sign_in` is at no limit: its rest may be over
    /// before the reset it named, as when its account got more usage or is another one now.
    fn is_read_free(&self, sign_in: &SignIn, since: Timestamp, now: Timestamp) -> bool {
        if sign_in.is_second {
            return false;
        }
        let stood = self.read_limits(sign_in, now);
        let mut windows = stood.windows.iter();
        stood.limited.is_none() && windows.any(|reading| reading.observed_at > since)
    }

    /// The worker is at its usage limit, until it resets when that is known.
    pub(super) async fn worker_limited(
        &self,
        sign_in: &SignIn,
        until: Option<Timestamp>,
        detail: &str,
    ) {
        let record = self.note_limited(sign_in, until, detail);
        // It reached its service, so it is signed in: its usage is read while it rests.
        self.team.note_agent_sign_in(&sign_in.worker, true);
        self.keep_worker(record).await;
    }

    fn note_limited(
        &self,
        sign_in: &SignIn,
        until: Option<Timestamp>,
        detail: &str,
    ) -> CrewWorkerStateRecord {
        let now = Timestamp::now();
        let record = {
            let mut state = self.state();
            let kept = state.workers.get(sign_in).cloned();
            let is_same = kept.as_ref().is_some_and(
                |kept| matches!(kept.kind, Kind::Resting { until: kept, .. } if kept > now),
            );
            let told = kept
                .filter(|_| is_same)
                .map(|kept| kept.told)
                .unwrap_or_default();
            let found = Worker {
                kind: Kind::Resting {
                    until: until.unwrap_or(now + UNKNOWN_REST),
                    shown: until,
                    since: now,
                },
                detail: detail.to_owned(),
                told,
            };
            state.workers.insert(sign_in.clone(), found);
            CrewWorkerStateRecord {
                worker: sign_in.key(),
                state: "resting".into(),
                until,
                problem: None,
                detail: Some(detail.to_owned()),
                since: now,
            }
        };
        tracing::info!(worker = %record.worker, "a worker of the crew is at its usage limit");
        record
    }

    /// The worker as a whole cannot go on.
    pub(super) async fn worker_unavailable(
        &self,
        sign_in: &SignIn,
        problem: CrewProblem,
        detail: &str,
    ) {
        let record = self.note_unavailable(sign_in, problem, detail);
        self.keep_worker(record).await;
    }

    fn note_unavailable(
        &self,
        sign_in: &SignIn,
        problem: CrewProblem,
        detail: &str,
    ) -> CrewWorkerStateRecord {
        // Trouble is the whole agent's, whatever model its task ran.
        let sign_in = &sign_in.base();
        let now = Timestamp::now();
        let record = {
            let mut state = self.state();
            let kept = state.workers.get(sign_in).cloned();
            // The same trouble again after a try: told already, and checked later each time.
            let (wait, told, since) = match kept {
                Some(Worker {
                    kind:
                        Kind::Unavailable {
                            problem: kept_problem,
                            since,
                            wait,
                            is_trying,
                            ..
                        },
                    told,
                    ..
                }) if kept_problem == problem => {
                    let wait = if is_trying {
                        (wait * 2).min(LAST_CHECK)
                    } else {
                        wait
                    };
                    (wait, told, since)
                }
                _ => (FIRST_CHECK, HashSet::new(), now),
            };
            state.workers.insert(
                sign_in.clone(),
                Worker {
                    kind: Kind::Unavailable {
                        problem,
                        since,
                        check_at: Instant::now() + wait,
                        wait,
                        is_seen_ended: false,
                        is_trying: false,
                    },
                    detail: detail.to_owned(),
                    told,
                },
            );
            CrewWorkerStateRecord {
                worker: sign_in.key(),
                state: "unavailable".into(),
                until: None,
                problem: Some(word(&problem)),
                detail: Some(detail.to_owned()),
                since,
            }
        };
        if matches!(
            problem,
            CrewProblem::SignedOut | CrewProblem::NeedsAuthorization
        ) {
            match &sign_in.worker {
                TeamMemberRef::Account(account) => self.linux.recheck_sign_in(*account),
                TeamMemberRef::Codex(account) => self.codex.doubt(*account),
                TeamMemberRef::Agent(_) | TeamMemberRef::Unknown => {}
            }
        }
        if problem == CrewProblem::SignedOut {
            self.team.note_agent_sign_in(&sign_in.worker, false);
        }
        tracing::warn!(worker = %record.worker, ?problem, "a worker of the crew cannot work");
        record
    }

    async fn keep_worker(&self, record: CrewWorkerStateRecord) {
        if let Some(sign_in) = SignIn::of_key(&record.worker) {
            self.publish_tasks_of_worker(&sign_in.worker);
        }
        let saved = self
            .store
            .call(move |store| store.save_crew_worker_state(&record))
            .await;
        if let Err(error) = saved {
            tracing::warn!(code = %error.code, "could not keep a worker's state");
        }
        self.tell_workers();
        self.kick();
        if let Some(lead) = self.lead() {
            lead.recheck();
        }
    }

    /// A turn of the worker ended well: whatever held it is over.
    pub(super) fn worker_worked(&self, sign_in: &SignIn) {
        self.team.note_agent_sign_in(&sign_in.worker, true);
        self.worker_held(sign_in, |kind| {
            matches!(kind, Kind::Unavailable { .. } | Kind::Trying)
        });
        // Its agent got somewhere: what held the agent as a whole is over too.
        if sign_in.family.is_some() {
            self.worker_held(&sign_in.base(), |kind| {
                matches!(kind, Kind::Unavailable { .. } | Kind::Trying)
            });
        }
    }

    /// Its model answered in the middle of a turn: it is at no limit any more, and has the
    /// settings it requires.
    pub(super) fn worker_answers(&self, sign_in: &SignIn) {
        self.worker_held(sign_in, |kind| {
            matches!(
                kind,
                Kind::Trying
                    | Kind::Unavailable {
                        problem: CrewProblem::OrgSettings,
                        is_trying: true,
                        ..
                    }
            )
        });
    }

    fn worker_held(&self, sign_in: &SignIn, is_over: impl Fn(Kind) -> bool) {
        let ended = {
            let mut state = self.state();
            match state.workers.get(sign_in).map(|found| found.kind) {
                Some(kind) if is_over(kind) => state.workers.remove(sign_in),
                _ => None,
            }
        };
        if let Some(ended) = ended {
            self.worker_back(sign_in, ended);
        }
    }

    fn forget_worker_state(&self, sign_in: &SignIn) {
        self.publish_tasks_of_worker(&sign_in.worker);
        let (store, key) = (self.store.clone(), sign_in.key());
        tokio::spawn(async move {
            let _ = store
                .call(move |store| store.clear_crew_worker_state(&key))
                .await;
        });
        self.tell_workers();
        self.kick();
        if let Some(lead) = self.lead() {
            lead.recheck();
        }
    }

    /// Usage readings a run reported, kept where every other reading is.
    pub(super) fn heard_quota(&self, sign_in: &SignIn, readings: Vec<TeamQuotaReading>) {
        if readings.is_empty() {
            return;
        }
        if sign_in.is_second {
            // Nothing else reads the second sign-in's usage; the account's readings are the
            // other's.
            if let TeamMemberRef::Account(account) = sign_in.worker {
                self.state().second_windows.insert(account, readings);
                self.tell_workers();
                if let Some(crew) = self.arc() {
                    tokio::spawn(async move { crew.watch_quota().await });
                }
            }
            return;
        }
        let (team, worker) = (Arc::clone(&self.team), sign_in.worker.clone());
        tokio::spawn(async move { team.observe_readings(&worker, readings).await });
        self.tell_workers();
    }

    /// `crew.endRest`: tries a worker again now.
    pub(crate) async fn end_rest(
        self: &Arc<Self>,
        params: EndTeamRest,
    ) -> Result<Vec<CrewWorker>, ApiError> {
        let worker = params
            .worker()
            .ok_or_else(|| ApiError::invalid_request("name an account or an agent"))?;
        let mut sign_ins = vec![SignIn::from(&worker)];
        if let TeamMemberRef::Account(account) = worker {
            sign_ins.push(SignIn::second_of(account));
        }
        sign_ins.extend(self.state().capacity.quota.families_of(&worker));
        // "Start anyway" for what is nearly full, noted from the readings before they lift.
        for sign_in in &sign_ins {
            self.start_anyway(sign_in).await;
        }
        self.lift_readings(&worker).await;
        // Each of its model families' rests too.
        let kept: Vec<SignIn> = self
            .state()
            .workers
            .keys()
            .filter(|sign_in| sign_in.worker == worker)
            .cloned()
            .collect();
        for sign_in in kept {
            let ended = self.state().workers.remove(&sign_in);
            if let Some(ended) = ended {
                self.worker_back(&sign_in, ended);
            }
        }
        if let Some(lead) = self.lead() {
            lead.try_again(&worker);
        }
        self.watch_quota().await;
        self.pass().await;
        self.workers().await
    }

    /// `worker`'s readings at a limit, or close to one, read as not yet read.
    async fn lift_readings(&self, worker: &TeamMemberRef) {
        match worker {
            TeamMemberRef::Codex(account) => self.codex.lift(*account),
            TeamMemberRef::Account(_) | TeamMemberRef::Agent(_) | TeamMemberRef::Unknown => {
                self.team.lift_readings(worker).await;
            }
        }
    }

    /// A 駕駛員's `members` with `wake`: a worker at a usage limit is read as not yet read, and
    /// one of its tasks (one of each model family's) tries now; the rest follow once that got
    /// somewhere. One whose organization's settings did not load is tried again too, at most
    /// once in a while. What is nearly full still holds it, and other trouble stays the
    /// person's.
    pub(in crate::crew) async fn wake_worker(self: &Arc<Self>, worker: &TeamMemberRef) -> Wake {
        let retried = self.retry_settings(worker);
        if retried == Some(true) {
            tracing::info!(worker = %worker.key(), "a 駕駛員 has a worker whose settings did not load try now");
            self.check_workers_now().await;
        }
        let now = Timestamp::now();
        let is_read_limited = match worker {
            TeamMemberRef::Account(_) | TeamMemberRef::Codex(_) | TeamMemberRef::Unknown => {
                let own = SignIn::from(worker);
                self.read_limits(&own, now).limited.is_some()
            }
            TeamMemberRef::Agent(agent) => self
                .team
                .agent_standing(agent, now)
                .windows
                .iter()
                .any(|reading| reading.is_limited),
        };
        let woken: Vec<SignIn> = {
            let mut state = self.state();
            let mut woken = Vec::new();
            for (sign_in, found) in &mut state.workers {
                if sign_in.worker == *worker && matches!(found.kind, Kind::Resting { .. }) {
                    found.kind = Kind::Trying;
                    woken.push(sign_in.clone());
                }
            }
            let base = SignIn::from(worker);
            if is_read_limited && !state.workers.contains_key(&base) {
                state.workers.insert(
                    base.clone(),
                    Worker {
                        kind: Kind::Trying,
                        detail: String::new(),
                        told: HashSet::new(),
                    },
                );
                woken.push(base);
            }
            woken
        };
        if woken.is_empty() {
            return match retried {
                Some(true) => Wake::Tried,
                Some(false) => Wake::TooSoon,
                None => Wake::Nothing,
            };
        }
        tracing::info!(worker = %worker.key(), "a 駕駛員 has a resting worker try now");
        self.lift_readings(worker).await;
        for sign_in in &woken {
            // Kept as resting no more: a limit met again is kept anew.
            let (store, key) = (self.store.clone(), sign_in.key());
            let _ = store
                .call(move |store| store.clear_crew_worker_state(&key))
                .await;
        }
        self.publish_tasks_of_worker(worker);
        self.tell_workers();
        if let Some(lead) = self.lead() {
            lead.try_again(worker);
        }
        self.watch_quota().await;
        self.pass().await;
        Wake::Tried
    }

    /// Looks whether workers that could not work can again, and whether rests are over.
    pub(super) fn start_worker_checks(self: &Arc<Self>, shutdown: CancellationToken) {
        let crew = Arc::clone(self);
        let mut codex = self.codex.changes();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    // Its sign-in may have ended, or somebody signed in again.
                    Ok(_) = codex.recv() => {}
                    () = tokio::time::sleep(CHECK_EVERY) => {}
                }
                crew.check_workers_now().await;
            }
        });
    }

    pub(super) async fn check_workers_now(self: &Arc<Self>) {
        let (now, clock) = (Timestamp::now(), Instant::now());
        let (due, rested, trying) = {
            let mut state = self.state();
            let mut due = Vec::new();
            let mut rested = Vec::new();
            let mut trying = Vec::new();
            for (worker, found) in &mut state.workers {
                match &mut found.kind {
                    Kind::Resting {
                        until,
                        shown: Some(_),
                        ..
                    } if *until <= now => rested.push(worker.clone()),
                    Kind::Resting {
                        until, shown: None, ..
                    } if *until <= now => {
                        found.kind = Kind::Trying;
                        trying.push(worker.clone());
                    }
                    // Read since at no limit: one of its tasks tries before the reset it named.
                    Kind::Resting { since, .. }
                        if *since + READ_AGAIN <= now && self.is_read_free(worker, *since, now) =>
                    {
                        tracing::info!(
                            worker = %worker.key(),
                            "a resting worker's usage reads as available again"
                        );
                        found.kind = Kind::Trying;
                        trying.push(worker.clone());
                    }
                    Kind::Unavailable {
                        check_at,
                        is_seen_ended,
                        is_trying: false,
                        ..
                    } => {
                        let is_ended = match &worker.worker {
                            TeamMemberRef::Account(account) => {
                                match self.linux.engine(*account, worker.engine()) {
                                    Some(standing) => standing.problem.is_some(),
                                    None => self.linux.is_sign_in_ended(*account),
                                }
                            }
                            TeamMemberRef::Codex(account) => {
                                self.codex.problem(*account) == Some(CrewProblem::SignedOut)
                            }
                            TeamMemberRef::Agent(_) | TeamMemberRef::Unknown => false,
                        };
                        let is_signed_in_again = *is_seen_ended && !is_ended;
                        *is_seen_ended = is_ended;
                        if *check_at <= clock || is_signed_in_again {
                            due.push(worker.clone());
                        }
                    }
                    _ => {}
                }
            }
            (due, rested, trying)
        };
        for worker in trying {
            self.publish_tasks_of_worker(&worker.worker);
            self.tell_workers();
            self.kick();
            if let Some(lead) = self.lead() {
                lead.recheck();
            }
        }
        for worker in rested {
            let ended = self.state().workers.remove(&worker);
            match ended {
                Some(ended) => self.worker_back(&worker, ended),
                None => self.forget_worker_state(&worker),
            }
        }
        for worker in due {
            let is_back = self.passes_check(&worker).await;
            if let Some(found) = self.state().workers.get_mut(&worker)
                && let Kind::Unavailable {
                    check_at,
                    wait,
                    is_trying,
                    ..
                } = &mut found.kind
            {
                *is_trying = is_back;
                if !is_back {
                    *check_at = clock + FIRST_CHECK.max(*wait);
                }
            }
            if is_back {
                self.publish_tasks_of_worker(&worker.worker);
                tracing::info!(worker = %worker.key(), "a worker of the crew may work again");
                self.tell_workers();
                self.kick();
                if let Some(lead) = self.lead() {
                    lead.recheck();
                }
            }
        }
        self.check_chats().await;
        self.watch_quota().await;
    }

    /// The agents on this computer changed, or one was checked: those that could not work are
    /// looked at now.
    pub(super) fn agents_changed(&self) {
        for (worker, found) in &mut self.state().workers {
            if let (TeamMemberRef::Agent(_), Kind::Unavailable { check_at, .. }) =
                (&worker.worker, &mut found.kind)
            {
                *check_at = Instant::now();
            }
        }
    }

    /// Whether what kept the worker from working is over; what cannot be told (an
    /// organization's version limit, say) is tried, later each time.
    async fn passes_check(&self, sign_in: &SignIn) -> bool {
        match self.engine() {
            Some(engine) => engine.check(sign_in).await.is_ok(),
            None => false,
        }
    }

    pub(super) async fn reload_names(&self) -> Result<(), ApiError> {
        let (instances, agents) = self
            .store
            .call(|store| Ok((store.list_instances()?, store.list_host_agents()?)))
            .await?;
        let names = instances
            .iter()
            .flat_map(account_workers)
            .chain(
                agents
                    .into_iter()
                    .map(|agent| (TeamMemberRef::Agent(agent.id), agent.name)),
            )
            .collect();
        let accounts = instances
            .iter()
            .map(|account| (account.id, account.name.as_str().to_owned()))
            .collect();
        let mut state = self.state();
        (state.names, state.accounts) = (names, accounts);
        Ok(())
    }

    /// Whose limits and troubles the task's are.
    pub(super) fn task_sign_in(&self, id: &str) -> Option<SignIn> {
        let state = self.state();
        state.tasks.get(id).map(|task| state.sign_in(task))
    }

    /// A lead met a limit or a sign-in it cannot work with (`lead_port`): its worker's state is
    /// that at once, so that the next pick passes it over.
    pub(super) fn lead_observed(
        &self,
        worker: &TeamMemberRef,
        choice: Option<ClaudeEngine>,
        until: Option<Timestamp>,
        problem: Option<CrewProblem>,
    ) {
        let sign_in = self.state().sign_in_of(worker, choice);
        let until = until.filter(|until| *until > Timestamp::now());
        let record = match problem {
            Some(CrewProblem::OrgSettings) => {
                self.note_unavailable(&sign_in, CrewProblem::OrgSettings, ORG_SETTINGS_DETAIL)
            }
            Some(problem) => self.note_unavailable(&sign_in, problem, ""),
            None => self.note_limited(&sign_in, until, ""),
        };
        let Some(crew) = self.arc() else { return };
        tokio::spawn(async move {
            crew.keep_worker(record).await;
            crew.tell_resting(&sign_in).await;
        });
    }
}
