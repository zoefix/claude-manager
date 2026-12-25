//! A stand-in for the core in tests of the `fake` build (`crate::testing`): goals, lead cards
//! and news a test writes, and what the leads said of them.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cm_model::{InstanceId, Provider};
use cm_proto::chat::ChatRef;
use cm_proto::{
    ApiError, CrewCounts, CrewGoal, CrewGoalDelay, CrewGoalState, CrewGoalWaiting,
    CrewHandoverNote, CrewHandoverPlan, CrewMember, CrewRecordSize, CrewShortage,
    CrewWaitingMessage, TeamLeadChange, TeamMemberName, TeamMemberRef, TeamQuotaWindow,
};
use futures::FutureExt;
use futures::future::BoxFuture;
use jiff::Timestamp;

use super::{BACKOFF, Leads, MENU, MOUNT, NOTE, RECORDS, Timing, goal_not_found, lock};
use crate::crew::engine::{READY, ready_wait};
use crate::crew::lead_port::{
    CrewForLead, LeadGoal, LeadGrant, LeadNews, LeadSteps, LeadUpdate, LeadUsage,
};
use crate::team::live::images::Image;

/// Apart from the daemon's own goals', whose folder keeps only theirs.
const FOLDER: &str = "crew-leads-played";

/// A goal as the core keeps it, for tests.
#[derive(Debug, Clone)]
pub struct FakeGoal {
    pub id: String,
    pub project: String,
    pub title: String,
    pub folder: String,
    pub state: CrewGoalState,
    pub waiting: Option<CrewGoalWaiting>,
    pub session: Option<String>,
    /// The account of the worker that ran it last, and whose agent there that is.
    pub lead: Option<InstanceId>,
    pub lead_provider: Provider,
    pub wanted: Option<String>,
    pub delay: Option<CrewGoalDelay>,
    pub goes_on_at: Option<Timestamp>,
    pub waiting_messages: Vec<CrewWaitingMessage>,
    pub news_waits: bool,
    pub chat: Option<ChatRef>,
    pub host: Option<String>,
    pub menu_since: Option<Timestamp>,
    pub lead_changes: Vec<TeamLeadChange>,
    pub record: Option<CrewRecordSize>,
    pub is_archived: bool,
}

#[derive(Default)]
struct State {
    goals: HashMap<String, FakeGoal>,
    cards: Vec<CrewMember>,
    folders: Vec<String>,
    handbook: String,
    brief: String,
    notes: HashMap<String, String>,
    news: HashMap<String, VecDeque<(u64, String)>>,
    open_items: String,
    is_paused: bool,
    grants: HashSet<String>,
    next_grant: u64,
    observed: Vec<(TeamMemberRef, bool)>,
    short: Option<CrewShortage>,
    is_unreadable: bool,
    admissions: Vec<Admission>,
    spoke: Vec<Timestamp>,
    answered: Vec<String>,
    usage: HashMap<TeamMemberRef, Vec<LeadUsage>>,
    is_merging: bool,
    page: String,
    alone: Vec<(String, TeamMemberRef, LeadUsage)>,
    busy: HashMap<InstanceId, Busy>,
}

/// An account whose Linux has, or had, more to do than it can.
struct Busy {
    waits: Vec<Duration>,
    is_over: bool,
}

/// What was asked of this computer's memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Admission {
    pub account: InstanceId,
    pub is_person: bool,
    pub at: std::time::Instant,
}

/// The core's side, played by a test; it outlives the daemon, as the core's store does.
#[derive(Clone, Default)]
pub struct FakeCore(Arc<Mutex<State>>);

struct Held {
    core: FakeCore,
    server: String,
}

impl Drop for Held {
    fn drop(&mut self) {
        lock(&self.core.0).grants.remove(&self.server);
    }
}

impl FakeCore {
    /// The project's lead cards and folders from now on.
    pub fn set_project(&self, cards: Vec<CrewMember>, folders: Vec<String>) {
        let mut state = lock(&self.0);
        state.cards = cards;
        state.folders = folders;
    }

    /// Changes the lead card `id`.
    pub fn edit_card(&self, id: &str, edit: impl FnOnce(&mut CrewMember)) {
        if let Some(card) = lock(&self.0).cards.iter_mut().find(|card| card.id == id) {
            edit(card);
        }
    }

    pub fn remove_card(&self, id: &str) {
        lock(&self.0).cards.retain(|card| card.id != id);
    }

    pub fn set_words(&self, brief: &str, handbook: &str) {
        let mut state = lock(&self.0);
        state.brief = brief.into();
        state.handbook = handbook.into();
    }

    pub fn add_goal(&self, id: &str, project: &str, title: &str, folder: &str) {
        let goal = FakeGoal {
            id: id.into(),
            project: project.into(),
            title: title.into(),
            folder: folder.into(),
            state: CrewGoalState::Starting,
            waiting: None,
            session: None,
            lead: None,
            lead_provider: Provider::default(),
            wanted: None,
            delay: None,
            goes_on_at: None,
            waiting_messages: Vec::new(),
            news_waits: false,
            chat: None,
            host: None,
            menu_since: None,
            lead_changes: Vec::new(),
            record: None,
            is_archived: false,
        };
        lock(&self.0).goals.insert(id.into(), goal);
    }

    pub fn edit_goal(&self, id: &str, edit: impl FnOnce(&mut FakeGoal)) {
        if let Some(goal) = lock(&self.0).goals.get_mut(id) {
            edit(goal);
        }
    }

    pub fn remove_goal(&self, id: &str) {
        lock(&self.0).goals.remove(id);
    }

    pub fn goal(&self, id: &str) -> Option<FakeGoal> {
        lock(&self.0).goals.get(id).cloned()
    }

    /// A note of the conversion that waits for `goal`'s first take-up.
    pub fn set_conversion_note(&self, goal: &str, note: &str) {
        lock(&self.0).notes.insert(goal.into(), note.into());
    }

    /// News `id` waits for `goal`; tell the leads with [`CrewLeads::news`].
    pub fn add_news(&self, goal: &str, id: u64, text: &str) {
        let mut state = lock(&self.0);
        let news = state.news.entry(goal.into()).or_default();
        news.push_back((id, text.into()));
    }

    /// What is open in every goal, as its lead is told it.
    pub fn set_open_items(&self, items: &str) {
        lock(&self.0).open_items = items.into();
    }

    /// Ids of the news that still waits for `goal`.
    pub fn news_left(&self, goal: &str) -> Vec<u64> {
        let state = lock(&self.0);
        let news = state.news.get(goal);
        news.into_iter().flatten().map(|(id, _)| *id).collect()
    }

    /// Whether no lead's Linux has room to start from now on.
    pub fn set_short(&self, short: Option<CrewShortage>) {
        lock(&self.0).short = short;
    }

    /// When the person sent what was read of theirs, in the order it was read.
    pub fn spoke(&self) -> Vec<Timestamp> {
        lock(&self.0).spoke.clone()
    }

    /// Goals whose lead answered the person, once for each time the computer and the phones
    /// were to tell of it.
    pub fn answered(&self) -> Vec<String> {
        lock(&self.0).answered.clone()
    }

    /// What was asked of this computer's memory, oldest first.
    pub fn admissions(&self) -> Vec<Admission> {
        lock(&self.0).admissions.clone()
    }

    /// The goals cannot be read from the store: none are there.
    pub fn set_unreadable(&self, is_unreadable: bool) {
        lock(&self.0).is_unreadable = is_unreadable;
    }

    pub fn set_paused(&self, is_paused: bool) {
        lock(&self.0).is_paused = is_paused;
    }

    /// What the latest readings of `account`'s Claude say it used of each window, from now on.
    pub fn set_usage(&self, account: InstanceId, usage: &[(TeamQuotaWindow, u8)]) {
        self.set_usage_of(TeamMemberRef::Account(account), usage);
    }

    /// As [`Self::set_usage`], of any worker.
    pub fn set_usage_of(&self, worker: TeamMemberRef, usage: &[(TeamQuotaWindow, u8)]) {
        let usage = usage
            .iter()
            .map(|&(window, percent)| LeadUsage {
                window,
                percent,
                resets_at: None,
            })
            .collect();
        lock(&self.0).usage.insert(worker, usage);
    }

    /// `account`'s Linux has more to do than it can from now on: a lead not ready in time there
    /// is started again after each of `waits`, one after another, and then no more. None: it has
    /// not.
    pub fn set_busy(&self, account: InstanceId, waits: &[Duration]) {
        let mut state = lock(&self.0);
        if waits.is_empty() {
            state.busy.remove(&account);
        } else {
            let (waits, is_over) = (waits.to_vec(), false);
            state.busy.insert(account, Busy { waits, is_over });
        }
    }

    /// `account`'s Linux has less to do from now on; a lead it slowed as it started is still
    /// started again as [`Self::set_busy`] says.
    pub fn no_longer_busy(&self, account: InstanceId) {
        if let Some(busy) = lock(&self.0).busy.get_mut(&account) {
            busy.is_over = true;
        }
    }

    /// Whether a task of every goal is being merged from now on.
    pub fn set_merging(&self, is_merging: bool) {
        lock(&self.0).is_merging = is_merging;
    }

    /// Where every goal stands, as its handover page says, from now on.
    pub fn set_page(&self, page: &str) {
        lock(&self.0).page = page.into();
    }

    /// Of which accounts' Claude the person was told that no other lead card could take over from
    /// it: goal, account and the window nearly used up.
    pub fn alone(&self) -> Vec<(String, InstanceId, TeamQuotaWindow)> {
        let told = self.workers_alone().into_iter();
        told.filter_map(|(goal, worker, window)| Some((goal, claude_of(&worker)?, window)))
            .collect()
    }

    /// As [`Self::alone`], of every worker.
    pub fn workers_alone(&self) -> Vec<(String, TeamMemberRef, TeamQuotaWindow)> {
        let state = lock(&self.0);
        let told = state.alone.iter();
        told.map(|(goal, worker, usage)| (goal.clone(), worker.clone(), usage.window))
            .collect()
    }

    /// Whether a run holds lead tools `server` now.
    pub fn is_granted(&self, server: &str) -> bool {
        lock(&self.0).grants.contains(server)
    }

    /// What was said of leads' accounts with their Claude: each with whether its sign-in ended.
    pub fn observed(&self) -> Vec<(InstanceId, bool)> {
        let observed = self.workers_observed().into_iter();
        observed
            .filter_map(|(worker, is_trouble)| Some((claude_of(&worker)?, is_trouble)))
            .collect()
    }

    /// As [`Self::observed`], of every worker.
    pub fn workers_observed(&self) -> Vec<(TeamMemberRef, bool)> {
        lock(&self.0).observed.clone()
    }

    fn with<T>(&self, goal: &str, look: impl FnOnce(&FakeGoal) -> T) -> Option<T> {
        lock(&self.0).goals.get(goal).map(look)
    }
}

fn claude_of(worker: &TeamMemberRef) -> Option<InstanceId> {
    match worker {
        TeamMemberRef::Account(account) => Some(*account),
        TeamMemberRef::Codex(_) | TeamMemberRef::Agent(_) | TeamMemberRef::Unknown => None,
    }
}

impl FakeGoal {
    fn leader(&self) -> Option<TeamMemberRef> {
        let account = self.lead?;
        Some(TeamMemberRef::of(account, self.lead_provider))
    }

    fn for_lead(&self) -> LeadGoal {
        LeadGoal {
            id: self.id.clone(),
            project: self.project.clone(),
            title: self.title.clone(),
            folder: self.folder.clone(),
            session: self.session.clone(),
            lead: self.leader(),
            wanted: self.wanted.clone(),
            is_archived: self.is_archived,
            lead_changes: self.lead_changes.clone(),
        }
    }

    fn view(&self) -> CrewGoal {
        CrewGoal {
            id: self.id.clone(),
            project: self.project.clone(),
            title: self.title.clone(),
            folder: self.folder.clone(),
            state: self.state,
            waiting: self.waiting.clone(),
            session: self.session.clone(),
            lead: self.leader().map(|worker| TeamMemberName {
                worker,
                name: String::new(),
            }),
            delay: self.delay.clone(),
            goes_on_at: self.goes_on_at,
            waiting_messages: self.waiting_messages.clone(),
            news_waits: self.news_waits,
            chat: self.chat.clone(),
            host: self.host.clone(),
            menu_since: self.menu_since,
            lead_changes: self.lead_changes.clone(),
            branch: None,
            work_branch: None,
            landing: None,
            counts: CrewCounts::default(),
            asks: Vec::new(),
            rules: Vec::new(),
            card_since: None,
            record: self.record,
            is_archived: self.is_archived,
            created_at: Timestamp::UNIX_EPOCH,
            updated_at: Timestamp::UNIX_EPOCH,
        }
    }

    fn take(&mut self, update: LeadUpdate) {
        if let Some(state) = update.state {
            self.state = state;
        }
        if let Some(waiting) = update.waiting {
            self.waiting = waiting;
        }
        self.session = update.session.or(self.session.take());
        if let Some(worker) = update.lead {
            self.lead = worker.account();
            self.lead_provider = worker.provider().unwrap_or_default();
        }
        if let Some(waiting) = update.waiting_messages {
            self.waiting_messages = waiting;
        }
        if let Some(waits) = update.news_waits {
            self.news_waits = waits;
        }
        if let Some(delay) = update.delay {
            self.delay = delay;
        }
        if let Some(goes_on_at) = update.goes_on_at {
            self.goes_on_at = goes_on_at;
        }
        if let Some(chat) = update.chat {
            self.chat = chat;
        }
        if let Some(host) = update.host {
            self.host = host;
        }
        if let Some(since) = update.menu_since {
            self.menu_since = since;
        }
        if let Some(title) = update.title {
            self.title = title;
        }
        if let Some(record) = update.record {
            self.record = record;
        }
        self.lead_changes.extend(update.lead_change);
    }
}

impl CrewForLead for FakeCore {
    fn goal(&self, goal: &str) -> Option<LeadGoal> {
        self.with(goal, FakeGoal::for_lead)
    }

    fn goals(&self) -> Vec<LeadGoal> {
        let state = lock(&self.0);
        if state.is_unreadable {
            return Vec::new();
        }
        state.goals.values().map(FakeGoal::for_lead).collect()
    }

    fn is_loaded(&self) -> bool {
        !lock(&self.0).is_unreadable
    }

    fn leads(&self, _project: &str) -> Vec<CrewMember> {
        lock(&self.0).cards.clone()
    }

    fn folders(&self, _project: &str) -> Vec<String> {
        lock(&self.0).folders.clone()
    }

    fn handbook(&self, _project: &str) -> String {
        lock(&self.0).handbook.clone()
    }

    fn brief(&self, _goal: &str) -> String {
        lock(&self.0).brief.clone()
    }

    fn open_items<'a>(&'a self, _goal: &'a str) -> BoxFuture<'a, String> {
        let items = lock(&self.0).open_items.clone();
        async { items }.boxed()
    }

    fn take_conversion_note(&self, goal: &str) -> Option<String> {
        lock(&self.0).notes.remove(goal)
    }

    fn news(&self, goal: &str) -> Option<LeadNews> {
        let state = lock(&self.0);
        let news = state.news.get(goal).filter(|news| !news.is_empty())?;
        Some(LeadNews {
            ids: news.iter().map(|(id, _)| *id).collect(),
            text: news
                .iter()
                .map(|(_, text)| text.as_str())
                .collect::<Vec<_>>()
                .join("\n\n"),
            wakes: true,
        })
    }

    fn told<'a>(&'a self, goal: &'a str, ids: Vec<u64>) -> BoxFuture<'a, ()> {
        async move {
            if let Some(news) = lock(&self.0).news.get_mut(goal) {
                news.retain(|(id, _)| !ids.contains(id));
            }
        }
        .boxed()
    }

    fn person_spoke(&self, _goal: &str, at: Timestamp) {
        lock(&self.0).spoke.push(at);
    }

    fn answered(&self, goal: &str) {
        lock(&self.0).answered.push(goal.to_owned());
    }

    fn handover_page<'a>(&'a self, _goal: &'a str) -> BoxFuture<'a, String> {
        let page = lock(&self.0).page.clone();
        async move { page }.boxed()
    }

    fn is_merging(&self, _goal: &str) -> bool {
        lock(&self.0).is_merging
    }

    fn usage(
        &self,
        worker: &TeamMemberRef,
        _choice: Option<cm_proto::ClaudeEngine>,
    ) -> Vec<LeadUsage> {
        let state = lock(&self.0);
        state.usage.get(worker).cloned().unwrap_or_default()
    }

    fn lead_alone(&self, goal: &str, worker: &TeamMemberRef, usage: LeadUsage) {
        let told = (goal.into(), worker.clone(), usage);
        lock(&self.0).alone.push(told);
    }

    fn is_paused(&self) -> bool {
        lock(&self.0).is_paused
    }

    fn ready_within(&self, account: InstanceId) -> BoxFuture<'_, Duration> {
        let state = lock(&self.0);
        let is_busy = state.busy.get(&account).is_some_and(|busy| !busy.is_over);
        async move { if is_busy { ready_wait(None) } else { READY } }.boxed()
    }

    fn starts_again_in(
        &self,
        account: InstanceId,
        had: Duration,
        tries: u32,
    ) -> BoxFuture<'_, Option<Duration>> {
        let state = lock(&self.0);
        let busy = state.busy.get(&account);
        let slowed = busy.filter(|busy| !busy.is_over || had > READY);
        let wait = slowed.and_then(|busy| busy.waits.get(tries as usize - 1).copied());
        async move { wait }.boxed()
    }

    fn resting(
        &self,
        worker: &TeamMemberRef,
        _choice: Option<cm_proto::ClaudeEngine>,
    ) -> Option<Option<Timestamp>> {
        let state = lock(&self.0);
        let is_limited = state
            .observed
            .iter()
            .any(|(observed, is_trouble)| observed == worker && !is_trouble);
        is_limited.then_some(None)
    }

    fn admit_lead<'a>(
        &'a self,
        _goal: &'a str,
        account: InstanceId,
        is_person: bool,
    ) -> BoxFuture<'a, Option<CrewShortage>> {
        async move {
            let mut state = lock(&self.0);
            let short = state.short;
            if short.is_none() {
                state.admissions.push(Admission {
                    account,
                    is_person,
                    at: std::time::Instant::now(),
                });
            }
            short
        }
        .boxed()
    }

    fn update<'a>(
        &'a self,
        goal: &'a str,
        update: LeadUpdate,
    ) -> BoxFuture<'a, Result<CrewGoal, ApiError>> {
        async move {
            let mut state = lock(&self.0);
            let kept = state
                .goals
                .get_mut(goal)
                .ok_or_else(|| goal_not_found(goal))?;
            kept.take(update);
            Ok(kept.view())
        }
        .boxed()
    }

    fn observed(
        &self,
        worker: &TeamMemberRef,
        _choice: Option<cm_proto::ClaudeEngine>,
        _until: Option<Timestamp>,
        problem: Option<cm_proto::CrewProblem>,
    ) {
        let is_trouble = problem.is_some();
        lock(&self.0).observed.push((worker.clone(), is_trouble));
    }

    fn grant(&self, goal: &str, _account: InstanceId, _session: &str) -> LeadGrant {
        let mut state = lock(&self.0);
        state.next_grant += 1;
        let server = format!("builtin:crew/lead/{goal}/{:032x}", state.next_grant);
        state.grants.insert(server.clone());
        LeadGrant {
            server: server.clone(),
            _keep: Box::new(Held {
                core: self.clone(),
                server,
            }),
        }
    }
}

async fn prepared(pictures: &[String]) -> Result<Vec<Image>, ApiError> {
    let mut prepared = Vec::new();
    for picture in pictures {
        prepared.push(crate::team::live::images::prepare(picture).await?);
    }
    Ok(prepared)
}

/// The goals' conversations over a [`FakeCore`], on one daemon.
#[derive(Clone)]
pub struct CrewLeads(Arc<Leads>);

/// Starts the goals' conversations over `core` on the daemon whose data folder is `data`, idle
/// after `idle` without a turn and looked over every `tick`.
pub async fn start_crew_leads(
    data: &Path,
    core: &FakeCore,
    idle: Duration,
    tick: Duration,
) -> Option<CrewLeads> {
    let daemon = crate::testing::daemon(data)?;
    let leads = super::spawn_in(&daemon, Arc::new(core.clone()), FOLDER).await;
    let leads = CrewLeads(leads);
    leads.set_timing(Timing {
        idle,
        tick,
        records: RECORDS,
        mount: MOUNT,
        menu: MENU,
        between_boots: Duration::ZERO,
        note: NOTE,
        again: BACKOFF,
    });
    Some(leads)
}

impl CrewLeads {
    fn set_timing(&self, timing: Timing) {
        *self
            .0
            .timing
            .write()
            .unwrap_or_else(PoisonError::into_inner) = timing;
    }

    /// A menu that holds a lead's terminal is told of once it has for `menu`.
    pub fn time_menus(&self, menu: Duration) {
        self.set_timing(Timing {
            menu,
            ..self.0.timing()
        });
    }

    /// A start waits this long for conversations not in place yet.
    pub fn time_records(&self, records: Duration) {
        self.set_timing(Timing {
            records,
            mount: records,
            ..self.0.timing()
        });
    }

    /// Linuxes of goals nobody waits for start this far apart.
    pub fn time_boots(&self, between_boots: Duration) {
        self.set_timing(Timing {
            between_boots,
            ..self.0.timing()
        });
    }

    /// A switch planned ahead waits this long for the lead's note.
    pub fn time_notes(&self, note: Duration) {
        self.set_timing(Timing {
            note,
            ..self.0.timing()
        });
    }

    /// A lead goes on this long after each turn in a row that failed on something that passes.
    pub fn time_again(&self, again: [Duration; 3]) {
        self.set_timing(Timing {
            again,
            ..self.0.timing()
        });
    }

    /// The notes of `goal`'s leads, newest first, and the switch planned now.
    pub async fn handover(&self, goal: &str) -> (Vec<CrewHandoverNote>, Option<CrewHandoverPlan>) {
        let kept = LeadSteps::handover(&*self.0, goal).await;
        (kept.notes, kept.planned)
    }

    /// The person started something in `goal`.
    pub fn acted(&self, goal: &str) {
        LeadSteps::acted(&*self.0, goal);
    }

    pub async fn start(&self, goal: &str, text: &str) -> Result<(), ApiError> {
        LeadSteps::start(&*self.0, goal, text.into(), Vec::new()).await
    }

    pub async fn open(&self, goal: &str) -> Result<(), ApiError> {
        LeadSteps::open(&*self.0, goal).await
    }

    /// A plugin opens it (`crew::asker`).
    pub async fn open_for_plugin(&self, goal: &str) -> Result<(), ApiError> {
        LeadSteps::open_for_plugin(&*self.0, goal).await
    }

    /// The person has the lead go on in a new conversation.
    pub async fn open_anew(&self, goal: &str) -> Result<(), ApiError> {
        LeadSteps::open_anew(&*self.0, goal).await
    }

    pub async fn say(&self, goal: &str, key: &str, text: &str) -> Result<(), ApiError> {
        LeadSteps::say(&*self.0, goal, key.into(), text.into(), Vec::new()).await
    }

    /// As `start`, with pictures the app read (base64).
    pub async fn start_with(
        &self,
        goal: &str,
        text: &str,
        pictures: &[String],
    ) -> Result<(), ApiError> {
        let pictures = prepared(pictures).await?;
        LeadSteps::start(&*self.0, goal, text.into(), pictures).await
    }

    /// As `say`, with pictures the app read (base64).
    pub async fn say_with(
        &self,
        goal: &str,
        key: &str,
        text: &str,
        pictures: &[String],
    ) -> Result<(), ApiError> {
        let pictures = prepared(pictures).await?;
        LeadSteps::say(&*self.0, goal, key.into(), text.into(), pictures).await
    }

    pub fn news(&self, goal: &str) {
        LeadSteps::news(&*self.0, goal);
    }

    pub async fn interrupt(&self, goal: &str) {
        LeadSteps::interrupt(&*self.0, goal).await;
    }

    pub fn archive(&self, goal: &str) {
        LeadSteps::archive(&*self.0, goal);
    }

    pub async fn end(&self, goal: &str) {
        LeadSteps::end(&*self.0, goal).await;
    }

    pub fn recheck(&self) {
        LeadSteps::recheck(&*self.0);
    }

    /// Goals `account`'s Claude leads now.
    pub fn leading(&self, account: InstanceId) -> Vec<String> {
        self.led_by(&TeamMemberRef::Account(account))
    }

    pub fn led_by(&self, worker: &TeamMemberRef) -> Vec<String> {
        LeadSteps::leading(&*self.0, worker)
    }

    /// As the daemon stops, before its accounts do.
    pub async fn stop(&self) {
        self.0.stop_all().await;
    }
}
