//! `chat.start` in an account with Claude, Codex or both: whom a conversation is with
//! (`provider.rs`), whose starter starts it (`by_provider.rs`), and that a restart changes
//! neither; and the ids one with Codex goes by. Both starters are scripted, and note what they
//! were handed.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cm_model::Provider::{self, Claude, Codex};
use cm_model::{InstanceId, Preferences};
use cm_proto::chat::{
    Capability, ChatEndReason, ChatImageChunk, ChatImageQuery, ChatListQuery, ChatOpened, ChatRef,
    ChatStarted, ImageType, OpenChat, PermissionModeId, StartChat,
};
use cm_proto::{ApiError, ChatRecord, ClientKind, ErrorCode, NoticeCode, PluginActor};
use cm_store::CodexThreadRecord;
use jiff::Timestamp;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use tokio::sync::{broadcast, watch};

use super::by_provider::ByProvider;
use super::codex::CodexStarter;
use super::handle::DaemonOpener;
use super::handlers::offered;
use super::persist::{self, SavedConversation};
use super::queue::ChatPush;
use super::runners::{LaunchChoice, LaunchStart, Runner, RunnerConfig, Starter};
use super::take_up::{PhoneTakeUp, TakenUp};
use super::{
    Archive, ChatChange, ChatService, Live, Location, RecentPage, RecordPlace, Sharing,
    Surroundings, Viewer,
};
use crate::chat_host::{ChatHosts, Host};
use crate::codex::NoCodex;
use crate::events::EventBus;
use crate::mcp::codex::NoServers;
use crate::testing::{ScriptedConversation, ScriptedRunners, ready_and_hello};

mod phone_ids;

const ACCOUNT: &str = "11111111-2222-4333-8444-555555555555";
const FOLDER: &str = "/work/app";
/// Saved conversations.
const ONE: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const TWO: &str = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const THREE: &str = "2f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
/// Whom an account has.
const BOTH: &[Provider] = &[Claude, Codex];
const CLAUDE_ALONE: &[Provider] = &[Claude];
const CODEX_ALONE: &[Provider] = &[Codex];
/// How long what comes a moment later is waited for.
const PATIENCE: Duration = Duration::from_secs(10);

/// What was asked of the account's Claude Desktop.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    /// Whether it runs.
    Running,
    /// Whether it has this conversation open.
    Open(String),
}

/// The account: whom it has, what its Codex listed, and its Claude Desktop, which runs.
struct Account {
    has: Vec<Provider>,
    codex_threads: Vec<String>,
    /// Whether Claude Desktop has whatever it is asked about open.
    has_it_open: bool,
    asked: Mutex<Vec<Asked>>,
    /// The ids that conversations went by, each with the one its title and pin went on to.
    carried: Mutex<Vec<[String; 2]>>,
}

impl Account {
    fn with(has: &[Provider]) -> Self {
        Self {
            has: has.to_vec(),
            codex_threads: Vec::new(),
            has_it_open: false,
            asked: Mutex::default(),
            carried: Mutex::default(),
        }
    }

    fn whose_codex_listed(mut self, session: &str) -> Self {
        self.codex_threads.push(session.to_owned());
        self
    }

    fn ask(&self, asked: Asked) {
        self.asked.lock().unwrap().push(asked);
    }
}

#[async_trait]
impl Archive for Account {
    async fn recent(
        &self,
        _: Option<cm_proto::chat::InstanceId>,
        _: Option<&str>,
        _: Option<u32>,
    ) -> Result<RecentPage, ApiError> {
        Ok(RecentPage::default())
    }
    async fn locate(&self, _: &ChatRef) -> Result<Location, ApiError> {
        Ok(Location::Nowhere)
    }
    async fn providers(&self, _: InstanceId) -> Vec<Provider> {
        self.has.clone()
    }
    async fn is_codex_thread(&self, _: InstanceId, session: &str) -> bool {
        self.codex_threads.iter().any(|listed| listed == session)
    }
    async fn codex_threads(&self, _: InstanceId) -> Result<Vec<CodexThreadRecord>, ApiError> {
        let listed = |session: &String| CodexThreadRecord {
            thread: session.clone(),
            cwd: FOLDER.to_owned(),
            title: None,
            preview: Some("Fix the login page".to_owned()),
            is_headless: false,
            is_archived: false,
            created_at: Timestamp::UNIX_EPOCH,
            updated_at: Timestamp::UNIX_EPOCH,
        };
        Ok(self.codex_threads.iter().map(listed).collect())
    }
    async fn start_folder(&self, _: InstanceId, folder: &str) -> Result<String, ApiError> {
        Ok(folder.to_owned())
    }
    async fn sharing(&self, _: &str) -> Result<Sharing, ApiError> {
        Ok(Sharing::default())
    }
    /// Codex's list says where each ran.
    async fn record_place(
        &self,
        _: InstanceId,
        session: &str,
    ) -> Result<Option<RecordPlace>, ApiError> {
        let is_listed = self.codex_threads.iter().any(|listed| listed == session);
        Ok(is_listed.then(|| RecordPlace {
            cwd: FOLDER.to_owned(),
            project: FOLDER.to_owned(),
            worktree: None,
        }))
    }
    async fn carry_label(&self, _: InstanceId, former: &str, session: &str) {
        let carried = [former, session].map(str::to_owned);
        self.carried.lock().unwrap().push(carried);
    }
    async fn is_open_in(&self, _: InstanceId, session: &str) -> Result<bool, ApiError> {
        self.ask(Asked::Open(session.to_owned()));
        Ok(self.has_it_open)
    }
    async fn is_open_in_desktop(&self, _: InstanceId, session: &str) -> Result<bool, ApiError> {
        self.ask(Asked::Open(session.to_owned()));
        Ok(self.has_it_open)
    }
    fn with_claude_desktop(&self) -> Vec<InstanceId> {
        self.ask(Asked::Running);
        vec![account()]
    }
}

/// What a starter was handed: whom the host and the launch say it is with, and how it starts.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Handed {
    host: Provider,
    launch: Provider,
    start: LaunchStart,
}

fn with(provider: Provider, start: LaunchStart) -> Handed {
    Handed {
        host: provider,
        launch: provider,
        start,
    }
}

/// One provider's starter.
#[derive(Clone, Default)]
struct Side {
    runners: ScriptedRunners,
    handed: Arc<Mutex<Vec<Handed>>>,
}

impl Side {
    fn handed(&self) -> Vec<Handed> {
        self.handed.lock().unwrap().clone()
    }
}

impl Starter for Side {
    fn start(&self, host: Arc<Host>, config: RunnerConfig) -> Result<Arc<dyn Runner>, ApiError> {
        self.handed.lock().unwrap().push(Handed {
            host: host.provider,
            launch: config.launch.provider,
            start: config.start.clone(),
        });
        self.runners.start(host, config)
    }
}

struct Lab {
    dir: tempfile::TempDir,
    account: Arc<Account>,
    events: EventBus,
    chat: Arc<ChatService>,
    claude: Side,
    codex: Side,
    /// Every start has a key of its own.
    next_key: AtomicU32,
}

impl Lab {
    fn new(account: Account) -> Self {
        Self::on(tempfile::tempdir().unwrap(), Arc::new(account))
    }

    /// The daemon as it comes up on what is kept in `dir`.
    fn on(dir: tempfile::TempDir, account: Arc<Account>) -> Self {
        let (_, preferences) = watch::channel(Preferences::default());
        let events = EventBus::new();
        let hosts = ChatHosts::new(
            &dir.path().join("data"),
            &dir.path().join("run"),
            events.clone(),
            preferences,
            Duration::from_secs(60),
        );
        let chat = ChatService::new(Surroundings {
            hosts,
            accounts: Arc::new(|_| true),
            archive: Arc::clone(&account) as Arc<dyn Archive>,
            engines: Arc::new(super::engines::testing::Memory::default()),
        });
        let (claude, codex) = (Side::default(), Side::default());
        chat.use_starter(Arc::new(ByProvider::new(
            Arc::new(claude.clone()),
            Arc::new(codex.clone()),
        )));
        Self {
            dir,
            account,
            events,
            chat,
            claude,
            codex,
            next_key: AtomicU32::new(1),
        }
    }

    /// The daemon stops, and another comes up on what it kept.
    fn restarted(self) -> Self {
        Self::on(self.dir, self.account)
    }

    async fn start(&self, viewer: &Viewer, fields: Value) -> Result<ChatStarted, ApiError> {
        let key = self.next_key.fetch_add(1, Ordering::Relaxed);
        let mut start = json!({
            "instance": ACCOUNT,
            "folder": FOLDER,
            "key": format!("k{key}"),
            "text": "Hello",
            "mode": "default",
        });
        for (field, value) in fields.as_object().unwrap() {
            start[field] = value.clone();
        }
        let start: StartChat = serde_json::from_value(start).unwrap();
        self.chat.start(viewer, start).await
    }

    /// A tab of the app starts in its host, before its first message is written.
    async fn start_in(&self, host: &Host, mut fields: Value) -> Result<ChatStarted, ApiError> {
        fields["host"] = json!(host.id);
        fields["text"] = json!("");
        self.start(&window(), fields).await
    }

    /// The host of a new tab, made for a conversation with `provider`.
    async fn tab(&self, provider: Provider) -> Arc<Host> {
        let hosts = &self.chat.surroundings.hosts;
        let record = ChatRecord(json!({"v": 1, "tab": {"id": "t1"}}));
        let made = hosts
            .create(
                account(),
                provider,
                FOLDER.to_owned(),
                record,
                "0.1.0".to_owned(),
            )
            .await
            .unwrap();
        hosts.get(&made.id, |_| true).await.unwrap()
    }

    /// A tab that ended: with `provider` it ran `sessions`, `/clear` going from each to the next.
    async fn ended_tab(&self, provider: Provider, sessions: &[&str]) {
        let host = self.tab(provider).await;
        let last = sessions.last().unwrap();
        host.adopt(chat(last)).unwrap();
        let kept = SavedConversation {
            chats: sessions
                .iter()
                .map(|session| (*session).to_owned())
                .collect(),
            ..saved(provider, taken_up(last))
        };
        persist::save(&host.folder, &kept).unwrap();
        host.account_ended(NoticeCode::InstanceStopping);
    }

    async fn hosts(&self) -> Vec<Arc<Host>> {
        self.chat.surroundings.hosts.every().await
    }

    fn live(&self, chat: &ChatRef) -> Arc<Live> {
        self.chat.live(chat).unwrap()
    }

    /// What runs the conversation `session` with Codex, once anything does.
    async fn runs(&self, session: &str) -> ScriptedConversation {
        let runs = async {
            while !self.chat.runs(&chat(session)) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::time::timeout(PATIENCE, runs).await.unwrap();
        let host = self.live(&chat(session)).host.id.clone();
        self.codex.runners.conversation(&host).unwrap()
    }

    /// Codex opens the conversation `session` as soon as it is taken up.
    async fn opens(&self, session: &str) {
        self.runs(session).await.lines(ready_and_hello());
    }

    /// The sessions the list shows.
    async fn listed(&self) -> BTreeSet<String> {
        let page = self.chat.list(ChatListQuery::default()).await.unwrap();
        let shown = page.live.into_iter().chain(page.recent);
        shown.map(|entry| entry.chat.session).collect()
    }

    #[track_caller]
    fn assert_nothing_started(&self) {
        assert_eq!(self.claude.handed(), []);
        assert_eq!(self.codex.handed(), []);
    }
}

fn account() -> InstanceId {
    ACCOUNT.parse().unwrap()
}

fn chat(session: &str) -> ChatRef {
    ChatRef {
        instance: ACCOUNT.parse().unwrap(),
        session: session.to_owned(),
    }
}

fn begun(session: &str) -> LaunchStart {
    LaunchStart::New {
        session: session.to_owned(),
    }
}

fn taken_up(session: &str) -> LaunchStart {
    LaunchStart::Resume {
        session: session.to_owned(),
    }
}

fn forked(session: &str) -> LaunchStart {
    LaunchStart::Fork {
        session: session.to_owned(),
    }
}

/// What the daemon keeps of a conversation with `provider` as it starts.
fn saved(provider: Provider, start: LaunchStart) -> SavedConversation {
    let launch = LaunchChoice {
        provider,
        ..LaunchChoice::default()
    };
    SavedConversation::new(&RunnerConfig::new(start, launch))
}

/// Whoever starts with no tab, given `also` beside the first version's capabilities.
fn phone(also: &[Capability]) -> Viewer {
    Viewer::phone("ph1", None, [Capability::V1, also].concat())
}

fn window() -> Viewer {
    Viewer::desktop(7, None, offered(ClientKind::Gui)).unwrap()
}

fn plugin(also: &[Capability]) -> Viewer {
    let tidy = PluginActor {
        id: "p-tidy".into(),
        slug: "tidy".into(),
        name: "Tidy".into(),
    };
    let given = [&offered(ClientKind::Plugin)[..], also].concat();
    Viewer::plugin(Arc::new(tidy), given)
}

/// Whether `host` is there with nothing in it, for a tab to start in.
fn is_free(host: &Host) -> bool {
    let state = host.lock();
    state.is_live() && !state.is_daemons()
}

/// Waits until `host`'s record, written beside what changes it, names `session`.
async fn until_recorded(host: &Host, session: &str) {
    let file = host.folder.join("record.json");
    let is_named = || std::fs::read_to_string(&file).is_ok_and(|record| record.contains(session));
    let written = async {
        while !is_named() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(PATIENCE, written).await.unwrap();
}

#[tokio::test]
async fn a_conversation_a_tab_ran_with_codex_goes_on_with_codex() {
    let lab = Lab::new(Account::with(BOTH));
    // Its host names the second itself; that it ran the first, only what it kept says.
    lab.ended_tab(Codex, &[ONE, TWO]).await;
    for session in [ONE, TWO] {
        let tab = lab.tab(Codex).await;
        let asked = json!({"resume": {"session": session}});
        let started = lab.start_in(&tab, asked).await.unwrap();
        assert_eq!(started.chat, chat(session));
    }
    let expected = [ONE, TWO].map(|session| with(Codex, taken_up(session)));
    assert_eq!(lab.codex.handed(), expected);
    assert_eq!(lab.claude.handed(), []);
}

#[tokio::test]
async fn a_conversation_codex_listed_goes_on_with_codex() {
    let lab = Lab::new(Account::with(BOTH).whose_codex_listed(ONE));
    let tab = lab.tab(Codex).await;
    let asked = json!({"resume": {"session": ONE}});
    let started = lab.start_in(&tab, asked).await.unwrap();
    assert_eq!(started.chat, chat(ONE));
    assert_eq!(lab.codex.handed(), [with(Codex, taken_up(ONE))]);
    assert_eq!(lab.claude.handed(), []);
}

#[tokio::test]
async fn any_other_saved_conversation_goes_on_with_claude() {
    let lab = Lab::new(Account::with(BOTH));
    // Nothing here ever ran the second.
    lab.ended_tab(Claude, &[ONE]).await;
    for session in [ONE, TWO] {
        let tab = lab.tab(Claude).await;
        let asked = json!({"resume": {"session": session}});
        lab.start_in(&tab, asked).await.unwrap();
    }
    let expected = [ONE, TWO].map(|session| with(Claude, taken_up(session)));
    assert_eq!(lab.claude.handed(), expected);
    assert_eq!(lab.codex.handed(), []);
}

#[tokio::test]
async fn a_fork_is_with_whom_its_original_is() {
    let lab = Lab::new(Account::with(BOTH).whose_codex_listed(ONE));
    for (provider, session) in [(Codex, ONE), (Claude, TWO)] {
        let tab = lab.tab(provider).await;
        let asked = json!({"resume": {"session": session, "isFork": true}});
        lab.start_in(&tab, asked).await.unwrap();
    }
    assert_eq!(lab.codex.handed(), [with(Codex, forked(ONE))]);
    assert_eq!(lab.claude.handed(), [with(Claude, forked(TWO))]);
}

#[tokio::test]
async fn a_saved_conversation_never_starts_with_the_other_provider() {
    let lab = Lab::new(Account::with(BOTH).whose_codex_listed(ONE));
    let tabs = [lab.tab(Claude).await, lab.tab(Codex).await];
    for (session, other) in [(ONE, "claude"), (TWO, "codex")] {
        for tab in &tabs {
            for is_fork in [false, true] {
                let resume = json!({"session": session, "isFork": is_fork});
                let asked = json!({"provider": other, "resume": resume});
                let refused = lab.start_in(tab, asked).await.unwrap_err();
                assert_eq!(refused.code, ErrorCode::InvalidRequest, "{refused:?}");
                assert_eq!(refused.param("reason"), Some("other_provider"));
            }
        }
    }
    lab.assert_nothing_started();
    assert!(tabs.iter().all(|tab| is_free(tab)));
}

#[tokio::test]
async fn a_tab_that_names_nobody_is_with_whom_its_host_was_made_for() {
    let lab = Lab::new(Account::with(BOTH));
    let codexs = lab.tab(Codex).await;
    let codexs = lab.start_in(&codexs, json!({})).await.unwrap().chat;
    let claudes = lab.tab(Claude).await;
    let claudes = lab.start_in(&claudes, json!({})).await.unwrap().chat;
    assert_eq!(lab.codex.handed(), [with(Codex, begun(&codexs.session))]);
    assert_eq!(lab.claude.handed(), [with(Claude, begun(&claudes.session))]);
}

#[tokio::test]
async fn a_tab_is_refused_whom_its_host_was_not_made_for() {
    let lab = Lab::new(Account::with(BOTH).whose_codex_listed(ONE));
    for (made_for, asked) in [
        (Claude, json!({"provider": "codex"})),
        (Codex, json!({"provider": "claude"})),
        (Claude, json!({"resume": {"session": ONE}})),
        (Codex, json!({"resume": {"session": TWO}})),
        (
            Claude,
            json!({"provider": "codex", "resume": {"session": ONE}}),
        ),
    ] {
        let tab = lab.tab(made_for).await;
        let refused = lab.start_in(&tab, asked).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::Conflict, "{refused:?}");
        // Not for a conversation that runs in it already.
        let why = format!("made for a conversation with {}", made_for.name());
        assert!(refused.message.contains(&why), "{refused:?}");
        assert!(is_free(&tab));
    }
    lab.assert_nothing_started();
}

#[tokio::test]
async fn with_no_tab_it_is_claude_where_the_account_has_it_and_else_codex() {
    for (has, expected) in [(BOTH, Claude), (CLAUDE_ALONE, Claude), (CODEX_ALONE, Codex)] {
        let lab = Lab::new(Account::with(has));
        let started = lab.start(&phone(&[]), json!({})).await.unwrap();
        let (own, other) = match expected {
            Claude => (&lab.claude, &lab.codex),
            Codex => (&lab.codex, &lab.claude),
        };
        let handed = with(expected, begun(&started.chat.session));
        assert_eq!(own.handed(), [handed], "{has:?}");
        assert_eq!(other.handed(), [], "{has:?}");

        // The host made for it keeps whom it is with.
        let hosts = lab.restarted().hosts().await;
        let kept: Vec<Provider> = hosts.iter().map(|host| host.provider).collect();
        assert_eq!(kept, [expected], "{has:?}");
    }
}

#[tokio::test]
async fn who_names_codex_gets_codex_in_a_tab_and_with_none() {
    let lab = Lab::new(Account::with(BOTH));
    let asked = json!({"provider": "codex"});
    let tab = lab.tab(Codex).await;
    let in_a_tab = lab.start_in(&tab, asked.clone()).await.unwrap();
    let viewer = phone(&[Capability::Codex]);
    let with_none = lab.start(&viewer, asked).await.unwrap();
    let expected = [in_a_tab, with_none].map(|started| with(Codex, begun(&started.chat.session)));
    assert_eq!(lab.codex.handed(), expected);
    assert_eq!(lab.claude.handed(), []);
}

#[tokio::test]
async fn whom_the_account_does_not_have_is_refused_by_name_and_leaves_no_host() {
    for (has, asked, missing) in [
        (CLAUDE_ALONE, "codex", "Codex"),
        (CODEX_ALONE, "claude", "Claude"),
    ] {
        let lab = Lab::new(Account::with(has));
        let mut told = lab.events.subscribe();
        let viewer = phone(&[Capability::Codex]);
        let asked = json!({"provider": asked});
        let refused = lab.start(&viewer, asked).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::ProviderMissing, "{refused:?}");
        assert_eq!(refused.param("provider"), Some(missing));
        assert!(lab.hosts().await.is_empty());
        assert!(told.try_recv().is_err(), "nor was one made");
        lab.assert_nothing_started();
    }
}

#[tokio::test]
async fn a_tab_of_codexs_keeps_its_host_where_the_account_has_codex_no_more() {
    let lab = Lab::new(Account::with(CLAUDE_ALONE).whose_codex_listed(ONE));
    let tab = lab.tab(Codex).await;
    for asked in [json!({}), json!({"resume": {"session": ONE}})] {
        let refused = lab.start_in(&tab, asked).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::ProviderMissing, "{refused:?}");
        assert_eq!(refused.param("provider"), Some("Codex"));
        assert!(is_free(&tab));
    }
    lab.assert_nothing_started();
}

#[tokio::test]
async fn a_plugin_opens_conversations_with_claude_alone() {
    let names_codex = json!({"provider": "codex"});
    for (has, viewer, asked) in [
        (BOTH, plugin(&[]), names_codex.clone()),
        // Whatever its connection was given.
        (BOTH, plugin(&[Capability::Codex]), names_codex),
        (CODEX_ALONE, plugin(&[]), json!({})),
    ] {
        let lab = Lab::new(Account::with(has));
        let refused = lab.start(&viewer, asked).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidRequest, "{refused:?}");
        assert_eq!(refused.param("reason"), Some("unsupported"), "{refused:?}");
        assert!(lab.hosts().await.is_empty());
        lab.assert_nothing_started();
    }
    for has in [BOTH, CLAUDE_ALONE] {
        let lab = Lab::new(Account::with(has));
        let started = lab.start(&plugin(&[]), json!({})).await.unwrap();
        let handed = with(Claude, begun(&started.chat.session));
        assert_eq!(lab.claude.handed(), [handed], "{has:?}");
        assert_eq!(lab.codex.handed(), [], "{has:?}");
    }
}

#[tokio::test]
async fn each_conversation_is_started_by_its_own_providers_starter_alone() {
    let lab = Lab::new(Account::with(BOTH));
    let viewer = phone(&[Capability::Codex]);
    let codexs = lab.start(&viewer, json!({"provider": "codex"})).await;
    let codexs = codexs.unwrap().chat;
    assert_eq!(lab.claude.handed(), []);
    let claudes = lab.start(&viewer, json!({"provider": "claude"})).await;
    let claudes = claudes.unwrap().chat;
    assert_eq!(lab.codex.handed(), [with(Codex, begun(&codexs.session))]);
    assert_eq!(lab.claude.handed(), [with(Claude, begun(&claudes.session))]);
    for (own, other, chat) in [
        (&lab.codex, &lab.claude, &codexs),
        (&lab.claude, &lab.codex, &claudes),
    ] {
        assert!(own.runners.find(chat).is_some());
        assert!(other.runners.find(chat).is_none());
    }
}

#[tokio::test]
async fn after_a_restart_a_conversation_with_codex_goes_on_with_codex() {
    // A daemon that ended at once may have kept its host's record alone.
    for is_kept in [true, false] {
        let lab = Lab::new(Account::with(BOTH));
        let tab = lab.tab(Codex).await;
        let stand_in = lab.start_in(&tab, json!({})).await.unwrap().chat.session;
        // Codex named it, and something was said in it.
        tab.rename_chat(chat(ONE));
        if is_kept {
            let kept = SavedConversation {
                chats: vec![ONE.to_owned()],
                resume: Some(ONE.to_owned()),
                ..saved(Codex, begun(&stand_in))
            };
            persist::save(&tab.folder, &kept).unwrap();
        }
        until_recorded(&tab, ONE).await;

        let lab = lab.restarted();
        let tab = lab.tab(Codex).await;
        let asked = json!({"resume": {"session": ONE}});
        let started = lab.start_in(&tab, asked).await.unwrap();
        assert_eq!(started.chat, chat(ONE));
        assert_eq!(lab.codex.handed(), [with(Codex, taken_up(ONE))]);
        assert_eq!(lab.claude.handed(), [], "{is_kept}");
    }
}

#[tokio::test]
async fn after_a_restart_one_nothing_was_said_in_begins_with_codex_again() {
    let lab = Lab::new(Account::with(BOTH));
    let tab = lab.tab(Codex).await;
    let stand_in = lab.start_in(&tab, json!({})).await.unwrap().chat.session;
    let kept = SavedConversation {
        is_blank: true,
        ..saved(Codex, begun(&stand_in))
    };
    persist::save(&tab.folder, &kept).unwrap();
    until_recorded(&tab, &stand_in).await;

    let lab = lab.restarted();
    let tab = lab.tab(Codex).await;
    let asked = json!({"resume": {"session": stand_in}});
    let again = lab.start_in(&tab, asked).await.unwrap().chat;
    assert_eq!(lab.codex.handed(), [with(Codex, begun(&stand_in))]);
    assert_eq!(lab.claude.handed(), []);
    assert!(lab.live(&again).is_stand_in(&again), "still not named");
}

#[tokio::test]
async fn claude_desktop_is_asked_about_claudes_conversations_and_never_about_codexs() {
    let lab = Lab::new(Account {
        has_it_open: true,
        ..Account::with(BOTH).whose_codex_listed(ONE)
    });
    let tab = lab.tab(Codex).await;
    let asked = json!({"resume": {"session": ONE}});
    lab.start_in(&tab, asked).await.unwrap();
    assert_eq!(*lab.account.asked.lock().unwrap(), []);

    let tab = lab.tab(Claude).await;
    let asked = json!({"resume": {"session": TWO}});
    let refused = lab.start_in(&tab, asked).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ConversationInUse, "{refused:?}");
    assert_eq!(refused.param("place"), Some("openInDesktop"));
    let about_claudes = [Asked::Running, Asked::Open(TWO.to_owned())];
    assert_eq!(*lab.account.asked.lock().unwrap(), about_claudes);
}

/// The daemon reads Claude's record by itself, and Codex's not at all: its relay does.
#[tokio::test]
async fn an_old_image_is_looked_for_where_the_conversation_keeps_its_past() {
    let lab = Lab::new(Account::with(BOTH));
    let query = |chat: &ChatRef| ChatImageQuery {
        chat: chat.clone(),
        image: "img-1".to_owned(),
        offset: 0,
    };
    let tab = lab.tab(Claude).await;
    let claudes = lab.start_in(&tab, json!({})).await.unwrap().chat;
    let refused = lab.chat.image(query(&claudes)).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotFound);
    let program = lab.claude.runners.find(&claudes).unwrap();
    assert_eq!(program.sent("read_image"), Vec::<Value>::new());

    let tab = lab.tab(Codex).await;
    let codexs = lab.start_in(&tab, json!({})).await.unwrap().chat;
    let program = lab.codex.runners.find(&codexs).unwrap();
    let data = STANDARD.encode(b"\x89PNG\r\n\x1a\nas it was shown");
    let answering = async {
        let asked = loop {
            if let Some(asked) = program.sent("read_image").pop() {
                break asked;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        };
        let request = asked["requestId"].as_str().unwrap();
        let piece = json!({"type": "history_image_chunk", "data": data});
        let end = json!({"type": "history_image_end", "chunks": 1, "mediaType": "image/png"});
        program.answer(request, piece);
        program.answer(request, end);
    };
    let reading = async { tokio::join!(lab.chat.image(query(&codexs)), answering).0 };
    let read = tokio::time::timeout(PATIENCE, reading).await.unwrap();
    let expected = ChatImageChunk {
        media_type: ImageType::Png,
        data: data.clone(),
        next: None,
    };
    assert_eq!(read.unwrap(), expected);
}

/// Of one with Claude its bridge is asked, whose folder has their records.
#[tokio::test]
async fn a_tab_with_codex_lists_those_that_codex_listed_but_none_of_the_crews() {
    let account = Account::with(BOTH);
    let lab = Lab::new(account.whose_codex_listed(ONE).whose_codex_listed(TWO));
    let tab = lab.tab(Codex).await;
    let started = lab.start_in(&tab, json!({})).await.unwrap();
    let sessions = || async {
        let asked = json!({"chat": started.chat, "question": {"type": "list_sessions"}});
        let asked = serde_json::from_value(asked).unwrap();
        let answer = lab.chat.ask(&window(), asked).await.unwrap();
        let [list] = answer.replies.as_slice() else {
            panic!("not one list: {:?}", answer.replies);
        };
        let sessions = list["sessions"].as_array().unwrap().iter();
        let sessions = sessions.map(|one| (one["id"].clone(), one["provider"].clone()));
        sessions.collect::<Vec<_>>()
    };
    let listed = |session: &str| (json!(session), json!("codex"));
    assert_eq!(sessions().await, [listed(ONE), listed(TWO)]);
    lab.chat.hidden.add_member(ONE);
    assert_eq!(sessions().await, [listed(TWO)]);
}

/// What a window hears of the worktrees that the bridge of a conversation with `provider` lists.
async fn worktrees_told(lab: &Lab, provider: Provider, rows: Value) -> Vec<Value> {
    let side = match provider {
        Claude => &lab.claude,
        Codex => &lab.codex,
    };
    let tab = lab.tab(provider).await;
    let asking = lab.start_in(&tab, json!({})).await.unwrap().chat;
    let program = side.runners.find(&asking).unwrap();
    let answering = async {
        let asked = loop {
            if let Some(asked) = program.sent("list_worktrees").pop() {
                break asked;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        };
        let list = json!({"type": "worktree_list", "worktrees": rows});
        program.answer(asked["requestId"].as_str().unwrap(), list);
    };
    let question = json!({"type": "list_worktrees", "detail": false});
    let question = serde_json::from_value(json!({"chat": asking, "question": question}));
    let viewer = window();
    let asked = lab.chat.ask(&viewer, question.unwrap());
    let reading = async { tokio::join!(asked, answering).0 };
    let answer = tokio::time::timeout(PATIENCE, reading).await.unwrap();
    let replies = answer.unwrap().replies;
    let [list] = replies.as_slice() else {
        panic!("not one list: {replies:?}");
    };
    list["worktrees"].as_array().unwrap().clone()
}

/// Their bridges know of Claude's alone.
#[tokio::test]
async fn a_list_of_worktrees_names_the_last_conversation_in_each_whoever_asks() {
    let lab = Lab::new(Account::with(BOTH).whose_codex_listed(ONE));
    for provider in [Claude, Codex] {
        let rows = json!([
            {"path": FOLDER, "name": "one"},
            {"path": "/work/other", "name": "other", "session": TWO, "lastActiveAt": 7},
        ]);
        let told = worktrees_told(&lab, provider, rows).await;
        let named = |row: usize| (told[row]["session"].clone(), told[row].get("provider"));
        assert_eq!(
            named(0),
            (json!(ONE), Some(&json!("codex"))),
            "{provider:?}"
        );
        assert_eq!(named(1), (json!(TWO), None), "{provider:?}");
    }
}

#[tokio::test]
async fn a_worktree_codex_keeps_for_itself_is_listed_where_the_account_has_codex() {
    let rows = json!([
        {"path": "/work/ours", "name": "ours"},
        {"path": "/home/me/.codex/worktrees/8f5e/app", "name": "8f5e", "keeper": "codex"},
    ]);
    let lab = Lab::new(Account::with(BOTH));
    let told = worktrees_told(&lab, Claude, rows.clone()).await;
    let keepers: Vec<_> = told.iter().map(|row| row.get("keeper")).collect();
    assert_eq!(keepers, [None, Some(&json!("codex"))]);

    let lab = Lab::new(Account::with(CLAUDE_ALONE));
    let told = worktrees_told(&lab, Claude, rows).await;
    let names: Vec<_> = told.iter().map(|row| &row["name"]).collect();
    assert_eq!(names, ["ours"]);
}

#[tokio::test]
async fn a_new_conversation_with_codex_goes_by_a_stand_in_no_list_shows() {
    let lab = Lab::new(Account::with(BOTH).whose_codex_listed(ONE));
    let mut told = lab.chat.subscribe();
    let tab = lab.tab(Codex).await;
    let codexs = lab.start_in(&tab, json!({})).await.unwrap().chat;
    assert!(lab.live(&codexs).is_stand_in(&codexs));
    assert_eq!(lab.listed().await, BTreeSet::new());

    let tab = lab.tab(Claude).await;
    let claudes = lab.start_in(&tab, json!({})).await.unwrap().chat;
    assert!(!lab.live(&claudes).is_stand_in(&claudes));
    let listed = BTreeSet::from([claudes.session.clone()]);
    assert_eq!(lab.listed().await, listed);
    let first = tokio::time::timeout(PATIENCE, told.recv()).await.unwrap();
    assert!(
        matches!(&first, Ok(ChatChange::Listed(entry)) if entry.chat == claudes),
        "nobody is told of the one before it: {first:?}"
    );

    // One taken up has its name.
    let tab = lab.tab(Codex).await;
    let asked = json!({"resume": {"session": ONE}});
    let named = lab.start_in(&tab, asked).await.unwrap().chat;
    assert!(!lab.live(&named).is_stand_in(&named));
    let listed = BTreeSet::from([claudes.session, named.session]);
    assert_eq!(lab.listed().await, listed);
}

/// The next change the lists are told of: the session, and whether it is one they show.
async fn next_told(told: &mut broadcast::Receiver<ChatChange>) -> (String, bool) {
    let change = tokio::time::timeout(PATIENCE, told.recv()).await.unwrap();
    match change.unwrap() {
        ChatChange::Listed(entry) => (entry.chat.session, true),
        ChatChange::Gone(chat) => (chat.session, false),
    }
}

#[tokio::test]
async fn one_codex_names_again_is_one_conversation_still() {
    let lab = Lab::new(Account::with(BOTH));
    let mut told = lab.chat.subscribe();
    let tab = lab.tab(Codex).await;
    let stand_in = lab.start_in(&tab, json!({})).await.unwrap().chat;
    let live = lab.live(&stand_in);
    let program = lab.codex.runners.find(&stand_in).unwrap();
    let open = OpenChat {
        chat: stand_in.clone(),
        epoch: None,
        after: None,
    };
    let mut watch = lab.chat.open(window(), open).await.unwrap();

    // Nobody is told that the stand-in is gone: no list ever showed it.
    program.named(ONE);
    assert_eq!(next_told(&mut told).await, (ONE.to_owned(), true));
    // Its server lost it before anything was said in it, and made another.
    program.named(TWO);
    assert_eq!(next_told(&mut told).await, (ONE.to_owned(), false));
    assert_eq!(next_told(&mut told).await, (TWO.to_owned(), true));
    assert_eq!(lab.listed().await, BTreeSet::from([TWO.to_owned()]));

    // Whoever has it open goes along, and it is found by each id it had.
    let mut followed = Vec::new();
    while followed.len() < 2 {
        let push = tokio::time::timeout(PATIENCE, watch.next()).await.unwrap();
        if let ChatPush::Followed { chat } = push.unwrap() {
            followed.push(chat.session);
        }
    }
    assert_eq!(followed, [ONE, TWO]);
    for known in [&stand_in, &chat(ONE), &chat(TWO)] {
        assert!(Arc::ptr_eq(&lab.live(known), &live), "{known:?}");
    }
    let open = OpenChat {
        chat: chat(TWO),
        epoch: None,
        after: None,
    };
    let watch = lab.chat.open(window(), open).await.unwrap();
    assert!(matches!(&watch.opened, ChatOpened::Snapshot(shown) if shown.chat == chat(TWO)));

    // Once it ends, nobody is told again of the id it gave up.
    live.runner.close().await;
    let mut gone = BTreeSet::new();
    while gone.len() < 2 {
        let (session, is_listed) = next_told(&mut told).await;
        if !is_listed {
            gone.insert(session);
        }
    }
    assert_eq!(gone, BTreeSet::from([stand_in.session, TWO.to_owned()]));
    assert!(told.try_recv().is_err());
}

/// The person may have named it, or pinned it, before Codex did.
#[tokio::test]
async fn what_the_person_gave_one_goes_along_each_time_codex_names_it() {
    let lab = Lab::new(Account::with(BOTH));
    let mut told = lab.chat.subscribe();
    let tab = lab.tab(Codex).await;
    let stand_in = lab.start_in(&tab, json!({})).await.unwrap().chat.session;
    let now = |session: &str| lab.chat.id_now(account(), session.to_owned());
    assert_eq!(now(&stand_in), stand_in);
    let program = lab.codex.runners.find(&chat(&stand_in)).unwrap();
    program.named(ONE);
    // The lists hear of it once what it has is there under the new id.
    assert_eq!(next_told(&mut told).await, (ONE.to_owned(), true));
    let carried = || lab.account.carried.lock().unwrap().clone();
    let first = [stand_in.as_str(), ONE];
    assert_eq!(carried(), [first]);
    assert_eq!(now(&stand_in), ONE);

    program.named(TWO);
    while next_told(&mut told).await != (TWO.to_owned(), true) {}
    assert_eq!(carried(), [first, [ONE, TWO]]);
    for known in [stand_in.as_str(), ONE, TWO] {
        assert_eq!(now(known), TWO);
    }
    assert_eq!(now(THREE), THREE, "nobody knows this one");
}

#[tokio::test]
async fn what_the_person_gave_claudes_stays_with_the_one_a_clear_ends() {
    let lab = Lab::new(Account::with(BOTH));
    let mut told = lab.chat.subscribe();
    let tab = lab.tab(Claude).await;
    let asked = json!({"resume": {"session": ONE, "isFork": true}});
    let stand_in = lab.start_in(&tab, asked).await.unwrap().chat.session;
    let program = lab.claude.runners.find(&chat(&stand_in)).unwrap();
    let event = |event: Value| json!({"type": "event", "event": event});
    let begins = |session| event(json!({"kind": "turn_start", "turn": "t1", "session": session}));
    program.lines(ready_and_hello());
    program.line(begins(TWO));
    assert_eq!(next_told(&mut told).await, (TWO.to_owned(), true));
    let cleared = json!({"kind": "command_output", "name": "clear", "args": "", "text": ""});
    program.lines([event(cleared), begins(THREE)]);
    while next_told(&mut told).await != (THREE.to_owned(), true) {}

    // Only the copy got its id late.
    let carried = lab.account.carried.lock().unwrap().clone();
    assert_eq!(carried, [[stand_in.as_str(), TWO]]);
    assert_eq!(lab.chat.id_now(account(), TWO.to_owned()), TWO);
}

/// Its id may be there before the daemon first looks at it.
#[tokio::test]
async fn one_codex_named_before_anybody_listened_is_found_by_its_id() {
    let lab = Lab::new(Account::with(BOTH));
    let mut told = lab.chat.subscribe();
    let tab = lab.tab(Codex).await;
    let stand_in = lab.start_in(&tab, json!({})).await.unwrap().chat;
    let program = lab.codex.runners.find(&stand_in).unwrap();
    program.named(ONE);
    assert_eq!(next_told(&mut told).await, (ONE.to_owned(), true));
    assert!(Arc::ptr_eq(&lab.live(&chat(ONE)), &lab.live(&stand_in)));
    assert_eq!(lab.listed().await, BTreeSet::from([ONE.to_owned()]));
}

#[tokio::test]
async fn a_fork_claude_named_before_anybody_listened_is_found_by_its_id() {
    let lab = Lab::new(Account::with(BOTH));
    let mut told = lab.chat.subscribe();
    let tab = lab.tab(Claude).await;
    let asked = json!({"resume": {"session": ONE, "isFork": true}});
    let stand_in = lab.start_in(&tab, asked).await.unwrap().chat;
    let program = lab.claude.runners.find(&stand_in).unwrap();
    program.lines(ready_and_hello());
    let turn = json!({"kind": "turn_start", "turn": "t1", "session": TWO});
    program.line(json!({"type": "event", "event": turn}));
    assert_eq!(next_told(&mut told).await, (TWO.to_owned(), true));
    assert!(Arc::ptr_eq(&lab.live(&chat(TWO)), &lab.live(&stand_in)));
    assert_eq!(lab.listed().await, BTreeSet::from([TWO.to_owned()]));
}

#[tokio::test]
async fn one_named_twice_at_once_is_listed_under_its_last_id_alone() {
    let lab = Lab::new(Account::with(BOTH));
    let mut told = lab.chat.subscribe();
    let tab = lab.tab(Codex).await;
    let stand_in = lab.start_in(&tab, json!({})).await.unwrap().chat;
    let program = lab.codex.runners.find(&stand_in).unwrap();
    // Nobody ever hears of the first.
    program.named(ONE);
    program.named(TWO);
    assert_eq!(next_told(&mut told).await, (TWO.to_owned(), true));
    tokio::task::yield_now().await;
    assert!(told.try_recv().is_err(), "nothing else is told");
    assert_eq!(lab.listed().await, BTreeSet::from([TWO.to_owned()]));
}

/// What the monitor hears first, where the conversation stands or what became of it, is chance.
#[tokio::test]
async fn whichever_is_heard_first_only_the_last_id_is_listed() {
    for _ in 0..20 {
        let lab = Lab::new(Account::with(BOTH));
        let mut told = lab.chat.subscribe();
        let tab = lab.tab(Codex).await;
        let stand_in = lab.start_in(&tab, json!({})).await.unwrap().chat;
        let program = lab.codex.runners.find(&stand_in).unwrap();
        program.named(ONE);
        assert_eq!(next_told(&mut told).await, (ONE.to_owned(), true));
        program.named(TWO);
        program.named(THREE);
        assert_eq!(next_told(&mut told).await, (ONE.to_owned(), false));
        // Both were heard of once the second is known too.
        let is_known = async {
            while lab.chat.live(&chat(TWO)).is_err() {
                tokio::task::yield_now().await;
            }
        };
        tokio::time::timeout(PATIENCE, is_known).await.unwrap();
        assert_eq!(lab.listed().await, BTreeSet::from([THREE.to_owned()]));
        while let Ok(change) = told.try_recv() {
            assert!(matches!(change, ChatChange::Listed(entry) if entry.chat == chat(THREE)));
        }
    }
}

#[tokio::test]
async fn a_change_held_back_never_brings_back_an_id_that_was_given_up() {
    let lab = Lab::new(Account::with(BOTH));
    let tab = lab.tab(Codex).await;
    let stand_in = lab.start_in(&tab, json!({})).await.unwrap().chat;
    let program = lab.codex.runners.find(&stand_in).unwrap();
    let mut told = lab.chat.subscribe();
    program.named(ONE);
    let change = tokio::time::timeout(PATIENCE, told.recv()).await.unwrap();
    let held_back = change.unwrap();
    program.named(TWO);
    while next_told(&mut told).await != (TWO.to_owned(), true) {}

    lab.chat.tell(held_back);
    assert!(told.try_recv().is_err());
}

#[tokio::test]
async fn a_phone_goes_on_with_codex_where_nothing_was_kept() {
    let lab = Lab::new(Account::with(BOTH));
    let mut told = lab.chat.subscribe();
    let tab = lab.tab(Codex).await;
    let stand_in = lab.start_in(&tab, json!({})).await.unwrap().chat;
    let program = lab.codex.runners.find(&stand_in).unwrap();
    program.named(ONE);
    program.ended();
    // The phone has it from its list.
    assert_eq!(next_told(&mut told).await, (ONE.to_owned(), true));

    let take_up = PhoneTakeUp {
        chat: chat(ONE),
        key: "k9".to_owned(),
        text: "Go on".to_owned(),
        images: Vec::new(),
    };
    let default = Box::new(|_| PermissionModeId::Default);
    let viewer = phone(&[Capability::Codex]);
    let went_on = lab.chat.take_up_for_phone(&viewer, take_up, default);
    let (went_on, ()) = tokio::join!(went_on, lab.opens(ONE));
    let TakenUp::Started { chat: now, .. } = went_on.unwrap() else {
        panic!("it had ended");
    };
    assert_eq!(now, chat(ONE));
    assert_eq!(program.sent("gave_way").len(), 1, "what it ran goes on");
    let expected = [begun(&stand_in.session), taken_up(ONE)].map(|start| with(Codex, start));
    assert_eq!(lab.codex.handed(), expected);
    assert_eq!(lab.claude.handed(), []);
}

/// One with Codex may have left something running, which goes on for whoever takes it up.
#[tokio::test]
async fn one_that_ended_gives_way_to_the_start_that_takes_it_up() {
    let lab = Lab::new(Account::with(BOTH).whose_codex_listed(ONE));
    let asked = json!({"resume": {"session": ONE}});
    let tab = lab.tab(Codex).await;
    lab.start_in(&tab, asked.clone()).await.unwrap();
    let ended = lab.codex.runners.conversation(&tab.id).unwrap();
    ended.ended();
    let tab = lab.tab(Codex).await;
    lab.start_in(&tab, asked).await.unwrap();
    assert_eq!(ended.sent("gave_way").len(), 1);
    lab.live(&chat(ONE)).runner.close().await;
    let next = lab.codex.runners.conversation(&tab.id).unwrap();
    assert!(next.sent("gave_way").is_empty(), "closed for good");
}

#[tokio::test]
async fn a_tab_names_the_mode_a_phones_new_conversation_with_the_same_provider_starts_in() {
    let lab = Lab::new(Account::with(BOTH));
    for (provider, mode) in [
        (Claude, PermissionModeId::Plan),
        (Codex, PermissionModeId::Bypass),
    ] {
        let tab = lab.tab(provider).await;
        let mut kept = saved(provider, begun(ONE));
        kept.launch.mode = Some(mode);
        persist::save(&tab.folder, &kept).unwrap();
        until_recorded(&tab, "t1").await;
    }
    let lab = lab.restarted();
    lab.chat.recall_desktop_modes().await;
    let known = lab.chat.known.of(chat(ONE).instance);
    assert_eq!(known.desktop_mode, Some(PermissionModeId::Plan));
    assert_eq!(known.codex_mode, Some(PermissionModeId::Bypass));
}

/// What is waited for before it is open keeps no start waiting.
#[tokio::test]
async fn while_codex_is_not_installed_a_conversation_begins_and_ends_with_that() {
    let lab = Lab::new(Account::with(CODEX_ALONE));
    let opener = Arc::new(DaemonOpener {
        daemon: Weak::new(),
    });
    let codex = CodexStarter::new(opener, Arc::new(NoCodex::default()), Arc::new(NoServers));
    let claude = Arc::new(lab.claude.clone());
    lab.chat
        .use_starter(Arc::new(ByProvider::new(claude, Arc::new(codex))));
    let tab = lab.tab(Codex).await;
    for started in [
        lab.start(&phone(&[]), json!({})).await.unwrap(),
        lab.start_in(&tab, json!({})).await.unwrap(),
    ] {
        let mut status = lab.live(&started.chat).runner.status();
        let is_over = status.wait_for(|now| now.ended.is_some());
        let now = tokio::time::timeout(PATIENCE, is_over).await.unwrap();
        let now = now.unwrap().clone();
        assert_eq!(now.ended, Some(ChatEndReason::Failed));
        assert_eq!(now.refused, Some(ErrorCode::CodexNotInstalled));
    }
    assert_eq!(lab.claude.handed(), []);
}
