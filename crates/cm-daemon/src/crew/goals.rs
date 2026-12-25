//! Goals: each one 駕駛員 conversation with its branch and tasks. The conversation itself is the
//! lead step's (`lead_port`); what a goal shows of it is kept here.

use std::sync::Arc;

use cm_model::Provider;
use cm_proto::chat::ChatRef;
use cm_proto::{
    ApiError, CrewAsk, CrewCounts, CrewGoal, CrewGoalDelay, CrewGoalState, CrewGoalWaiting,
    CrewLanding, CrewLandingState, CrewMember, CrewNext, CrewRecordSize, CrewTaskState,
    CrewWaitingMessage, Event, MAX_STEER_IMAGES, SendCrewGoal, StartCrewGoal, TeamLeadChange,
    TeamMemberName, TeamMemberRef, UpdateCrewGoal,
};
use cm_store::CrewGoalRecord;
use jiff::Timestamp;

use super::board::record::{from_json, from_word, json, word};
use super::directory::project_not_found;
use super::directory::validate::{self, invalid};
use super::inbox::PendingLineup;
use super::lead_goals::room_in;
use super::lead_port::LeadUpdate;
use super::{Crew, ids, results, words};
use crate::team::live::images::Image;

pub(super) const MAX_TITLE_CHARS: usize = 80;
/// Longest first message of a goal, in bytes.
const MAX_TEXT_BYTES: usize = 64 * 1024;
const MAX_LEAD_CHANGES: usize = 20;
/// Most goals of one project that are not archived.
const MAX_OPEN_GOALS: usize = 500;

#[derive(Debug, Clone)]
pub(super) struct Goal {
    pub(super) id: String,
    pub(super) project: String,
    pub(super) title: String,
    pub(super) folder: String,
    pub(super) state: CrewGoalState,
    pub(super) session: Option<String>,
    pub(super) lead: Option<TeamMemberRef>,
    pub(super) lead_changes: Vec<TeamLeadChange>,
    pub(super) repository: Option<String>,
    pub(super) branch: Option<String>,
    pub(super) base: Option<String>,
    pub(super) work_branch: Option<String>,
    pub(super) worktree: Option<String>,
    pub(super) landing: Option<CrewLanding>,
    pub(super) is_archived: bool,
    pub(super) created_at: Timestamp,
    pub(super) updated_at: Timestamp,
    /// Only while the daemon lives.
    pub(super) waiting: Option<CrewGoalWaiting>,
    pub(super) delay: Option<CrewGoalDelay>,
    pub(super) goes_on_at: Option<Timestamp>,
    pub(super) waiting_messages: Vec<CrewWaitingMessage>,
    pub(super) news_waits: bool,
    pub(super) chat: Option<ChatRef>,
    pub(super) host: Option<String>,
    pub(super) menu_since: Option<Timestamp>,
    /// The lead card the person asked for.
    pub(super) wanted: Option<String>,
    /// When the person last spoke to it, while the daemon knows.
    pub(super) spoke_at: Option<Timestamp>,
    pub(super) closed: u32,
    /// How its closed tasks ended, as last counted.
    pub(super) ended: results::Ended,
    /// Its counts as last told.
    pub(super) told: CrewCounts,
    /// What waits for the person without blocking anyone, oldest first (`asks`).
    pub(super) asks: Vec<CrewAsk>,
    /// Since when its lead's conversation shows a question card of its own.
    pub(super) card_since: Option<Timestamp>,
    /// Its conversation's record, once large enough to say so.
    pub(super) record_size: Option<CrewRecordSize>,
    /// The lineups proposed for it that wait for the person.
    pub(super) lineups: Vec<PendingLineup>,
    /// Its rules that are proposed or active, oldest first.
    pub(super) rules: Vec<cm_proto::CrewRule>,
}

impl Goal {
    pub(super) fn from_record(record: CrewGoalRecord) -> Self {
        Self {
            state: from_word(&record.state).unwrap_or(CrewGoalState::Idle),
            lead_changes: from_json(&record.lead_changes).unwrap_or_default(),
            landing: record.landing.as_deref().and_then(from_json),
            id: record.id,
            project: record.project,
            title: record.title,
            folder: record.folder,
            session: record.session,
            lead: record
                .lead
                .map(|account| TeamMemberRef::of(account, record.lead_provider)),
            repository: record.repository,
            branch: record.branch,
            base: record.base,
            work_branch: record.work_branch,
            worktree: record.worktree,
            is_archived: record.is_archived,
            created_at: record.created_at,
            updated_at: record.updated_at,
            waiting: None,
            delay: None,
            goes_on_at: None,
            waiting_messages: Vec::new(),
            news_waits: false,
            chat: None,
            host: None,
            menu_since: None,
            wanted: None,
            spoke_at: None,
            closed: 0,
            ended: results::Ended::default(),
            told: CrewCounts::default(),
            asks: Vec::new(),
            card_since: None,
            record_size: None,
            lineups: Vec::new(),
            rules: Vec::new(),
        }
    }

    /// What landed it is not there any more; git says how far it got.
    pub(super) fn landing_ended(&mut self) {
        if let Some(landing) = &mut self.landing
            && landing.state == CrewLandingState::Landing
        {
            landing.state = CrewLandingState::Open;
        }
    }

    pub(super) fn record(&self) -> CrewGoalRecord {
        CrewGoalRecord {
            id: self.id.clone(),
            project: self.project.clone(),
            title: self.title.clone(),
            folder: self.folder.clone(),
            session: self.session.clone(),
            lead: self.lead.as_ref().and_then(TeamMemberRef::account),
            lead_provider: self
                .lead
                .as_ref()
                .and_then(TeamMemberRef::provider)
                .unwrap_or_default(),
            state: word(&self.state),
            lead_changes: json(&self.lead_changes),
            repository: self.repository.clone(),
            branch: self.branch.clone(),
            base: self.base.clone(),
            work_branch: self.work_branch.clone(),
            worktree: self.worktree.clone(),
            landing: self.landing.as_ref().map(json),
            is_archived: self.is_archived,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

pub(super) fn goal_not_found(goal: &str) -> ApiError {
    ApiError::not_found("goal", goal)
}

/// A goal to make, checked.
pub(super) struct NewGoal {
    pub(super) project: String,
    pub(super) title: String,
    pub(super) folder: String,
    /// The lead card asked for.
    pub(super) wanted: Option<String>,
    /// A lead opens it: the project's room for leads holds.
    pub(super) is_by_lead: bool,
    /// The checked branch its branch starts from; absent: the folder's then.
    pub(super) base: Option<String>,
}

/// How a goal's tasks stand: those that wait for the person, whatever their state, apart.
pub(super) fn counts(
    tasks: impl Iterator<Item = (CrewTaskState, CrewNext)>,
    closed: u32,
) -> CrewCounts {
    let mut counts = CrewCounts {
        closed,
        ..CrewCounts::default()
    };
    for (state, next) in tasks {
        match (state, next) {
            (CrewTaskState::Closed, _) => {}
            (_, CrewNext::You) => counts.needs_you += 1,
            (CrewTaskState::Waiting, _) => counts.waiting += 1,
            (CrewTaskState::Working, _) => counts.working += 1,
            (CrewTaskState::Asking | CrewTaskState::Stopped | CrewTaskState::Done, _) => {
                counts.for_lead += 1;
            }
        }
    }
    counts
}

impl super::State {
    pub(super) fn goal_view(&self, goal: &Goal) -> CrewGoal {
        CrewGoal {
            id: goal.id.clone(),
            project: goal.project.clone(),
            title: goal.title.clone(),
            folder: goal.folder.clone(),
            state: goal.state,
            waiting: goal
                .waiting
                .clone()
                .filter(|_| goal.state == CrewGoalState::Waiting),
            delay: goal.delay.clone(),
            goes_on_at: goal.goes_on_at,
            waiting_messages: goal.waiting_messages.clone(),
            news_waits: goal.news_waits,
            session: goal.session.clone(),
            lead: goal.lead.as_ref().map(|worker| TeamMemberName {
                worker: worker.clone(),
                name: self.worker_name(worker).unwrap_or_default(),
            }),
            chat: goal.chat.clone(),
            host: goal.host.clone(),
            menu_since: goal.menu_since,
            lead_changes: goal.lead_changes.clone(),
            branch: goal.branch.clone(),
            work_branch: goal.work_branch.clone(),
            landing: goal.landing.clone(),
            counts: self.counts(goal),
            is_archived: goal.is_archived,
            created_at: goal.created_at,
            updated_at: goal.updated_at,
            asks: goal.asks.clone(),
            rules: goal.rules.clone(),
            card_since: goal.card_since,
            record: goal.record_size,
        }
    }

    pub(super) fn counts(&self, goal: &Goal) -> CrewCounts {
        let of_goal = || self.tasks.values().filter(|task| task.goal == goal.id);
        let tasks = of_goal().map(|task| (task.state, task.next(self.about(task, false))));
        let unlanded = of_goal().filter(|task| results::is_unlanded(task)).count();
        let results::Ended { landed, merged } = goal.ended;
        CrewCounts {
            needs_you: self.needs_you(goal),
            landed,
            unlanded: merged.saturating_add(u32::try_from(unlanded).unwrap_or(u32::MAX)),
            unmerged: goal.closed.saturating_sub(landed.saturating_add(merged)),
            ..counts(tasks, goal.closed)
        }
    }
}

impl Crew {
    pub(crate) fn goals(&self, project: &str) -> Result<Vec<CrewGoal>, ApiError> {
        self.project(project)?;
        let state = self.state();
        let mut goals: Vec<CrewGoal> = state
            .goals
            .values()
            .filter(|goal| goal.project == project)
            .map(|goal| state.goal_view(goal))
            .collect();
        goals.sort_by(|left, right| {
            right
                .created_at
                .cmp(&left.created_at)
                .then_with(|| left.id.cmp(&right.id))
        });
        Ok(goals)
    }

    pub(crate) fn goal_view(&self, goal: &str) -> Result<CrewGoal, ApiError> {
        let state = self.state();
        state
            .goals
            .get(goal)
            .map(|found| state.goal_view(found))
            .ok_or_else(|| goal_not_found(goal))
    }

    /// The goal whose 駕駛員 conversation `session` is now.
    pub(crate) fn goal_of_session(&self, session: &str) -> Option<String> {
        self.state()
            .goals
            .values()
            .find(|goal| {
                goal.session
                    .as_deref()
                    .is_some_and(|own| own.eq_ignore_ascii_case(session))
            })
            .map(|goal| goal.id.clone())
    }

    /// Changes a goal, keeps it and tells everyone.
    pub(super) async fn change_goal(
        &self,
        goal: &str,
        edit: impl FnOnce(&mut Goal) + Send,
    ) -> Result<CrewGoal, ApiError> {
        {
            let mut state = self.state();
            let found = state
                .goals
                .get_mut(goal)
                .ok_or_else(|| goal_not_found(goal))?;
            edit(found);
            found.updated_at = Timestamp::now();
        }
        self.keep_goal(goal).await?;
        self.publish_goal(goal);
        self.goal_view(goal)
    }

    /// Writes a goal as it is now; later writes win.
    pub(super) async fn keep_goal(&self, goal: &str) -> Result<(), ApiError> {
        let _saving = self.saving.lock().await;
        let Some(record) = self.state().goals.get(goal).map(Goal::record) else {
            return Ok(());
        };
        self.store
            .call(move |store| store.save_crew_goal(&record))
            .await
    }

    pub(super) fn publish_goal(&self, goal: &str) {
        let view = {
            let mut state = self.state();
            let Some(view) = state.goals.get(goal).map(|found| state.goal_view(found)) else {
                return;
            };
            if let Some(found) = state.goals.get_mut(goal) {
                found.told = view.counts;
            }
            view
        };
        let project = view.project.clone();
        self.events.publish(Event::CrewGoal(Box::new(view)));
        self.inbox_changed(Some(&project));
    }

    /// Tells of a goal whose counts changed.
    pub(super) fn publish_counts(&self, goal: &str) {
        let has_changed = {
            let state = self.state();
            state
                .goals
                .get(goal)
                .is_some_and(|found| state.counts(found) != found.told)
        };
        if has_changed {
            self.publish_goal(goal);
        }
    }

    /// Makes the goal and has the lead step start it. Without one, the goal waits.
    pub(crate) async fn start_goal(
        self: &Arc<Self>,
        params: StartCrewGoal,
    ) -> Result<CrewGoal, ApiError> {
        let project = self.project(&params.project)?;
        let text = words::plain("text", &params.text)?;
        let lead = pilot_of(&project.view.members, None, params.lead.as_deref());
        words::no_command_first(&text, lead)?;
        let text = validate::text("text", &text, MAX_TEXT_BYTES)?;
        if text.is_empty() && params.images.is_empty() {
            return Err(invalid(
                "text",
                "empty",
                "the goal's first message is empty",
            ));
        }
        let folder = Self::goal_folder(&project, params.folder.as_deref())?;
        if let Some(lead) = &params.lead
            && !project.member(lead).is_some_and(|member| member.is_lead)
        {
            return Err(super::directory::member_not_found(lead));
        }
        let base = match params.base.as_deref() {
            Some(base) => self.chosen_base(&project, &folder, base).await?,
            None => None,
        };
        let pictures = self.take_pictures(&params.project, &params.images)?;
        let made = NewGoal {
            project: params.project.clone(),
            title: title_of(&text),
            folder,
            wanted: params.lead,
            is_by_lead: false,
            base,
        };
        let id = match self.make_goal(made).await {
            Ok(id) => id,
            Err(error) => {
                self.images
                    .put_back(&params.project, &params.images, pictures);
                return Err(error);
            }
        };
        self.take_goal_up(&id, text, pictures).await?;
        self.goal_view(&id)
    }

    /// Makes a goal that no lead has taken up yet: its id. The room for it is looked at as it
    /// goes in, so that goals made at once never pass a limit together.
    pub(super) async fn make_goal(&self, made: NewGoal) -> Result<String, ApiError> {
        let taken = self.store.call(|store| store.crew_ids()).await?;
        let id = ids::short(b'o', |id| taken.contains(id))?;
        let now = Timestamp::now();
        let (project, is_by_lead) = (made.project.clone(), made.is_by_lead);
        let goal = Goal {
            wanted: made.wanted,
            ..Goal::from_record(CrewGoalRecord {
                id: id.clone(),
                project: made.project,
                title: made.title,
                folder: made.folder,
                session: None,
                lead: None,
                lead_provider: Provider::default(),
                state: word(&CrewGoalState::Starting),
                lead_changes: "[]".into(),
                repository: None,
                branch: None,
                base: None,
                work_branch: made.base,
                worktree: None,
                landing: None,
                is_archived: false,
                created_at: now,
                updated_at: now,
            })
        };
        {
            let mut state = self.state();
            let room = room_in(&state, &project).ok_or_else(|| project_not_found(&project))?;
            if room.open >= MAX_OPEN_GOALS {
                return Err(invalid(
                    "project",
                    "too_many_goals",
                    format!("a project has at most {MAX_OPEN_GOALS} goals; archive some first"),
                ));
            }
            if is_by_lead && let Some(refusal) = room.refusal() {
                return Err(refusal);
            }
            state.goals.insert(id.clone(), goal);
        }
        if let Err(error) = self.keep_goal(&id).await {
            self.state().goals.remove(&id);
            return Err(error);
        }
        self.publish_goal(&id);
        tracing::info!(goal = %id, "made a goal of the crew");
        Ok(id)
    }

    /// Has the lead step take a new goal up with its first message; without one, it waits.
    pub(super) async fn take_goal_up(
        &self,
        id: &str,
        text: String,
        pictures: Vec<Image>,
    ) -> Result<(), ApiError> {
        match self.lead() {
            Some(lead) => lead.start(id, text, pictures).await,
            None => self
                .change_goal(id, |goal| goal.state = CrewGoalState::Waiting)
                .await
                .map(drop),
        }
    }

    pub(crate) async fn open_goal(self: &Arc<Self>, goal: &str) -> Result<CrewGoal, ApiError> {
        self.goal_view(goal)?;
        if let Some(lead) = self.lead() {
            lead.open(goal).await?;
        }
        self.goal_view(goal)
    }

    /// A plugin opens the goal (`person::open_goal`): never against the person's stop.
    pub(super) async fn open_goal_for_plugin(
        self: &Arc<Self>,
        goal: &str,
    ) -> Result<CrewGoal, ApiError> {
        self.goal_view(goal)?;
        if let Some(lead) = self.lead() {
            lead.open_for_plugin(goal).await?;
        }
        self.goal_view(goal)
    }

    /// The person has the goal's lead go on in a new conversation.
    pub(crate) async fn open_goal_anew(self: &Arc<Self>, goal: &str) -> Result<CrewGoal, ApiError> {
        self.goal_view(goal)?;
        if let Some(lead) = self.lead() {
            lead.open_anew(goal).await?;
        }
        self.goal_view(goal)
    }

    /// `crew.sendGoal`: the person's words to 駕駛員, at once or as soon as a lead took it up.
    pub(crate) async fn send_goal(
        self: &Arc<Self>,
        params: SendCrewGoal,
    ) -> Result<CrewGoal, ApiError> {
        self.goal_view(&params.goal)?;
        let is_key = (1..=64).contains(&params.key.len())
            && params
                .key
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
        if !is_key {
            return Err(invalid(
                "key",
                "invalid",
                "key is 1 to 64 letters, digits, - or _",
            ));
        }
        let lead = self.lead().ok_or_else(|| {
            ApiError::invalid_request("the goals' conversations are not up yet; try again shortly")
        })?;
        let text = words::plain("text", &params.text)?;
        words::no_command(&text, self.pilot_now(&params.goal))?;
        let pictures = self.take_pictures(&params.goal, &params.images)?;
        let sent_at = Timestamp::now();
        let said = lead.say(&params.goal, params.key, text, pictures.clone());
        if let Err(error) = said.await {
            self.images.put_back(&params.goal, &params.images, pictures);
            return Err(error);
        }
        self.goal_spoken_to(&params.goal, sent_at);
        self.new_goal_seen(&params.goal).await;
        self.goal_view(&params.goal)
    }

    /// Whose the goal's conversation is, or would be if it went on now.
    fn pilot_now(&self, id: &str) -> Provider {
        let state = self.state();
        let Some(goal) = state.goals.get(id) else {
            return Provider::default();
        };
        let project = state.project(&goal.project);
        let cards = project.map_or(&[][..], |project| &project.view.members[..]);
        pilot_of(cards, goal.lead.as_ref(), goal.wanted.as_deref())
    }

    /// The pictures of a message to 駕駛員, held for `owner`, taken out.
    fn take_pictures(&self, owner: &str, ids: &[String]) -> Result<Vec<Image>, ApiError> {
        if ids.len() > MAX_STEER_IMAGES {
            return Err(invalid(
                "images",
                "too_many",
                format!("at most {MAX_STEER_IMAGES} pictures in a message"),
            ));
        }
        self.images
            .take(owner, ids)
            .map_err(|reason| invalid("images", "gone", reason))
    }

    /// The person said something to the goal, there or in its conversation, sent at `at`.
    pub(super) fn goal_spoken_to(&self, goal: &str, at: Timestamp) {
        if let Some(goal) = self.state().goals.get_mut(goal) {
            goal.spoke_at = goal.spoke_at.max(Some(at));
        }
    }

    /// Whether the person's latest words came after everything of the goal was done: they may
    /// have agreed to land it.
    pub(super) async fn may_have_agreed(&self, goal: &str) -> Result<bool, ApiError> {
        let spoke_at = {
            let state = self.state();
            let is_under_way = state.tasks.values().any(|task| {
                task.goal == goal
                    && matches!(
                        task.state,
                        CrewTaskState::Waiting | CrewTaskState::Working | CrewTaskState::Asking
                    )
            });
            if is_under_way {
                return Ok(false);
            }
            state.goals.get(goal).and_then(|goal| goal.spoke_at)
        };
        let Some(spoke_at) = spoke_at else {
            return Ok(false);
        };
        let wanted = goal.to_owned();
        let done_at = self
            .store
            .call(move |store| store.crew_goal_settled_at(&wanted))
            .await?;
        Ok(done_at.is_none_or(|done_at| done_at < spoke_at))
    }

    pub(crate) async fn update_goal(
        self: &Arc<Self>,
        params: UpdateCrewGoal,
    ) -> Result<CrewGoal, ApiError> {
        let title = params
            .title
            .as_deref()
            .map(|title| validate::line("title", title, MAX_TITLE_CHARS))
            .transpose()?;
        let is_archiving = params.is_archived == Some(true);
        if let Some(base) = params.base.as_deref() {
            self.change_base(&params.goal, base).await?;
        }
        let mut view = self
            .change_goal(&params.goal, |goal| {
                if let Some(title) = title {
                    goal.title = title;
                }
                if let Some(is_archived) = params.is_archived {
                    goal.is_archived = is_archived;
                }
            })
            .await?;
        if is_archiving {
            if let Some(lead) = self.lead() {
                lead.archive(&params.goal);
            }
            self.board_archived(&params.goal, &super::actions::By::You)
                .await;
            self.sweeps.wake.notify_one();
        }
        if self.new_goal_seen(&params.goal).await {
            view = self.goal_view(&params.goal)?;
        }
        Ok(view)
    }

    /// A plugin archives a goal, or takes it out of the archive (`person::update_goal`): what
    /// tells the person of a new goal stays for them, and its board closes in the plugin's name.
    pub(super) async fn archive_goal_for_plugin(
        self: &Arc<Self>,
        params: UpdateCrewGoal,
        by: &super::actions::By,
    ) -> Result<CrewGoal, ApiError> {
        let Some(is_archived) = params.is_archived else {
            return self.goal_view(&params.goal);
        };
        let view = self
            .change_goal(&params.goal, |goal| goal.is_archived = is_archived)
            .await?;
        if is_archived {
            if let Some(lead) = self.lead() {
                lead.archive(&params.goal);
            }
            self.board_archived(&params.goal, by).await;
            self.sweeps.wake.notify_one();
        }
        Ok(view)
    }

    /// Interrupts 駕駛員's turn, ends what it watches, and stops every task of the goal that
    /// works or waits.
    pub(crate) async fn stop_goal(self: &Arc<Self>, goal: &str) -> Result<CrewGoal, ApiError> {
        self.stop_goal_by(goal, &super::actions::By::You).await
    }

    /// [`Self::stop_goal`] as `by` asked: 駕駛員 hears a plugin's stop as that plugin's, and the
    /// goal's news waits for the person all the same.
    pub(super) async fn stop_goal_by(
        self: &Arc<Self>,
        goal: &str,
        by: &super::actions::By,
    ) -> Result<CrewGoal, ApiError> {
        self.goal_view(goal)?;
        let plugin = by.plugin().map(crate::plugins::said::who);
        let _stopped = self.stops.stop(goal, plugin).await;
        if let Some(lead) = self.lead() {
            lead.interrupt(goal).await;
        }
        self.end_lead_watches(goal, by).await;
        self.stop_after_moves(goal, by).await;
        let tasks: Vec<String> = {
            let state = self.state();
            state
                .tasks
                .values()
                .filter(|task| {
                    task.goal == goal
                        && matches!(
                            task.state,
                            CrewTaskState::Waiting | CrewTaskState::Working | CrewTaskState::Asking
                        )
                })
                .map(|task| task.id.clone())
                .collect()
        };
        for task in tasks {
            // 駕駛員 was stopped with them: it is not woken for each.
            let _ = self.stop_task_by(&task, by.quietly()).await;
        }
        self.goal_view(goal)
    }

    /// See [`super::lead_port::CrewForLead::update`].
    pub(super) async fn lead_update(
        &self,
        goal: &str,
        update: LeadUpdate,
    ) -> Result<CrewGoal, ApiError> {
        let is_kept = update.state.is_some()
            || update.session.is_some()
            || update.lead.is_some()
            || update.title.is_some()
            || update.lead_change.is_some();
        {
            let mut state = self.state();
            let found = state
                .goals
                .get_mut(goal)
                .ok_or_else(|| goal_not_found(goal))?;
            if let Some(next) = update.state {
                found.state = next;
            }
            if let Some(waiting) = update.waiting {
                found.waiting = waiting;
            }
            if let Some(delay) = update.delay {
                found.delay = delay;
            }
            if let Some(goes_on_at) = update.goes_on_at {
                found.goes_on_at = goes_on_at;
            }
            if let Some(waiting) = update.waiting_messages {
                found.waiting_messages = waiting;
            }
            if let Some(waits) = update.news_waits {
                found.news_waits = waits;
            }
            if let Some(session) = update.session {
                found.session = Some(session);
            }
            if let Some(lead) = update.lead {
                found.lead = Some(lead);
            }
            if let Some(chat) = update.chat {
                found.chat = chat;
            }
            if let Some(host) = update.host {
                found.host = host;
            }
            if let Some(menu_since) = update.menu_since {
                found.menu_since = menu_since;
            }
            if let Some(record) = update.record {
                found.record_size = record;
            }
            if let Some(title) = update.title {
                found.title = title.chars().take(MAX_TITLE_CHARS).collect();
            }
            if let Some(change) = update.lead_change {
                found.lead_changes.push(change);
                let extra = found.lead_changes.len().saturating_sub(MAX_LEAD_CHANGES);
                found.lead_changes.drain(..extra);
            }
            found.updated_at = Timestamp::now();
        }
        if is_kept {
            self.keep_goal(goal).await?;
        }
        self.publish_goal(goal);
        self.tell_workers();
        self.goal_view(goal)
    }
}

/// Whose agent takes in what is said to a goal: its `lead`, else the card that is to take it up,
/// `wanted` or the first of `cards` that leads.
pub(super) fn pilot_of(
    cards: &[CrewMember],
    lead: Option<&TeamMemberRef>,
    wanted: Option<&str>,
) -> Provider {
    let first = || cards.iter().find(|card| card.is_lead);
    let wanted = cards.iter().find(|card| Some(card.id.as_str()) == wanted);
    let worker = lead.or_else(|| Some(&wanted.or_else(first)?.worker));
    worker.and_then(TeamMemberRef::provider).unwrap_or_default()
}

/// The first line of the first message, cut; none for pictures alone.
fn title_of(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    let line = crate::team::stream::clean(line, MAX_TITLE_CHARS);
    if line.is_empty() {
        "…".to_owned()
    } else {
        line
    }
}
