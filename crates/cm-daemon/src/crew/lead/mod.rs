//! The goals' 駕駛員 conversations (`docs/crew.md`〈駕駛員對話〉): each goal runs on one of its
//! project's lead cards through the daemon's chat engine, moves to the next lead when that one
//! cannot go on, and stays out of the accounts' own conversation lists.
//!
//! The core owns goals, news and tasks and is reached only through [`CrewForLead`]; it reaches
//! the conversations through [`LeadSteps`]. A goal that runs, or waits for a lead, has a
//! [`run`] task of its own (a [`Slot`] here), which ends when the goal goes idle. News wakes an
//! idle goal; the person opening it always does.

mod account;
pub(in crate::crew) mod code_mode;
mod files;
mod follow;
mod guard;
mod held;
mod limits;
mod live;
mod memory;
mod menu;
mod missing;
mod next_account;
mod notes;
mod owned;
mod pending;
mod pick;
mod pictures;
mod plan;
mod prompt;
mod record;
mod run;
mod sending;
mod share;
mod start;
mod steps;
#[cfg(all(feature = "fake", unix))]
pub(crate) mod testing;
mod waiting;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, Weak};
use std::time::Duration;

use cm_proto::{
    ApiError, CrewGoalWaiting, CrewHandoverNote, CrewHandoverPlan, CrewWaitingMessage,
    TeamMemberRef, TeamQuotaWindow,
};
use jiff::Timestamp;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use pick::Lead;
pub(in crate::crew) use prompt::opened;
use run::Command;

use super::lead_port::{CrewForLead, LeadGoal, LeadUpdate, LeadUsage};
use super::run::BACKOFF;
use crate::daemon::Daemon;

/// How long a goal's conversation may go without a turn while nobody watches it before its
/// program ends (`idle`).
const IDLE: Duration = Duration::from_secs(30 * 60);
/// How long a lead's start waits for its account's conversations, which its Linux still moves to
/// this computer, before the goal waits for them instead, saying so.
pub(crate) const RECORDS: Duration = Duration::from_secs(30);
/// As [`RECORDS`], while this computer's conversations are not mounted in its Linux. Shorter than
/// the start of its Claude Code waits for that in a Linux that just opened (`chat_host::opening`).
pub(crate) const MOUNT: Duration = Duration::from_secs(10);
/// How often runs and idle goals' news are looked over.
const TICK: Duration = Duration::from_secs(30);
/// How far apart the Linuxes of goals nobody waits for start, so that several with news, or a
/// daemon that starts again, do not start them all at once.
const BETWEEN_BOOTS: Duration = Duration::from_secs(10);
/// How long a menu of Claude Code's own may hold a lead's terminal before the goal says so:
/// long enough for someone using it in the terminal, short enough for a person who waits.
pub(crate) const MENU: Duration = Duration::from_secs(90);
/// How long the daemon's stop waits for every goal's conversation to end.
const STOP_WAIT: Duration = Duration::from_secs(20);
/// How long a switch planned ahead waits for the lead's handover note (`live::planned`).
const NOTE: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Timing {
    pub(crate) idle: Duration,
    pub(crate) tick: Duration,
    /// How long a lead's start waits for conversations still being moved.
    pub(crate) records: Duration,
    /// How long it waits for them to be mounted.
    pub(crate) mount: Duration,
    /// How long a menu may hold a lead's terminal before the goal says so.
    pub(crate) menu: Duration,
    /// How far apart the Linuxes of goals nobody waits for start.
    pub(crate) between_boots: Duration,
    /// How long a switch planned ahead waits for the lead's handover note.
    pub(crate) note: Duration,
    /// Waits before a lead goes on after turns that failed on something that passes.
    pub(crate) again: [Duration; 3],
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            idle: IDLE,
            tick: TICK,
            records: RECORDS,
            mount: MOUNT,
            menu: MENU,
            between_boots: BETWEEN_BOOTS,
            note: NOTE,
            again: BACKOFF,
        }
    }
}

/// Who has a goal taken up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum By {
    Person,
    /// News, or a daemon that starts again.
    Itself,
}

/// One goal that runs or waits for a lead.
pub(super) struct Slot {
    goal: String,
    project: String,
    /// The lead whose Claude Code runs it, while one does.
    running: Mutex<Option<Lead>>,
    /// Why it waits, as last told; without a reason for the person, who stopped it.
    waiting: Mutex<Option<Option<CrewGoalWaiting>>>,
    /// The goal says that a menu holds its terminal.
    is_menu_told: Mutex<bool>,
    /// The person waits for it to be taken up.
    is_persons: AtomicBool,
    /// Its conversation is started the other way round as to Code Mode.
    second: Mutex<Option<code_mode::Second>>,
    /// What its take-ups met of its conversation's record.
    record: Mutex<missing::Met>,
    /// The switch planned ahead, as the person sees it.
    planned: Mutex<Option<CrewHandoverPlan>>,
    /// The lead card that switch goes to, whose seat other goals' plans leave to it.
    bound_for: Mutex<Option<String>>,
    commands: mpsc::UnboundedSender<Command>,
    /// Cancelled once its task ended.
    done: CancellationToken,
}

impl Slot {
    fn new(goal: &LeadGoal, commands: mpsc::UnboundedSender<Command>) -> Arc<Self> {
        Arc::new(Self {
            goal: goal.id.clone(),
            project: goal.project.clone(),
            running: Mutex::default(),
            waiting: Mutex::default(),
            is_menu_told: Mutex::default(),
            is_persons: AtomicBool::new(false),
            second: Mutex::default(),
            record: Mutex::default(),
            planned: Mutex::default(),
            bound_for: Mutex::default(),
            commands,
            done: CancellationToken::new(),
        })
    }

    fn running(&self) -> Option<Lead> {
        lock(&self.running).clone()
    }

    fn set_running(&self, lead: Option<Lead>) {
        *lock(&self.running) = lead;
    }

    fn is_persons(&self) -> bool {
        self.is_persons.load(Ordering::SeqCst)
    }

    /// Taken up, or opened while it runs.
    fn persons_is_over(&self) {
        self.is_persons.store(false, Ordering::SeqCst);
    }

    fn send(&self, command: Command) -> bool {
        self.commands.send(command).is_ok()
    }
}

/// The goals' conversations the daemon runs.
pub(crate) struct Leads {
    me: Weak<Leads>,
    daemon: Weak<Daemon>,
    core: Arc<dyn CrewForLead>,
    /// Where `files` keeps what waits.
    folder: PathBuf,
    slots: Mutex<HashMap<String, Arc<Slot>>>,
    book: limits::Book,
    guard: guard::Guard,
    owned: owned::Owned,
    timing: RwLock<Timing>,
    /// The goals nothing runs are looked over for news.
    look: tokio::sync::Notify,
    /// Held while what waits for a goal is read, changed and kept.
    writing: tokio::sync::Mutex<()>,
    /// Keys of the messages the person sent the goals, the latest.
    said: Mutex<VecDeque<(String, String)>>,
    /// What each goal last said of the messages that wait for it.
    told_waiting: Mutex<HashMap<String, Vec<CrewWaitingMessage>>>,
    /// Goals that say that news waits for the person.
    told_news: Mutex<HashSet<String>>,
    /// When the last Linux was started for a lead; held while one is asked for.
    booted: tokio::sync::Mutex<Option<tokio::time::Instant>>,
    /// The daemon stops: goals that wait for a lead wait again once it starts.
    is_stopping: AtomicBool,
    /// Until when the person counts as told that no other lead card could take a goal over
    /// from a worker nearly out of a window.
    told_alone: Mutex<HashMap<(String, TeamMemberRef, TeamQuotaWindow), Timestamp>>,
}

impl std::fmt::Debug for Leads {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Leads").finish_non_exhaustive()
    }
}

/// Once `at` comes; never without one.
async fn due(at: Option<tokio::time::Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Plain values; whole after any panic.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The goals' conversations over `core`. Once it returns their sessions are hidden and what an
/// earlier daemon left is cleared, so call it before clients can ask for lists and before the
/// core starts tasks; goals that waited for a lead are taken up from then on.
pub(crate) async fn spawn(daemon: &Arc<Daemon>, core: Arc<dyn CrewForLead>) -> Arc<Leads> {
    spawn_in(daemon, core, "crew-leads").await
}

/// The goals' conversations do not run: those they ran stay out of every account's lists.
pub(crate) async fn hide(daemon: &Arc<Daemon>) {
    let data = daemon.paths.data_dir();
    let folders = [data.join("leads"), data.join("crew-leads")];
    owned::hide(daemon, folders).await;
}

async fn spawn_in(daemon: &Arc<Daemon>, core: Arc<dyn CrewForLead>, folder: &str) -> Arc<Leads> {
    let folder = daemon.paths.data_dir().join(folder);
    let leads = Leads::new(Arc::downgrade(daemon), folder, core);
    leads.prepare(daemon).await;
    leads.follow(daemon);
    leads
}

impl Leads {
    fn new(daemon: Weak<Daemon>, folder: PathBuf, core: Arc<dyn CrewForLead>) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            me: me.clone(),
            daemon,
            core,
            folder,
            slots: Mutex::default(),
            book: limits::Book::default(),
            guard: guard::Guard::default(),
            owned: owned::Owned::default(),
            timing: RwLock::default(),
            look: tokio::sync::Notify::new(),
            writing: tokio::sync::Mutex::default(),
            said: Mutex::default(),
            told_waiting: Mutex::default(),
            told_news: Mutex::default(),
            booted: tokio::sync::Mutex::default(),
            is_stopping: AtomicBool::new(false),
            told_alone: Mutex::default(),
        })
    }

    fn timing(&self) -> Timing {
        *self.timing.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn slots(&self) -> MutexGuard<'_, HashMap<String, Arc<Slot>>> {
        lock(&self.slots)
    }

    fn slot(&self, goal: &str) -> Option<Arc<Slot>> {
        self.slots().get(goal).cloned()
    }

    /// Makes `lead` the one that runs `slot`'s goal, unless its card runs as many of the
    /// project's other goals as its seats: counted and taken at once, so two goals starting
    /// together cannot both take its last one.
    fn claim(&self, slot: &Slot, lead: &Lead) -> bool {
        let slots = self.slots();
        if runs_on(&slots, slot, lead) >= lead.seats {
            return false;
        }
        slot.set_running(Some(lead.clone()));
        true
    }

    /// Holds a seat of `lead`'s card for the switch `slot`'s goal plans ahead, unless the card
    /// runs as many of the project's other goals as its seats, or their plans hold the rest:
    /// counted and held at once, so two goals never plan for one seat.
    fn bind_seat(&self, slot: &Slot, lead: &Lead) -> bool {
        let slots = self.slots();
        let bound = slots
            .values()
            .filter(|other| {
                other.project == slot.project
                    && other.goal != slot.goal
                    && lock(&other.bound_for).as_deref() == Some(lead.card.as_str())
            })
            .count();
        if runs_on(&slots, slot, lead) + bound >= lead.seats {
            return false;
        }
        *lock(&slot.bound_for) = Some(lead.card.clone());
        true
    }

    /// Tells the person, once until the window resets, that no other lead card could take
    /// `goal` over from `worker`, which has nearly used it up.
    fn tell_alone(&self, goal: &str, worker: &TeamMemberRef, usage: LeadUsage) {
        let now = Timestamp::now();
        let length = match usage.window {
            TeamQuotaWindow::FiveHour => jiff::SignedDuration::from_hours(5),
            TeamQuotaWindow::Weekly => jiff::SignedDuration::from_hours(7 * 24),
        };
        let until = usage
            .resets_at
            .filter(|at| *at > now)
            .unwrap_or(now + length);
        {
            let mut told = lock(&self.told_alone);
            told.retain(|_, until| *until > now);
            let key = (goal.to_owned(), worker.clone(), usage.window);
            if told.contains_key(&key) {
                return;
            }
            told.insert(key, until);
        }
        tracing::info!(goal, worker = %worker.key(), percent = usage.percent, "a goal's lead has nearly used up a window and no other lead card can take over; the person is told");
        self.core.lead_alone(goal, worker, usage);
    }

    /// Keeps the note a goal's lead wrote before it handed over.
    async fn keep_note(&self, goal: &str, note: CrewHandoverNote) {
        let _writing = self.writing.lock().await;
        let (folder, goal) = (self.folder.clone(), goal.to_owned());
        let _ = tokio::task::spawn_blocking(move || notes::add(&folder, &goal, note)).await;
    }

    /// Ends every goal's conversation as the daemon stops, before the accounts do: their
    /// programs ending with the accounts is no reason to move a goal to another lead.
    pub(crate) async fn stop_all(&self) {
        self.is_stopping.store(true, Ordering::SeqCst);
        let slots: Vec<Arc<Slot>> = self.slots().values().cloned().collect();
        if slots.is_empty() {
            return;
        }
        let ends = slots.iter().map(|slot| async move {
            let (reply, ended) = oneshot::channel();
            if slot.send(Command::End(reply)) {
                let _ = ended.await;
            }
            slot.done.cancelled().await;
        });
        if tokio::time::timeout(STOP_WAIT, futures::future::join_all(ends))
            .await
            .is_err()
        {
            tracing::warn!("some goals' main conversations did not end in time");
        }
        tracing::info!(goals = slots.len(), "ended the goals' main conversations");
    }

    /// Keeps what of goal `goal` changed, saying so in the log when it could not.
    async fn update(&self, goal: &str, update: LeadUpdate) {
        if let Err(error) = self.core.update(goal, update).await {
            tracing::warn!(goal, code = %error.code, "could not keep how a goal stands");
        }
    }

    /// The goal's slot, made and its task started when it has none; `settled` hears once its
    /// task decided who runs it, or that nobody can.
    fn ensure_slot(&self, goal: &LeadGoal, settled: Option<oneshot::Sender<()>>, by: By) {
        let Some(me) = self.me.upgrade() else {
            return;
        };
        let mut slots = self.slots();
        if let Some(slot) = slots.get(&goal.id) {
            if by == By::Person {
                slot.is_persons.store(true, Ordering::SeqCst);
            }
            slot.send(Command::Open(settled));
            return;
        }
        let slot = run::spawn(me, goal, settled, by);
        slots.insert(goal.id.clone(), slot);
    }

    /// The task of `slot` ends, unless someone opened its goal, or news came, while it was
    /// going idle (`may_wake`): then it goes on, and true. Asked while no command can come in
    /// between, so none is lost.
    fn release(
        &self,
        slot: &Arc<Slot>,
        commands: &mut mpsc::UnboundedReceiver<Command>,
        settled: &mut Vec<oneshot::Sender<()>>,
        may_wake: bool,
    ) -> bool {
        let mut slots = self.slots();
        let mut wakes = false;
        while let Ok(command) = commands.try_recv() {
            match command {
                Command::Open(reply) => {
                    settled.extend(reply);
                    wakes = may_wake;
                }
                Command::News => wakes = may_wake && !self.guard.is_held(&slot.goal),
                Command::End(reply) => {
                    let _ = reply.send(());
                    wakes = false;
                    break;
                }
                Command::Archive
                | Command::Recheck
                | Command::Interrupt(_)
                | Command::Anew
                | Command::Measured { .. } => {}
            }
        }
        if wakes {
            return true;
        }
        if slots
            .get(&slot.goal)
            .is_some_and(|kept| Arc::ptr_eq(kept, slot))
        {
            slots.remove(&slot.goal);
        }
        false
    }

    /// Goals `worker` leads now, in order.
    fn led_by(&self, worker: &TeamMemberRef) -> Vec<String> {
        let mut led: Vec<String> = self
            .slots()
            .values()
            .filter(|slot| slot.running().is_some_and(|lead| lead.worker() == *worker))
            .map(|slot| slot.goal.clone())
            .collect();
        led.sort();
        led
    }
}

/// How many of the project's goals other than `slot`'s `lead`'s card runs.
fn runs_on(slots: &HashMap<String, Arc<Slot>>, slot: &Slot, lead: &Lead) -> usize {
    slots
        .values()
        .filter(|other| {
            other.project == slot.project
                && other.goal != slot.goal
                && other
                    .running()
                    .is_some_and(|running| running.card == lead.card)
        })
        .count()
}

fn goal_not_found(goal: &str) -> ApiError {
    let shown = if cm_proto::is_goal_id(goal) {
        goal
    } else {
        "?"
    };
    ApiError::not_found("goal", shown)
}

#[cfg(all(test, feature = "fake", unix))]
#[path = "slot_tests.rs"]
mod tests;
