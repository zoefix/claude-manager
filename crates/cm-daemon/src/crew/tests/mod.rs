//! The crew with engines, git and a lead the test plays.
// The test Linux runs git and Mac paths.
#![cfg(unix)]

mod agents;
mod base;
mod board;
mod capacity;
mod choices;
mod claims;
mod codex;
mod cut;
mod directory;
mod dispatch;
mod engines;
mod flows;
mod forecast;
mod handover;
mod held;
mod holds;
mod kept;
mod landing;
mod lead;
mod looks;
mod memory;
mod merges;
mod next_account;
pub(in crate::crew) mod play;
mod plugins;
mod reads;
mod rests;
mod runs;
mod scratch;
mod sweep;
mod talk;
mod trees;
mod whole;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cm_model::{
    Environment, Folder, FolderId, FolderIdentity, InstanceId, InstanceName, Language, Locale,
    Resources, Timezone,
};
use cm_proto::{
    AddCrewMember, CrewActivityKind, CrewTask, CrewTaskState, NewCrewMember, NewCrewProject,
    StartCrewGoal, TeamMemberRef,
};
use cm_store::{HostAgentRecord, NewInstanceRecord, Store};
use jiff::Timestamp;
use serde_json::{Value, json};

use self::play::{Engines, Leads, Places, Played};
use super::{Crew, Setup};
use crate::events::EventBus;
use crate::store_handle::StoreHandle;
use crate::team::integration::tests::local::LocalLinux;
use crate::team::{Linux, Team};

pub(crate) struct Fixture {
    _dir: tempfile::TempDir,
    pub(crate) root: PathBuf,
    pub(super) repo: PathBuf,
    pub(crate) crew: Arc<Crew>,
    pub(super) team: Arc<Team>,
    pub(super) store: StoreHandle,
    pub(crate) events: EventBus,
    pub(super) linux: Arc<LocalLinux>,
    pub(super) engines: Arc<Engines>,
    pub(super) places: Arc<Places>,
    pub(super) leads: Arc<Leads>,
    pub(super) account: InstanceId,
    pub(super) other: InstanceId,
    pub(crate) project: String,
    pub(crate) goal: String,
    /// Ends the scheduler of the crew there is now.
    stop: tokio_util::sync::CancellationToken,
}

pub(super) fn account(store: &mut Store, name: &str) -> InstanceId {
    let id = InstanceId::generate();
    store
        .create_instance(NewInstanceRecord {
            id,
            name: InstanceName::parse(name).unwrap(),
            color: None,
            proxy_id: None,
            environment: Environment {
                timezone: Timezone::utc(),
                locale: Locale::parse("en_US.UTF-8").unwrap(),
            },
            resources: Resources::DEFAULT,
            hardware: cm_model::HardwareProfile::default(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            disk_location: None,
            has_claude: true,
            has_codex: false,
            created_at: Timestamp::UNIX_EPOCH,
        })
        .unwrap();
    id
}

pub(super) fn agent(store: &mut Store, id: &str, name: &str) {
    store
        .add_host_agent(&HostAgentRecord {
            id: id.into(),
            name: name.into(),
            kind: "codex".into(),
            cli: None,
            program: "/usr/bin/true".into(),
            args: Vec::new(),
            model: None,
            effort: None,
            concurrency: 1,
            version: None,
            created_at: Timestamp::UNIX_EPOCH,
            codex_home: None,
        })
        .unwrap();
}

pub(super) fn share(store: &mut Store, path: &std::path::Path, accounts: &[InstanceId]) {
    let folder = Folder {
        id: FolderId::generate(),
        path: path.to_str().unwrap().to_owned(),
        identity: FolderIdentity {
            file_id: 1,
            birth_ns: 1,
        },
        created_at: Timestamp::UNIX_EPOCH,
    };
    store.create_folder(&folder, accounts, &[]).unwrap();
}

/// What the crew needs of a daemon, in `root`.
pub(super) fn setup(
    root: &std::path::Path,
    store: &StoreHandle,
    events: &EventBus,
    linux: &Arc<LocalLinux>,
) -> Setup {
    let linux = Arc::clone(linux) as Arc<dyn Linux>;
    let team = Team::new(
        store.clone(),
        events.clone(),
        root.join("instances"),
        Arc::clone(&linux),
        crate::team::testing::computer(root),
        Box::new(|| Language::En),
    );
    Setup {
        store: store.clone(),
        events: events.clone(),
        team,
        linux,
        codex: Arc::new(crate::codex::NoCodex::default()),
        data: root.to_owned(),
        language: Box::new(|| Language::En),
    }
}

/// A project of Lead (an account), Front (an account, live) and Codex (an agent, two seats), and
/// one goal.
pub(crate) async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let repo = root.join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    let mut store = Store::open_in_memory().unwrap();
    let lead = account(&mut store, "Boss");
    let other = account(&mut store, "Lucky");
    agent(&mut store, "a0001", "Codex");
    share(&mut store, &repo, &[lead, other]);
    let store = StoreHandle::new(store);
    let events = EventBus::new();
    let linux = LocalLinux::new();
    let mut fixture = Fixture {
        _dir: dir,
        crew: Crew::new(setup(&root, &store, &events, &linux)),
        team: setup(&root, &store, &events, &linux).team,
        root,
        repo,
        store,
        events,
        linux,
        engines: Arc::default(),
        places: Arc::default(),
        leads: Arc::default(),
        account: lead,
        other,
        project: String::new(),
        goal: String::new(),
        stop: tokio_util::sync::CancellationToken::new(),
    };
    fixture.places.use_folder(&fixture.root);
    fixture.restart().await;
    let project = fixture
        .crew
        .create_project(NewCrewProject {
            name: Some("Editor".into()),
            folders: vec![fixture.repo.display().to_string()],
            lead: Some(lead),
            lead_provider: None,
        })
        .await
        .unwrap();
    fixture.project = project.id;
    fixture.add("Front", TeamMemberRef::Account(other), 1).await;
    fixture
        .add("Codex", TeamMemberRef::Agent("a0001".into()), 2)
        .await;
    let goal = fixture
        .crew
        .start_goal(StartCrewGoal {
            project: fixture.project.clone(),
            text: "Ship it".into(),
            images: Vec::new(),
            folder: None,
            lead: None,
            base: None,
        })
        .await
        .unwrap();
    fixture.goal = goal.id;
    fixture
}

impl Fixture {
    /// Boss's, the lead's.
    pub(crate) fn account(&self) -> InstanceId {
        self.account
    }

    /// Boss's account has these from now on, as a new daemon finds it.
    pub(crate) async fn account_has(&mut self, claude: bool, codex: bool) {
        let account = self.account;
        self.store
            .call(move |store| {
                let mut account = store.instance(account)?.unwrap();
                (account.has_claude, account.has_codex) = (claude, codex);
                store.update_instance(&account)
            })
            .await
            .unwrap();
        self.restart().await;
    }

    /// A new daemon's crew on the same store, with the same engines, places and leads.
    pub(super) async fn restart(&mut self) {
        let setup = setup(&self.root, &self.store, &self.events, &self.linux);
        self.team = Arc::clone(&setup.team);
        let repos = Arc::clone(&self.places) as Arc<dyn super::Repos>;
        self.go_on(Crew::with_repos(setup, repos)).await;
    }

    /// The same with git itself instead of places the test says; the test makes the repository.
    pub(super) async fn use_git(&mut self) {
        let setup = setup(&self.root, &self.store, &self.events, &self.linux);
        self.team = Arc::clone(&setup.team);
        self.go_on(Crew::new(setup)).await;
    }

    async fn go_on(&mut self, crew: Arc<Crew>) {
        crew.load().await.unwrap();
        self.stop.cancel();
        self.stop = tokio_util::sync::CancellationToken::new();
        crew.start_scheduler(self.stop.clone());
        crew.start_transcripts(self.stop.clone());
        crew.set_engine(Arc::clone(&self.engines) as Arc<dyn super::Engine>);
        crew.set_lead(&(Arc::clone(&self.leads) as Arc<dyn super::LeadSteps>));
        self.crew = crew;
    }

    pub(super) async fn add(&self, name: &str, worker: TeamMemberRef, seats: u32) -> String {
        let project = self
            .crew
            .add_member(AddCrewMember {
                project: self.project.clone(),
                member: card(name, worker, seats),
            })
            .await
            .unwrap();
        project
            .members
            .iter()
            .find(|member| member.name == name)
            .unwrap()
            .id
            .clone()
    }

    /// Calls one of the goal's lead tools.
    pub(crate) async fn lead(&self, tool: &str, arguments: Value) -> Result<Value, String> {
        self.crew.call_lead_tool(&self.goal, tool, arguments).await
    }

    pub(crate) async fn member(
        &self,
        task: &str,
        tool: &str,
        arguments: Value,
    ) -> Result<Value, String> {
        self.crew.call_member_tool(task, tool, arguments).await
    }

    /// Hands one task to `member`; its id.
    pub(crate) async fn start(&self, member: &str) -> String {
        self.start_with(member, json!({})).await
    }

    pub(super) async fn start_with(&self, member: &str, more: Value) -> String {
        let row = self.start_row(member, more).await;
        let id = row["id"].as_str();
        id.unwrap_or_else(|| panic!("{row}")).to_owned()
    }

    /// What `start` answers about one task for `member`.
    pub(super) async fn start_row(&self, member: &str, more: Value) -> Value {
        let mut item = json!({"title": "Do it", "spec": "All of it.", "member": member});
        for (name, value) in more.as_object().unwrap() {
            item[name] = value.clone();
        }
        let answer = self.lead("start", json!({"tasks": [item]})).await.unwrap();
        answer["tasks"][0].clone()
    }

    /// A task of `member` whose run the test plays, in its first turn: the crew knows of it.
    pub(super) async fn playing(&self, member: &str) -> (String, Played) {
        let task = self.start(member).await;
        let run = self.engines.next().await;
        assert_eq!(run.spec.task, task);
        run.started("s-1").await;
        self.until_that(&task, |view| {
            let doing = view.activity.as_ref().map(|doing| doing.kind);
            doing == Some(CrewActivityKind::Thinking)
        })
        .await;
        (task, run)
    }

    pub(crate) async fn view(&self, task: &str) -> CrewTask {
        self.crew.task_view(task).await.unwrap()
    }

    /// Waits until the task is in `state`.
    pub(crate) async fn until(&self, task: &str, state: CrewTaskState) -> CrewTask {
        self.until_that(task, |view| view.state == state).await
    }

    pub(crate) async fn until_that(
        &self,
        task: &str,
        is_it: impl Fn(&CrewTask) -> bool,
    ) -> CrewTask {
        for _ in 0..2000 {
            let view = self.view(task).await;
            if is_it(&view) {
                return view;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("it never came: {:?}", self.view(task).await);
    }

    /// Every use of the store waits until the answer is dropped.
    pub(super) fn hold_store(&self) -> std::sync::mpsc::Sender<()> {
        let (release, held) = std::sync::mpsc::channel::<()>();
        let store = self.store.clone();
        tokio::spawn(async move {
            let _ = store
                .call(move |_| {
                    let _ = held.recv();
                    Ok(())
                })
                .await;
        });
        release
    }

    /// Waits until the goal has its branch.
    pub(super) async fn until_branch(&self) {
        for _ in 0..2000 {
            if self.crew.goal_view(&self.goal).unwrap().branch.is_some() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("the goal has no branch");
    }

    /// The news the goal's lead has, worded.
    pub(super) fn news(&self) -> String {
        self.crew
            .news_for(&self.goal)
            .map(|news| news.text)
            .unwrap_or_default()
    }

    pub(super) async fn read_news(&self) -> String {
        let Some(news) = self.crew.news_for(&self.goal) else {
            return String::new();
        };
        self.crew.news_told(&self.goal, news.ids).await;
        news.text
    }
}

pub(super) fn card(name: &str, worker: TeamMemberRef, seats: u32) -> NewCrewMember {
    NewCrewMember {
        engine: None,
        name: name.into(),
        worker,
        avatar: None,
        is_lead: false,
        model: None,
        effort: None,
        tier: None,
        seats: Some(seats),
        note: None,
        spec_template: None,
        handbook_sections: None,
        is_verifier: None,
    }
}

impl Fixture {
    /// The worker's rest ends as its reset passes, or as its hour does when none was known.
    pub(super) fn end_rest_by_time(&self, worker: &TeamMemberRef, is_known: bool) {
        let mut state = self.crew.state();
        if let Some(found) = state.workers.get_mut(&worker.into()) {
            found.kind = super::workers::Kind::Resting {
                until: Timestamp::UNIX_EPOCH,
                shown: is_known.then_some(Timestamp::UNIX_EPOCH),
                since: Timestamp::UNIX_EPOCH,
            };
        }
    }
}
