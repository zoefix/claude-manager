//! A stand-in for the core in tests of the `fake` build (`crate::testing`): goals, lead cards
//! and news a test writes, and what the leads said of them.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::chat::ChatRef;
use cm_proto::{
    ApiError, CrewCounts, CrewGoal, CrewGoalDelay, CrewGoalState, CrewGoalWaiting,
    CrewHandoverNote, CrewHandoverPlan, CrewMember, CrewRecordSize, CrewShortage,
    CrewWaitingMessage, TeamLeadChange, TeamMemberName, TeamMemberRef, TeamQuotaWindow,
};
use futures::FutureExt;
use futures::future::BoxFuture;
use jiff::Timestamp;

use super::{Leads, MENU, NOTE, READY, Timing, goal_not_found, lock};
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
    pub lead: Option<InstanceId>,
    pub wanted: Option<String>,
    pub delay: Option<CrewGoalDelay>,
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
    is_paused: bool,
    grants: HashSet<String>,
    next_grant: u64,
    observed: Vec<(InstanceId, bool)>,
    short: Option<CrewShortage>,
    is_unreadable: bool,
    admissions: Vec<Admission>,
    spoke: Vec<Timestamp>,
    usage: HashMap<InstanceId, Vec<LeadUsage>>,
    is_merging: bool,
    page: String,
    alone: Vec<(String, InstanceId, LeadUsage)>,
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
            wanted: None,
            delay: None,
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

    /// What `account`'s latest readings say it used of each window, from now on.
    pub fn set_usage(&self, account: InstanceId, usage: &[(TeamQuotaWindow, u8)]) {
        let usage = usage
            .iter()
            .map(|&(window, percent)| LeadUsage {
                window,
                percent,
                resets_at: None,
            })
            .collect();
        lock(&self.0).usage.insert(account, usage);
    }

    /// Whether a task of every goal is being merged from now on.
    pub fn set_merging(&self, is_merging: bool) {
        lock(&self.0).is_merging = is_merging;
    }

    /// Where every goal stands, as its handover page says, from now on.
    pub fn set_page(&self, page: &str) {
        lock(&self.0).page = page.into();
    }

    /// Whom the person was told no other lead card could take over from: goal, account and
    /// the window nearly used up.
    pub fn alone(&self) -> Vec<(String, InstanceId, TeamQuotaWindow)> {
        let state = lock(&self.0);
        let told = state.alone.iter();
        told.map(|(goal, account, usage)| (goal.clone(), *account, usage.window))
            .collect()
    }

    /// Whether a run holds lead tools `server` now.
    pub fn is_granted(&self, server: &str) -> bool {
        lock(&self.0).grants.contains(server)
    }

    /// What was said of leads' accounts: each with whether its sign-in ended.
    pub fn observed(&self) -> Vec<(InstanceId, bool)> {
        lock(&self.0).observed.clone()
    }

    fn with<T>(&self, goal: &str, look: impl FnOnce(&FakeGoal) -> T) -> Option<T> {
        lock(&self.0).goals.get(goal).map(look)
    }
}

impl FakeGoal {
    fn for_lead(&self) -> LeadGoal {
        LeadGoal {
            id: self.id.clone(),
            project: self.project.clone(),
            title: self.title.clone(),
            folder: self.folder.clone(),
            session: self.session.clone(),
            lead: self.lead,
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
            lead: self.lead.map(|id| TeamMemberName {
                worker: TeamMemberRef::Account(id),
                name: String::new(),
            }),
            delay: self.delay.clone(),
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
        self.lead = update.lead.or(self.lead);
        if let Some(waiting) = update.waiting_messages {
            self.waiting_messages = waiting;
        }
        if let Some(waits) = update.news_waits {
            self.news_waits = waits;
        }
        if let Some(delay) = update.delay {
            self.delay = delay;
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

    fn handover_page<'a>(&'a self, _goal: &'a str) -> BoxFuture<'a, String> {
        let page = lock(&self.0).page.clone();
        async move { page }.boxed()
    }

    fn is_merging(&self, _goal: &str) -> bool {
        lock(&self.0).is_merging
    }

    fn usage(
        &self,
        account: InstanceId,
        _choice: Option<cm_proto::ClaudeEngine>,
    ) -> Vec<LeadUsage> {
        lock(&self.0)
            .usage
            .get(&account)
            .cloned()
            .unwrap_or_default()
    }

    fn lead_alone(&self, goal: &str, account: InstanceId, usage: LeadUsage) {
        lock(&self.0).alone.push((goal.into(), account, usage));
    }

    fn is_paused(&self) -> bool {
        lock(&self.0).is_paused
    }

    fn resting(
        &self,
        account: InstanceId,
        _choice: Option<cm_proto::ClaudeEngine>,
    ) -> Option<Option<Timestamp>> {
        let state = lock(&self.0);
        let is_limited = state
            .observed
            .iter()
            .any(|(observed, is_signed_out)| *observed == account && !is_signed_out);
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
        account: InstanceId,
        _choice: Option<cm_proto::ClaudeEngine>,
        _until: Option<Timestamp>,
        problem: Option<cm_proto::CrewProblem>,
    ) {
        let is_signed_out = problem.is_some();
        lock(&self.0).observed.push((account, is_signed_out));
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
        ready: READY,
        menu: MENU,
        between_boots: Duration::ZERO,
        note: NOTE,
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

    pub fn leading(&self, account: InstanceId) -> Vec<String> {
        LeadSteps::leading(&*self.0, account)
    }

    /// As the daemon stops, before its accounts do.
    pub async fn stop(&self) {
        self.0.stop_all().await;
    }
}
