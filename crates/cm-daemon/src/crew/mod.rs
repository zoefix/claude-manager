//! 協作 (`docs/crew.md`): projects with member cards, goals (one 駕駛員 conversation each) and
//! tasks, each one member's conversation. 駕駛員 names the member of every task; nothing here ever
//! gives a task to another.
//!
//! Everything the daemon holds of it is in one [`State`] behind one lock, never held across an
//! await; the store keeps it ([`Crew::keep`]). Engines run the conversations (`engine`), the
//! lead step runs 駕駛員's (`lead_port`), git runs in an account's Linux (`git`).

mod actions;
mod allow;
mod answers;
pub(crate) mod asker;
mod asks;
mod board;
pub(crate) mod convert;
mod dashboard;
mod diff;
mod digest;
mod directory;
pub(crate) mod engine;
mod folder;
mod git;
mod goal_base;
mod goals;
mod grants;
mod handin;
pub(crate) mod handlers;
mod ids;
mod inbox;
mod jobs;
mod landing;
pub(crate) mod language;
pub(crate) mod lead;
mod lead_goals;
pub(crate) mod lead_port;
mod limits;
mod lineup;
mod machines;
mod messages;
mod news;
mod notices;
mod pause;
mod persist;
pub(crate) mod person;
mod port;
mod prompt;
mod results;
mod review;
mod run;
mod schedule;
mod scope;
mod stops;
#[cfg(test)]
pub(crate) mod tests;
pub(crate) mod threads;
mod tools;
mod transcript;
mod waits;
pub(crate) mod words;
mod workers;
mod worktrees;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::Duration;

use cm_model::{InstanceId, Language, Provider};
use cm_proto::{ApiError, ClaudeEngine, CrewClosedHow, CrewTask, Event, Removed, TeamMemberRef};
use jiff::{SignedDuration, Timestamp};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use self::board::Task;
use self::directory::Project;
use self::engine::Engine;
use self::git::Repos;
use self::goals::Goal;
use self::lead_port::LeadSteps;
use self::workers::{SignIn, Worker};
use crate::chat::Left;
use crate::codex::CodexAccounts;
use crate::daemon::Daemon;
use crate::events::EventBus;
use crate::store_handle::StoreHandle;
use crate::team::{Linux, Team};

pub(crate) use self::asks::cursor_after as decision_cursor;
pub(crate) use self::asks::kept_back::without_command;
pub(crate) use self::asks::notice::ASK_CALL;
pub(crate) use self::grants::LeadAdmission;
pub(crate) use self::tools::member::for_person as report_for_person;
pub(crate) use self::tools::{
    LEAD_ALLOW_RULE, LEAD_SERVER_NAME, LEAD_SERVER_PREFIX, OwnTools, TASK_ALLOW_RULE,
    TASK_SERVER_NAME, TASK_SERVER_PREFIX, serve_lead, serve_task,
};
pub(crate) use self::workers::AgentReading;

/// What an earlier version had running may go on this long while it ends.
const LEFT_GRACE: SignedDuration = SignedDuration::from_mins(10);
/// How long stopping waits for running tasks to end and be kept.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(20);

/// As the daemon starts: the old teams are converted once. When that, or reading the crew,
/// fails, nothing runs, nothing is deleted, and every call says so.
pub(crate) async fn take_over(daemon: &Arc<Daemon>) {
    let crew = &daemon.crew;
    let converted = convert::run(&daemon.store, daemon.paths.data_dir(), daemon.language()).await;
    if let Err(error) = &converted {
        tracing::error!(code = %error.code, "could not convert the old teams; it is tried again at the next start");
        crew.say_trouble("the old teams could not be taken over");
    }
    if let Err(error) = crew.load().await {
        tracing::error!(code = %error.code, "could not read the crew");
        crew.say_trouble("its projects and goals could not be read");
    }
    let is_converted = converted.is_ok();
    let sessions = daemon.store.call(move |store| {
        let mut sessions = store.crew_sessions()?;
        let left = Left {
            ids: store.crew_work_ids()?,
            before: store
                .crew_sessions_since(Timestamp::now())?
                .checked_add(LEFT_GRACE)
                .ok(),
        };
        // Not the crew's tasks yet: their conversations stay out of the lists as before.
        if !is_converted {
            let jobs = store.list_team_jobs()?;
            let of_teams = jobs
                .into_iter()
                .filter(|job| job.team.is_some() && !job.is_legacy);
            sessions.extend(of_teams.filter_map(|job| job.session_id));
        }
        Ok((sessions, left))
    });
    match sessions.await {
        Ok((sessions, left)) => {
            daemon.chat.hidden.set_left(left);
            for session in sessions {
                daemon.chat.hidden.add_member(&session);
            }
        }
        Err(error) => {
            tracing::warn!(code = %error.code, "could not read which conversations are tasks'");
        }
    }
}

/// Starts the goals' conversations and the crew's work, before clients can ask for lists: first
/// what an earlier daemon left of conversations is cleared, then tasks go on in theirs.
pub(crate) async fn start(daemon: &Arc<Daemon>) {
    if daemon.crew.check().is_err() {
        // Nothing of the crew runs, but a crash may have left hand-in commands running.
        daemon.crew.end_left_commands();
        lead::hide(daemon).await;
        daemon.chat.hidden.told();
        return;
    }
    let core = Arc::clone(&daemon.crew) as Arc<dyn lead_port::CrewForLead>;
    let leads = lead::spawn(daemon, core).await;
    daemon.chat.hidden.told();
    let steps = Arc::clone(&leads) as Arc<dyn LeadSteps>;
    let _ = daemon.crew_leads.set(leads);
    daemon.crew.set_lead(&steps);
    let engines = engine::Engines::new(daemon);
    Engine::refresh(&engines).await;
    daemon.crew.set_engine(Arc::new(engines));
    // What is nearly used up holds from the first scheduling pass on.
    daemon.crew.watch_quota().await;
    daemon.crew.start(&daemon.shutdown);
}

/// Everything the crew holds.
#[derive(Default)]
struct State {
    projects: Vec<Project>,
    goals: HashMap<String, Goal>,
    /// Tasks that are not closed.
    tasks: BTreeMap<String, Task>,
    /// Closed tasks that open ones depend on, and how they were closed.
    closed: HashMap<String, CrewClosedHow>,
    /// Workers at a limit, or that cannot work.
    workers: HashMap<SignIn, Worker>,
    /// What the second sign-ins' own conversations said of their usage.
    second_windows: HashMap<cm_model::InstanceId, Vec<cm_proto::TeamQuotaReading>>,
    /// How the accounts' engines stand.
    linux: Option<Arc<dyn Linux>>,
    /// What the crew calls the accounts' agents and those of this computer, as they are now.
    names: HashMap<TeamMemberRef, String>,
    /// The accounts' own names.
    accounts: HashMap<InstanceId, String>,
    agents: HashMap<String, AgentReading>,
    paused: Option<Timestamp>,
    /// The plugin that paused all work; none: the person did.
    paused_by: Option<cm_proto::PluginActor>,
    next_run: u64,
    /// What holds new starts besides the workers' own state.
    capacity: workers::Capacity,
    /// What the goals' boards keep at hand (`threads`).
    board: threads::Held,
}

impl State {
    fn project(&self, id: &str) -> Option<&Project> {
        self.projects.iter().find(|project| project.view.id == id)
    }

    /// The card a task was given to, while it is there.
    fn card(&self, task: &Task) -> Option<&cm_proto::CrewMember> {
        self.project(&task.project)?.member(task.member.as_deref()?)
    }

    fn worker_name(&self, worker: &TeamMemberRef) -> Option<String> {
        self.names.get(worker).cloned()
    }

    /// The account's own name, whichever of its agents works.
    fn account_name(&self, account: InstanceId) -> Option<String> {
        self.accounts.get(&account).cloned()
    }

    /// Whose agent `worker` is, for words that give the account's own name: nothing is said of
    /// an account that has Claude alone.
    fn provider_said(&self, worker: &TeamMemberRef) -> Option<Provider> {
        let (account, provider) = (worker.account()?, worker.provider()?);
        let has_other = Provider::ALL.into_iter().any(|other| {
            let other = TeamMemberRef::of(account, other);
            other != *worker && self.names.contains_key(&other)
        });
        (has_other || !provider.is_claude()).then_some(provider)
    }
}

/// What the crew needs of the daemon.
pub(crate) struct Setup {
    pub(crate) store: StoreHandle,
    pub(crate) events: EventBus,
    /// The old implementation's leaf code: worktree turns, agent checks, usage readings.
    pub(crate) team: Arc<Team>,
    pub(crate) linux: Arc<dyn Linux>,
    pub(crate) codex: Arc<dyn CodexAccounts>,
    /// The daemon's data folder.
    pub(crate) data: PathBuf,
    pub(crate) language: Box<dyn Fn() -> Language + Send + Sync>,
}

pub(crate) struct Crew {
    me: Weak<Crew>,
    store: StoreHandle,
    events: EventBus,
    team: Arc<Team>,
    linux: Arc<dyn Linux>,
    codex: workers::Codex,
    repos: Arc<dyn Repos>,
    /// `<data>/teams`: members' pictures, tasks' transcripts.
    pictures: PathBuf,
    language: Box<dyn Fn() -> Language + Send + Sync>,
    engine: OnceLock<Arc<dyn Engine>>,
    /// Held by the daemon: it holds the crew.
    lead: OnceLock<Weak<dyn LeadSteps>>,
    state: Mutex<State>,
    /// Held while projects and members change, so that changes never overwrite each other.
    writing: tokio::sync::Mutex<()>,
    /// Tasks and goals are written one at a time, each as it is then.
    saving: tokio::sync::Mutex<()>,
    /// One scheduling pass at a time.
    passing: tokio::sync::Mutex<()>,
    memory: schedule::Memory,
    /// The state holds all the store keeps.
    is_loaded: std::sync::atomic::AtomicBool,
    wake: tokio::sync::Notify,
    workers_wake: tokio::sync::Notify,
    told: persist::Told,
    news: news::Desk,
    grants: grants::Grants,
    images: crate::team::live::images::Held,
    transcripts: transcript::Transcripts,
    limits: limits::Limits,
    runs: TaskTracker,
    closing: CancellationToken,
    /// Why nothing of it runs: what is kept could not be read.
    trouble: OnceLock<&'static str>,
    stops: stops::Stops,
    sweeps: actions::Sweeps,
    scratch: actions::Scratch,
    waits: waits::Waits,
    jobs: jobs::Jobs,
    machines: machines::Machines,
    dashboards: dashboard::Dashboards,
    hand_ins: handin::HandIns,
    diffs: diff::Diffs,
    worktrees: worktrees::Worktrees,
    reviews: review::Reviews,
    asks: asks::Asks,
    report_files: tools::files::Refused,
    digests: digest::Digests,
    inboxes: inbox::Inboxes,
    scopes: scope::Scopes,
    /// Turns in a row each task went on without getting anywhere.
    stalls: notices::Stalls,
    /// Goals whose 駕駛員 finished a turn that read the person's words.
    answered: tokio::sync::broadcast::Sender<String>,
}

impl std::fmt::Debug for Crew {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Crew").finish_non_exhaustive()
    }
}

impl Crew {
    pub(crate) fn new(setup: Setup) -> Arc<Self> {
        let repos = Arc::new(git::LinuxRepos::new(
            setup.store.clone(),
            Arc::clone(&setup.linux),
            Arc::clone(&setup.team),
        ));
        Self::with_repos(setup, repos)
    }

    fn with_repos(setup: Setup, repos: Arc<dyn Repos>) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            me: me.clone(),
            store: setup.store,
            events: setup.events,
            team: setup.team,
            linux: Arc::clone(&setup.linux),
            codex: workers::Codex::new(setup.codex),
            repos,
            pictures: setup.data.join("teams"),
            language: setup.language,
            engine: OnceLock::new(),
            lead: OnceLock::new(),
            state: Mutex::new(State {
                linux: Some(Arc::clone(&setup.linux)),
                ..State::default()
            }),
            writing: tokio::sync::Mutex::new(()),
            saving: tokio::sync::Mutex::new(()),
            passing: tokio::sync::Mutex::new(()),
            memory: schedule::Memory::default(),
            is_loaded: std::sync::atomic::AtomicBool::new(false),
            wake: tokio::sync::Notify::new(),
            workers_wake: tokio::sync::Notify::new(),
            told: persist::Told::default(),
            news: news::Desk::default(),
            grants: grants::Grants::default(),
            images: crate::team::live::images::Held::default(),
            transcripts: transcript::Transcripts::default(),
            limits: limits::Limits::default(),
            runs: TaskTracker::new(),
            closing: CancellationToken::new(),
            trouble: OnceLock::new(),
            stops: stops::Stops::default(),
            sweeps: actions::Sweeps::default(),
            scratch: actions::Scratch::default(),
            waits: waits::Waits::default(),
            jobs: jobs::Jobs::default(),
            machines: machines::Machines::default(),
            dashboards: dashboard::Dashboards::new(&setup.data),
            hand_ins: handin::HandIns::new(&setup.data),
            diffs: diff::Diffs::default(),
            worktrees: worktrees::Worktrees::default(),
            reviews: review::Reviews::default(),
            asks: asks::Asks::default(),
            report_files: tools::files::Refused::default(),
            digests: digest::Digests::default(),
            inboxes: inbox::Inboxes::default(),
            scopes: scope::Scopes::default(),
            stalls: notices::Stalls::default(),
            answered: tokio::sync::broadcast::channel(64).0,
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // Every change leaves the state consistent, even if a holder panicked.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn arc(&self) -> Option<Arc<Self>> {
        self.me.upgrade()
    }

    /// What runs members' conversations, for every kind of worker; nothing starts before it is
    /// set.
    pub(crate) fn set_engine(&self, engine: Arc<dyn Engine>) {
        let _ = self.engine.set(engine);
        self.kick();
    }

    fn engine(&self) -> Option<Arc<dyn Engine>> {
        self.engine.get().cloned()
    }

    /// What runs 駕駛員's conversations; without it news waits and goals wait for a lead.
    pub(crate) fn set_lead(&self, lead: &Arc<dyn LeadSteps>) {
        let _ = self.lead.set(Arc::downgrade(lead));
        self.wake_leads();
    }

    fn lead(&self) -> Option<Arc<dyn LeadSteps>> {
        self.lead.get().and_then(Weak::upgrade)
    }

    /// Looks at the waiting tasks again.
    pub(crate) fn kick(&self) {
        self.wake.notify_one();
    }

    fn is_closing(&self) -> bool {
        self.closing.is_cancelled()
    }

    /// The state holds all the store keeps.
    pub(crate) fn was_loaded(&self) -> bool {
        self.is_loaded.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Where goals whose 駕駛員 answered the person are told.
    pub(crate) fn answered(&self) -> tokio::sync::broadcast::Sender<String> {
        self.answered.clone()
    }

    /// The worker's name as it is now, while it is there.
    pub(crate) fn name_of(&self, worker: &TeamMemberRef) -> Option<String> {
        self.state().worker_name(worker)
    }

    /// The account's own name, whichever of its providers works.
    pub(crate) fn account_name(&self, account: InstanceId) -> Option<String> {
        self.state().account_name(account)
    }

    /// Which of its sign-ins an account works with itself, once its Linux was read.
    pub(crate) fn engine_of(&self, worker: &TeamMemberRef) -> Option<ClaudeEngine> {
        let TeamMemberRef::Account(account) = worker else {
            return None;
        };
        let standing = self.linux.engine(*account, None)?;
        standing.state.map(|_| standing.engine)
    }

    /// The engine the card of `task` names; `None` follows its account.
    pub(crate) fn engine_of_card(&self, task: &CrewTask) -> Option<ClaudeEngine> {
        let state = self.state();
        let project = state.project(&task.project)?;
        project.member(task.member.as_deref()?)?.engine
    }

    /// What a new project's lead card is called.
    fn lead_name(&self) -> &'static str {
        convert::preset_name("lead", (self.language)())
    }

    /// Reads what the store keeps, once, as the daemon starts.
    pub(crate) async fn load(&self) -> Result<(), ApiError> {
        self.reload_projects().await?;
        self.reload_names().await?;
        self.reload_agents().await?;
        let read = self
            .store
            .call(|store| {
                Ok((
                    store.crew_goals()?,
                    store.crew_closed_counts()?,
                    store.open_crew_tasks()?,
                    store.crew_messages()?,
                    store.crew_worker_states()?,
                    store.crew_pause_by()?,
                ))
            })
            .await?;
        let (goals, closed, tasks, messages, workers, paused) = read;
        {
            let mut state = self.state();
            state.goals = goals
                .into_iter()
                .map(|record| (record.id.clone(), Goal::from_record(record)))
                .collect();
            for (goal, count) in closed {
                if let Some(goal) = state.goals.get_mut(&goal) {
                    goal.closed = count;
                }
            }
            state.tasks = tasks
                .into_iter()
                .filter_map(Task::from_record)
                .map(|task| (task.id.clone(), task))
                .collect();
            for message in messages {
                if let Some(task) = state.tasks.get_mut(&message.task) {
                    task.live.unread.push(messages::unread(message, task.state));
                }
            }
            state.workers = workers::recall(workers);
            let (paused, paused_by) = match paused {
                Some((since, by)) => (
                    Some(since),
                    by.as_deref().and_then(board::record::from_json),
                ),
                None => (None, None),
            };
            state.paused = paused;
            state.paused_by = paused_by;
            for goal in state.goals.values_mut() {
                // Nothing runs it yet; the lead step takes it up again.
                goal.state = cm_proto::CrewGoalState::Idle;
                goal.landing_ended();
            }
        }
        self.recall_engines().await?;
        self.is_loaded
            .store(true, std::sync::atomic::Ordering::SeqCst);
        self.recall_closed().await?;
        self.recall_results().await?;
        self.load_news().await?;
        self.load_asks().await?;
        self.recall_waits().await?;
        self.recall_held_reports().await?;
        self.recall_allowed().await?;
        self.recall_rules().await?;
        self.recall_hand_in_asks().await?;
        self.load_board().await?;
        self.resume_after_restart().await;
        // What its verifiers were to be given when it stopped (`review::verify`).
        self.start_verifying();
        // Their leads were told when it happened.
        self.knows_stuck(None);
        Ok(())
    }

    /// What the open tasks' conversations last ran with.
    async fn recall_engines(&self) -> Result<(), ApiError> {
        let open: Vec<(String, InstanceId, String)> = self
            .state()
            .tasks
            .values()
            .filter_map(|task| match (&task.worker, &task.session) {
                (TeamMemberRef::Account(account), Some(session)) => {
                    Some((task.id.clone(), *account, session.clone()))
                }
                _ => None,
            })
            .collect();
        let found = self
            .store
            .call(move |store| {
                open.into_iter()
                    .map(|(id, account, session)| {
                        let last = store.last_conversation_engine(account, &session)?;
                        Ok((id, account, last))
                    })
                    .collect::<Result<Vec<_>, cm_store::StoreError>>()
            })
            .await?;
        let mut state = self.state();
        for (id, account, last) in found {
            let last = last.as_deref().and_then(ClaudeEngine::from_word);
            if let (Some(task), Some(last)) = (state.tasks.get_mut(&id), last) {
                task.live.last = Some(workers::SignIn {
                    worker: TeamMemberRef::Account(account),
                    is_second: last == ClaudeEngine::Desktop,
                    family: None,
                });
            }
        }
        Ok(())
    }

    /// Starts the crew's loops until the daemon stops.
    pub(crate) fn start(self: &Arc<Self>, shutdown: &CancellationToken) {
        self.follow_names(shutdown.child_token());
        self.follow_agents(shutdown.child_token());
        self.start_scheduler(shutdown.child_token());
        self.start_telling(shutdown.child_token());
        self.start_worker_checks(shutdown.child_token());
        self.start_transcripts(shutdown.child_token());
        self.start_sweeping(shutdown.child_token());
        self.start_waits(shutdown.child_token());
        self.start_reminders(shutdown.child_token());
        self.start_jobs(shutdown.child_token());
        self.start_hand_ins(shutdown.child_token());
        self.start_spares(shutdown.child_token());
        self.start_disk_watch(shutdown.child_token());
        self.start_dashboards(shutdown.child_token());
        self.start_board(shutdown.child_token());
        self.kick();
    }

    /// From now on nothing of the crew runs, and its calls say why.
    fn say_trouble(&self, what: &'static str) {
        let _ = self.trouble.set(what);
    }

    /// Refuses when what the store keeps of the crew could not be read.
    pub(crate) fn check(&self) -> Result<(), ApiError> {
        match self.trouble.get() {
            None => Ok(()),
            Some(what) => Err(ApiError::internal(format!(
                "協作 cannot run: {what}. Nothing was changed or deleted; Claude Manager tries again when it starts next"
            ))
            .with_param("reason", "crew_unreadable")),
        }
    }

    /// Whether `task` is one of the crew's that may run.
    pub(crate) fn has_task(&self, task: &str) -> bool {
        self.state().tasks.contains_key(task)
    }

    /// Everything was erased from the store: what is held of it goes too, and its files.
    pub(crate) async fn erased(&self) {
        let (running, goals, projects) = {
            let state = self.state();
            (
                state.tasks.keys().cloned().collect::<Vec<_>>(),
                state.goals.keys().cloned().collect::<Vec<_>>(),
                state
                    .projects
                    .iter()
                    .map(|project| project.view.id.clone())
                    .collect::<Vec<_>>(),
            )
        };
        self.grants.revoke_all();
        for task in &running {
            self.tell_to_end(task);
        }
        for goal in &goals {
            if let Some(lead) = self.lead() {
                lead.end(goal).await;
            }
            self.stops.forget(goal);
        }
        for project in &projects {
            self.remove_pictures(project).await;
        }
        {
            let mut state = self.state();
            state.projects.clear();
            state.tasks.clear();
            state.goals.clear();
            state.workers.clear();
            state.closed.clear();
            state.paused = None;
            state.paused_by = None;
            state.board = threads::Held::default();
        }
        self.transcripts.forget_all();
        self.jobs_erased().await;
        self.forget_dashboards().await;
        for id in projects {
            self.remove_transcripts(&id).await;
            self.events
                .publish(Event::CrewProjectRemoved(Removed { id }));
        }
        self.tell_workers();
    }

    /// Ends every run; their tasks go on when the next daemon starts.
    pub(crate) async fn shutdown(&self) {
        self.closing.cancel();
        let running: Vec<String> = {
            let state = self.state();
            state
                .tasks
                .values()
                .filter(|task| task.live.run.is_some())
                .map(|task| task.id.clone())
                .collect()
        };
        for task in &running {
            self.tell_to_end(task);
        }
        self.runs.close();
        if tokio::time::timeout(SHUTDOWN_GRACE, self.runs.wait())
            .await
            .is_err()
        {
            tracing::warn!("some runs of the crew did not end in time");
        }
    }

    fn task_folder(&self, project: &str) -> Option<PathBuf> {
        cm_proto::is_crew_project_id(project)
            .then(|| Path::new(&self.pictures).join(project).join("tasks"))
    }
}
