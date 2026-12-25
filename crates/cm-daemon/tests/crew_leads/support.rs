//! A daemon whose conversations run on scripted runners, with the accounts Work and Personal
//! (both sharing the project folder), and the goals' conversations over a stand-in core whose
//! project has a lead card for each, in that order.

use std::time::Duration;

use cm_client::Client;
use cm_daemon::testing::{
    CodexPerson, CrewLeads, FakeCore, FakeGoal, ScriptedConversation, ScriptedRunners, guest_codex,
    script_chats, start_crew_leads,
};
use cm_daemon::{Endpoints, Options, RuntimeChoice};
use cm_model::{InstanceId, Provider};
use cm_proto::chat::{ChatCommand, ChatRef};
use cm_proto::{
    CrewGoalState, CrewMember, NewInstance, ResourcesPatch, StartInstance, TeamMemberRef,
    TeamRolePreset, method,
};
use serde_json::json;
use tempfile::TempDir;

pub use crate::crew_chat::*;

use crate::common::{
    TestDaemon, WAIT, canonical, codex as accounts, create_proxy, fast_timing, project_dir, share,
};

/// How long a goal may go without a turn here before it is idle, and how often it is looked at.
pub const IDLE: Duration = Duration::from_millis(1500);
pub const TICK: Duration = Duration::from_millis(100);
pub const GOAL: &str = "oabc12";
pub const OTHER: &str = "oxyz99";
pub const PROJECT: &str = "gabc12";
pub const WORK_CARD: &str = "mwork1";
pub const PERSONAL_CARD: &str = "mpers1";

pub struct Crew {
    pub daemon: TestDaemon,
    pub cli: Client,
    pub work: InstanceId,
    pub personal: InstanceId,
    pub project: TempDir,
    pub core: FakeCore,
    pub leads: CrewLeads,
    pub runners: ScriptedRunners,
}

pub struct Setup {
    /// Whose agent in Work the first lead is.
    pub provider: Provider,
    pub is_personal_synced: bool,
    /// Whether the project folder is shared with Personal from the start.
    pub is_personal_shared: bool,
    pub has_personal: bool,
    pub seats: u32,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            provider: Provider::Claude,
            is_personal_synced: true,
            is_personal_shared: true,
            has_personal: true,
            seats: 2,
        }
    }
}

/// A daemon whose home folder, and so whose Claude Code library, is in `dir`.
async fn launch(dir: TempDir) -> TestDaemon {
    let shortcuts = crate::common::test_shortcuts(dir.path(), "/bin/zsh");
    let home = shortcuts.home.clone();
    TestDaemon::launch_with(dir, move |paths, secrets, open_app| Options {
        paths: paths.clone(),
        runtime: RuntimeChoice::Fake,
        secrets,
        home,
        timing: fast_timing(),
        shortcuts,
        endpoints: Endpoints::unchecked(),
        open_app,
    })
    .await
}

/// One with Claude and, as `has_codex` says, Codex.
async fn account(client: &Client, name: &str, is_synced: bool, has_codex: bool) -> InstanceId {
    let proxy = create_proxy(client, &format!("{name} proxy")).await;
    client
        .call::<method::InstanceCreate>(NewInstance {
            name: name.into(),
            proxy_id: Some(proxy),
            color: None,
            timezone: Some("Asia/Taipei".into()),
            locale: None,
            follow_proxy_region: None,
            resources: ResourcesPatch::default(),
            share_sessions: true,
            sync_host_sessions: is_synced,
            claude_version: None,
            has_claude: true,
            has_codex,
        })
        .await
        .unwrap()
        .instance
        .id
}

/// Somebody signs in to the Codex of `account`, whose Linux runs from now on.
async fn sign_in_to_codex(daemon: &TestDaemon, account: InstanceId) {
    let email = "me@example.com";
    let guest = guest_codex(daemon.paths.data_dir(), account).unwrap();
    guest.set_person(CodexPerson::SignedIn(email.into()));
    let window = accounts::window(daemon).await;
    accounts::start(&window, account).await;
    let expected = accounts::signed_in(email);
    accounts::until(&window, account, |codex| codex.sign_in == expected).await;
}

pub fn card(
    id: &str,
    name: &str,
    account: InstanceId,
    account_name: &str,
    seats: u32,
) -> CrewMember {
    CrewMember {
        id: id.into(),
        name: name.into(),
        avatar: TeamRolePreset::Lead.default_avatar(),
        worker: TeamMemberRef::Account(account),
        worker_name: account_name.into(),
        is_lead: true,
        model: None,
        effort: None,
        tier: None,
        seats,
        note: None,
        engine: None,
        is_held: false,
        spec_template: Vec::new(),
        handbook_sections: Vec::new(),
        held_by: None,
        is_verifier: false,
    }
}

pub fn script(daemon: &TestDaemon) -> ScriptedRunners {
    script_chats(daemon.paths.data_dir(), Duration::from_millis(400), TICK).unwrap()
}

impl Crew {
    pub async fn start(setup: Setup) -> Self {
        let dir = TempDir::new().unwrap();
        let daemon = launch(dir).await;
        let cli = daemon.client().await;
        let has_codex = setup.provider == Provider::Codex;
        let work = account(&cli, "Work", true, has_codex).await;
        let personal = account(&cli, "Personal", setup.is_personal_synced, false).await;
        match setup.provider {
            Provider::Claude => {}
            Provider::Codex => sign_in_to_codex(&daemon, work).await,
        }
        let project = project_dir();
        share(&cli, project.path(), work).await;
        if setup.is_personal_shared {
            share(&cli, project.path(), personal).await;
        }
        let runners = script(&daemon);
        let core = FakeCore::default();
        let mut cards = vec![CrewMember {
            worker: TeamMemberRef::of(work, setup.provider),
            ..card(WORK_CARD, "駕駛員", work, "Work", setup.seats)
        }];
        if setup.has_personal {
            cards.push(card(
                PERSONAL_CARD,
                "駕駛員 2",
                personal,
                "Personal",
                setup.seats,
            ));
        }
        let folder = canonical(project.path()).to_str().unwrap().to_owned();
        core.set_project(cards, vec![folder]);
        core.set_words("- 前端: Codex, 2 seats free", "Build with just build.");
        let leads = start_crew_leads(daemon.paths.data_dir(), &core, IDLE, TICK)
            .await
            .unwrap();
        Self {
            daemon,
            cli,
            work,
            personal,
            project,
            core,
            leads,
            runners,
        }
    }

    /// `account`'s simulated Linux runs.
    pub async fn boot(&self, account: InstanceId) {
        self.cli
            .call::<method::InstanceStart>(StartInstance {
                instance: account.to_string(),
                wait: true,
            })
            .await
            .unwrap();
    }

    pub fn folder(&self) -> String {
        canonical(self.project.path()).to_str().unwrap().to_owned()
    }

    pub fn instance(id: InstanceId) -> cm_proto::chat::InstanceId {
        id.to_string().parse().unwrap()
    }

    pub fn add_goal(&self, id: &str) {
        self.core
            .add_goal(id, PROJECT, "Fix the login page", &self.folder());
    }

    /// A new goal whose first message is `text`, once a lead was chosen for it.
    pub async fn start_goal(&self, id: &str, text: &str) -> FakeGoal {
        self.add_goal(id);
        self.leads.start(id, text).await.unwrap();
        self.goal(id)
    }

    pub fn goal(&self, id: &str) -> FakeGoal {
        self.core.goal(id).unwrap()
    }

    /// Waits until goal `id` stands as `wanted` says.
    pub async fn until(
        &self,
        id: &str,
        what: &str,
        wanted: impl Fn(&FakeGoal) -> bool,
    ) -> FakeGoal {
        tokio::time::timeout(WAIT, async {
            loop {
                let goal = self.goal(id);
                if wanted(&goal) {
                    return goal;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("the goal comes to be {what}: {:?}", self.goal(id)))
    }

    pub async fn until_running(&self, id: &str) -> FakeGoal {
        self.until(id, "running", |goal| goal.state == CrewGoalState::Running)
            .await
    }

    pub async fn until_idle(&self, id: &str) -> FakeGoal {
        self.until(id, "idle", |goal| goal.state == CrewGoalState::Idle)
            .await
    }

    pub async fn until_waiting(&self, id: &str) -> FakeGoal {
        self.until(id, "waiting", |goal| goal.state == CrewGoalState::Waiting)
            .await
    }

    /// The goal once `account` runs it.
    pub async fn until_on(&self, id: &str, account: InstanceId) -> FakeGoal {
        let instance = Self::instance(account);
        self.until(id, "on the other lead", |goal| {
            goal.chat
                .as_ref()
                .is_some_and(|chat| chat.instance == instance)
        })
        .await
    }

    /// The scripted conversation that runs `chat`, once it was started.
    pub async fn conversation(&self, chat: &ChatRef) -> ScriptedConversation {
        tokio::time::timeout(WAIT, async {
            loop {
                if let Some(found) = self.runners.find(chat) {
                    return found;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the conversation starts")
    }

    /// A goal whose lead got going and took its first message in.
    pub async fn running(&self, id: &str) -> (FakeGoal, ScriptedConversation) {
        let goal = self.start_goal(id, "Fix the login page").await;
        let work = self.conversation(goal.chat.as_ref().unwrap()).await;
        work.lines(hello());
        let goal = self.until_running(id).await;
        entered(&work, "Fix the login page").await;
        (goal, work)
    }

    /// Such a goal after its first turn, which Claude answered.
    pub async fn answered(&self, id: &str) -> (FakeGoal, ScriptedConversation) {
        let (goal, work) = self.running(id).await;
        work.lines(answered("t1", "Fix the login page", "On it."));
        (goal, work)
    }

    /// Such a goal with its first turn under way.
    pub async fn mid_turn(&self, id: &str) -> (FakeGoal, ScriptedConversation) {
        let (goal, work) = self.running(id).await;
        work.lines(took("t1", "Fix the login page"));
        settle().await;
        (goal, work)
    }

    /// Claude Code's record of `session` in the shared library, as a synced lead leaves it:
    /// another synced lead can take the conversation up from it.
    pub fn record(&self, session: &str) {
        crate::hidden::transcript(self, session, "Fix the login page");
    }

    pub async fn stop(self) {
        self.leads.stop().await;
        drop(self.cli);
        self.daemon.stop().await;
    }

    /// The daemon stops and starts again on the same data, as an app update has it; the core
    /// keeps what it knew.
    pub async fn restarted(self) -> Self {
        self.leads.stop().await;
        drop(self.cli);
        let dir = self.daemon.stop().await;
        let daemon = launch(dir).await;
        let cli = daemon.client().await;
        let runners = script(&daemon);
        let leads = start_crew_leads(daemon.paths.data_dir(), &self.core, IDLE, TICK)
            .await
            .unwrap();
        Self {
            daemon,
            cli,
            leads,
            runners,
            ..self
        }
    }
}

/// The person sends `text` in conversation `chat`, as the app does.
pub async fn send(crew: &Crew, chat: &ChatRef, key: &str, text: &str) {
    let command: ChatCommand = serde_json::from_value(json!({
        "chat": chat, "key": key, "action": {"kind": "send", "text": text, "when": "queue"},
    }))
    .unwrap();
    crew.cli
        .call::<method::ChatCommandSend>(command)
        .await
        .unwrap();
}
