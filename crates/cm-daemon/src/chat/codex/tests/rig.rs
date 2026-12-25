//! A conversation with Codex as the service has one: a real host, the daemon's own runner and
//! engine, and relays the test plays. Time passes by itself whenever nothing else does.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use cm_chat::conversation::{CommandOutcome, PersonMessages, ViewerCommand, ViewerDesktopCommand};
use cm_model::{InstanceId, Provider};
use cm_proto::chat::desktop::{ChatDesktopCommand, DesktopAction};
use cm_proto::chat::{
    Capability, CardAnswer, CardState, ChatAction, ChatCommand, ChatItem, ChatOpened, ChatSnapshot,
    ItemBody, OpenChat, PermissionDecision, PermissionModeId, SendWhen, ViewerKind, ViewerRef,
};
use cm_proto::{ApiError, ChatHostRole, CodexModels, CodexStatus, Notice, NoticeCode};
use serde_json::{Map, Value};
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;

use super::super::{CodexStarter, opened, program};
use crate::chat::handle::{RoleOpener, RoleSpec};
use crate::chat::persist::{self, SavedConversation};
use crate::chat::runners::{
    DeliveredImage, LaunchChoice, LaunchStart, Opened, OwnServer, OwnedLaunch, Runner,
    RunnerConfig, RunnerStatus, Starter,
};
use crate::chat_host::fixture::{self, HostFixture};
use crate::chat_host::{Host, Owned};
use crate::codex::CodexAccounts;
use crate::mcp::codex::{ConversationServers, ConversationToken, Conversations, Given, Opening};
use crate::mcp::session::NoTools;
use crate::runtime::SessionInput;

/// The name the daemon gives a new conversation until the server names it.
pub(super) const STAND_IN: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
/// Longer than anything a test waits for.
const PATIENCE: Duration = Duration::from_secs(120);
const LOOK_EVERY: Duration = Duration::from_millis(20);
/// No relay is there for so long without a word.
const FAR_TOO_LONG: Duration = Duration::from_secs(3600);

pub(super) struct Rig {
    fixture: HostFixture,
    pub(super) accounts: Arc<Accounts>,
    pub(super) servers: Arc<Servers>,
    pub(super) opener: Arc<Opener>,
    relays: mpsc::UnboundedReceiver<FakeRelay>,
}

impl Rig {
    pub(super) fn new() -> Self {
        let mut fixture = fixture::empty();
        let host = Arc::get_mut(&mut fixture.host).expect("nobody else has the host yet");
        host.provider = Provider::Codex;
        std::fs::create_dir_all(&host.folder).unwrap();
        let (opened, relays) = mpsc::unbounded_channel();
        Self {
            fixture,
            accounts: Arc::default(),
            servers: Arc::default(),
            opener: Arc::new(Opener {
                opened,
                refusals: Mutex::default(),
            }),
            relays,
        }
    }

    /// With a conversation in `folder`, as this computer names it.
    pub(super) fn in_folder(folder: &str) -> Self {
        let mut rig = Self::new();
        let host = Arc::get_mut(&mut rig.fixture.host).expect("nobody else has the host yet");
        folder.clone_into(&mut host.cwd);
        rig
    }

    pub(super) fn host(&self) -> &Arc<Host> {
        &self.fixture.host
    }

    pub(super) fn start(&self, config: RunnerConfig) -> Talk {
        let opener: Arc<dyn RoleOpener> = Arc::clone(&self.opener) as _;
        let accounts: Arc<dyn CodexAccounts> = Arc::clone(&self.accounts) as _;
        let servers: Arc<dyn ConversationServers> = Arc::clone(&self.servers) as _;
        let starter = CodexStarter::new(opener, accounts, servers);
        let runner = starter.start(Arc::clone(self.host()), config).unwrap();
        Talk { runner }
    }

    /// The next relay a runner opens.
    pub(super) async fn relay(&mut self) -> FakeRelay {
        self.next_relay().await.expect("no relay was opened")
    }

    /// The same; none when no runner opens one for a long while.
    pub(super) async fn next_relay(&mut self) -> Option<FakeRelay> {
        timeout(PATIENCE, self.relays.recv()).await.ok()?
    }

    /// What `conversation.json` says once `is_so` holds of it.
    pub(super) async fn saved(
        &self,
        is_so: impl Fn(&SavedConversation) -> bool,
    ) -> SavedConversation {
        let seen = async {
            loop {
                if let Some(saved) = persist::load(&self.host().folder).filter(&is_so) {
                    return saved;
                }
                sleep(LOOK_EVERY).await;
            }
        };
        timeout(PATIENCE, seen).await.expect("it was never kept so")
    }
}

/// One in the mode and with the variable the samples were recorded with.
pub(super) fn config(start: LaunchStart) -> RunnerConfig {
    let launch = LaunchChoice {
        provider: Provider::Codex,
        mode: Some(PermissionModeId::AcceptEdits),
        ..LaunchChoice::default()
    };
    let mut config = RunnerConfig::new(start, launch);
    config.owned = Some(OwnedLaunch {
        server: OwnServer::Member("builtin:task/1/2".to_owned()),
        instructions: String::new(),
        env: vec![("CM_TOOLS".to_owned(), "on".to_owned())],
        person: PersonMessages::AfterTurn,
        ready_within: Duration::ZERO,
        fallback_mode: None,
    });
    config
}

pub(super) fn new() -> RunnerConfig {
    config(LaunchStart::New {
        session: STAND_IN.to_owned(),
    })
}

/// Hands every relay a runner opens to the test.
pub(super) struct Opener {
    opened: mpsc::UnboundedSender<FakeRelay>,
    /// What the next ones fail with.
    refusals: Mutex<VecDeque<ApiError>>,
}

impl Opener {
    pub(super) fn refuse_next(&self, error: ApiError) {
        self.refusals.lock().unwrap().push_back(error);
    }
}

#[async_trait]
impl RoleOpener for Opener {
    async fn open(
        &self,
        host: &Arc<Host>,
        role: ChatHostRole,
        spec: RoleSpec,
    ) -> Result<Owned, ApiError> {
        assert_eq!(role, ChatHostRole::Bridge, "it has no terminal");
        assert!(spec == program::role(), "it runs nothing but the relay");
        if let Some(error) = self.refusals.lock().unwrap().pop_front() {
            return Err(error);
        }
        let (owned, inputs) = fixture::owned_bridge(host);
        let relay = FakeRelay {
            host: Arc::clone(host),
            generation: owned.generation,
            stop: owned.stop.clone(),
            inputs,
            unread: VecDeque::new(),
        };
        let _ = self.opened.send(relay);
        Ok(owned)
    }
}

/// Every account's Codex, ready unless a test says why not.
pub(super) struct Accounts {
    times_readied: AtomicUsize,
    opens_in: Mutex<Vec<String>>,
    times_doubted: AtomicUsize,
    brought_back: Mutex<Vec<String>>,
    named: Mutex<Vec<String>>,
    unready: Mutex<Option<ApiError>>,
    version: Mutex<Option<String>>,
    is_down: AtomicBool,
    changes: broadcast::Sender<InstanceId>,
    heard: broadcast::Sender<Arc<Value>>,
}

impl Default for Accounts {
    fn default() -> Self {
        Self {
            times_readied: AtomicUsize::new(0),
            opens_in: Mutex::default(),
            times_doubted: AtomicUsize::new(0),
            brought_back: Mutex::default(),
            named: Mutex::default(),
            unready: Mutex::default(),
            version: Mutex::default(),
            is_down: AtomicBool::default(),
            changes: broadcast::channel(4).0,
            heard: broadcast::channel(4).0,
        }
    }
}

impl Accounts {
    pub(super) fn times_readied(&self) -> usize {
        self.times_readied.load(Ordering::Relaxed)
    }

    /// Where the conversations were about to open that they were to be ready for.
    pub(super) fn opens_in(&self) -> Vec<String> {
        self.opens_in.lock().unwrap().clone()
    }

    /// How often a conversation had their sign-in read again.
    pub(super) fn times_doubted(&self) -> usize {
        self.times_doubted.load(Ordering::Relaxed)
    }

    /// The conversations brought back into their lists, one after the other.
    pub(super) fn brought_back(&self) -> Vec<String> {
        self.brought_back.lock().unwrap().clone()
    }

    /// Whether they were told that `thread` is Codex's.
    pub(super) fn have_named(&self, thread: &str) -> bool {
        let named = self.named.lock().unwrap();
        named.iter().any(|named| named == thread)
    }

    pub(super) fn are_unready(&self, error: Option<ApiError>) {
        *self.unready.lock().unwrap() = error;
    }

    /// The Codex that the app put into them.
    pub(super) fn have_version(&self, version: &str) {
        *self.version.lock().unwrap() = Some(version.to_owned());
    }

    /// Somebody stopped them.
    pub(super) fn go_down(&self) {
        self.is_down.store(true, Ordering::Relaxed);
    }
}

#[async_trait]
impl CodexAccounts for Accounts {
    fn status(&self, _: InstanceId) -> Option<CodexStatus> {
        let version = self.version.lock().unwrap().clone()?;
        Some(CodexStatus {
            version: Some(version),
            ..crate::codex::unseen()
        })
    }

    fn models(&self, account: InstanceId) -> CodexModels {
        CodexModels {
            instance: account,
            models: Vec::new(),
            default_model: None,
            read_at: None,
        }
    }

    fn changes(&self) -> broadcast::Receiver<InstanceId> {
        self.changes.subscribe()
    }

    fn is_up(&self, _: InstanceId) -> bool {
        !self.is_down.load(Ordering::Relaxed)
    }

    async fn ready(&self, _: InstanceId) -> Result<(), ApiError> {
        self.times_readied.fetch_add(1, Ordering::Relaxed);
        let unready = self.unready.lock().unwrap().clone();
        unready.map_or(Ok(()), Err)
    }

    async fn ready_in(&self, account: InstanceId, folder: &str) -> Result<(), ApiError> {
        self.opens_in.lock().unwrap().push(folder.to_owned());
        self.ready(account).await
    }

    async fn call(&self, _: InstanceId, method: &str, _: Value) -> Result<Value, ApiError> {
        panic!("a conversation asks its own relay, not the account's: {method}")
    }

    fn heard(&self, _: InstanceId) -> broadcast::Receiver<Arc<Value>> {
        self.heard.subscribe()
    }

    fn doubt_sign_in(&self, _: InstanceId) {
        self.times_doubted.fetch_add(1, Ordering::Relaxed);
    }

    fn note_thread(&self, _: InstanceId, thread: &str) {
        self.named.lock().unwrap().push(thread.to_owned());
    }

    async fn bring_back(&self, _: InstanceId, thread: &str) -> Result<(), ApiError> {
        assert!(self.times_readied() > 0, "its Codex has to run for that");
        self.brought_back.lock().unwrap().push(thread.to_owned());
        Ok(())
    }
}

/// The MCP servers conversations are given: none, unless a test says which.
#[derive(Default)]
pub(super) struct Servers {
    pub(super) known: Conversations,
    asked: Mutex<Vec<Asked>>,
    settings: Mutex<Map<String, Value>>,
    is_kept: AtomicBool,
    are_late: AtomicBool,
    /// Whether the conversations that opened lack them, one after the other.
    lacking: Mutex<Vec<bool>>,
}

/// What was said of a conversation as its servers were asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Asked {
    pub(super) token: ConversationToken,
    pub(super) folder: PathBuf,
    pub(super) cwd: String,
    pub(super) thread: Option<String>,
    pub(super) is_rejoined: bool,
    pub(super) own: Option<OwnServer>,
}

impl Servers {
    /// What every conversation opened from now on is given.
    pub(super) fn give(&self, settings: &Value, is_kept: bool) {
        *self.settings.lock().unwrap() = settings.as_object().unwrap().clone();
        self.is_kept.store(is_kept, Ordering::Relaxed);
    }

    /// Whether they do not get ready in time.
    pub(super) fn are_late(&self, are_late: bool) {
        self.are_late.store(are_late, Ordering::Relaxed);
    }

    /// Each time they were asked for, in order.
    pub(super) fn asked(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().clone()
    }

    /// Whether the conversations that opened were said to lack them, one after the other.
    pub(super) fn lacking(&self) -> Vec<bool> {
        self.lacking.lock().unwrap().clone()
    }
}

#[async_trait]
impl ConversationServers for Servers {
    fn token(
        &self,
        account: InstanceId,
        session: &str,
        kept: Option<&ConversationToken>,
    ) -> ConversationToken {
        self.known.token(account, session, kept)
    }

    fn named(&self, account: InstanceId, stand_in: &str, session: &str) {
        self.known.named(account, stand_in, session);
    }

    fn opened(&self, token: &ConversationToken, lacks_tools: bool) {
        self.known.opened(token, lacks_tools);
        self.lacking.lock().unwrap().push(lacks_tools);
    }

    async fn servers(&self, opening: Opening<'_>) -> Result<Given, NoTools> {
        self.asked.lock().unwrap().push(Asked {
            token: opening.token.clone(),
            folder: opening.folder.to_owned(),
            cwd: opening.cwd.to_owned(),
            thread: opening.thread.map(str::to_owned),
            is_rejoined: opening.is_rejoined,
            own: opening.own.cloned(),
        });
        let lacks_tools = self.are_late.load(Ordering::Relaxed);
        if lacks_tools && opening.own.is_some() {
            return Err(NoTools);
        }
        let settings = self.settings.lock().unwrap().clone();
        Ok(Given {
            settings: if lacks_tools { Map::new() } else { settings },
            is_kept: self.is_kept.load(Ordering::Relaxed),
            lacks_tools,
        })
    }
}

/// How a runner lets its relay go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LetGo {
    /// Its input ended: it does what it was told last and ends by itself.
    InputEnded,
    /// It was ended, whatever had yet to reach it.
    Stopped,
}

/// The relay's program, played by the test.
pub(super) struct FakeRelay {
    host: Arc<Host>,
    generation: u64,
    stop: CancellationToken,
    inputs: mpsc::Receiver<SessionInput>,
    unread: VecDeque<String>,
}

impl FakeRelay {
    pub(super) fn host(&self) -> &Arc<Host> {
        &self.host
    }

    /// The next line it is given, or how it was let go. What still waits as it is stopped never
    /// reaches it, as with a real one.
    pub(super) async fn next(&mut self) -> Result<Value, LetGo> {
        loop {
            if let Some(line) = self.unread.pop_front() {
                return Ok(serde_json::from_str(&line).unwrap());
            }
            let given = tokio::select! {
                biased;
                () = self.stop.cancelled() => None,
                given = self.inputs.recv() => given,
                () = sleep(FAR_TOO_LONG) => panic!("it is neither told anything nor let go"),
            };
            match given {
                Some(SessionInput::Data(bytes)) => {
                    let text = std::str::from_utf8(&bytes).unwrap();
                    let lines = text.strip_suffix('\n').expect("only whole lines go");
                    self.unread.extend(lines.split('\n').map(str::to_owned));
                }
                Some(SessionInput::Eof) => return Err(LetGo::InputEnded),
                Some(_) => panic!("a relay is only ever given lines"),
                None => return Err(LetGo::Stopped),
            }
        }
    }

    /// Takes its program and `init`, which come first.
    pub(super) async fn begin(&mut self) -> Value {
        let given = self.next().await.expect("its program");
        assert!(given == program::source(), "its program comes first");
        let init = self.next().await.expect("its `init`");
        assert_eq!(init["type"], "init");
        init
    }

    pub(super) fn say(&self, lines: &[Value]) {
        let lines: Vec<String> = lines.iter().map(Value::to_string).collect();
        self.print(&lines);
    }

    pub(super) fn print(&self, lines: &[String]) {
        fixture::print_lines(&self.host, self.generation, lines);
    }

    /// Its program ended.
    pub(super) fn end(self) {
        fixture::end_bridge(&self.host, self.generation, None);
    }

    /// Its account stops, which the host is told before its program ends.
    pub(super) fn end_with_the_account(self) {
        let code = NoticeCode::InstanceStopping;
        let notice = Notice::new(code, Some(self.host.instance));
        self.host
            .notice(ChatHostRole::Bridge, self.generation, notice);
        fixture::end_bridge(&self.host, self.generation, Some(code));
    }
}

/// The service's end of the conversation, used as a window of the app does.
pub(super) struct Talk {
    pub(super) runner: Arc<dyn Runner>,
}

impl Talk {
    pub(super) fn now(&self) -> RunnerStatus {
        self.runner.status().borrow().clone()
    }

    pub(super) async fn until(&self, is_so: impl FnMut(&RunnerStatus) -> bool) -> RunnerStatus {
        let mut status = self.runner.status();
        let came = timeout(PATIENCE, status.wait_for(is_so)).await;
        match came.map(|came| came.map(|status| status.clone())) {
            Ok(Ok(status)) => status,
            _ => panic!("it never came to that: {:?}", self.now()),
        }
    }

    pub(super) async fn is_open(&self) -> RunnerStatus {
        self.until(|status| status.is_linked).await
    }

    pub(super) fn request(&self) -> OpenChat {
        OpenChat {
            chat: self.now().chat,
            epoch: None,
            after: None,
        }
    }

    pub(super) async fn watch(&self) -> Opened {
        self.runner.open(self.request()).await.unwrap()
    }

    pub(super) async fn snapshot(&self) -> ChatSnapshot {
        snapshot_of(self.watch().await)
    }

    /// The words a window shows once it is given the conversation, for which it waits no longer
    /// than `patience`.
    pub(super) fn look(&self, patience: Duration) -> JoinHandle<Vec<String>> {
        let (runner, request) = (Arc::clone(&self.runner), self.request());
        tokio::spawn(async move {
            let given = opened(&*runner, &request, patience).await;
            words(&snapshot_of(given.unwrap()))
        })
    }

    /// What `find` finds in the conversation, once it is there.
    pub(super) async fn shows<T>(&self, find: impl Fn(&ChatSnapshot) -> Option<T>) -> T {
        let seen = async {
            loop {
                if let Some(found) = find(&self.snapshot().await) {
                    return found;
                }
                sleep(LOOK_EVERY).await;
            }
        };
        match timeout(PATIENCE, seen).await {
            Ok(found) => found,
            Err(_) => panic!("it never showed that: {:#?}", words(&self.snapshot().await)),
        }
    }

    /// The conversation's words, once `line` is among them.
    pub(super) async fn has(&self, line: &str) -> Vec<String> {
        self.shows(|chat| Some(words(chat)).filter(|words| words.iter().any(|own| own == line)))
            .await
    }

    /// The conversation's words, once so many of its turns are over.
    pub(super) async fn after(&self, turns: usize) -> Vec<String> {
        let is_end = |item: &&ChatItem| matches!(item.body, ItemBody::TurnEnd { .. });
        self.shows(|chat| (chat.items.iter().filter(is_end).count() == turns).then(|| words(chat)))
            .await
    }

    pub(super) async fn act(
        &self,
        key: &str,
        action: ChatAction,
        images: Vec<DeliveredImage>,
    ) -> CommandOutcome {
        let command = ViewerCommand {
            viewer: ViewerRef {
                id: "window-1".to_owned(),
                name: None,
            },
            kind: ViewerKind::Desktop,
            is_persons: true,
            capabilities: [Capability::V1, Capability::DESKTOP].concat(),
            command: ChatCommand {
                chat: self.now().chat,
                key: key.to_owned(),
                action,
                viewer: None,
            },
            images: images.iter().map(|image| image.image.clone()).collect(),
            checked: None,
        };
        self.runner.command(command, images).await.unwrap()
    }

    /// Presses a button of the desktop's panel.
    pub(super) async fn press(&self, key: &str, action: DesktopAction) {
        let command = ViewerDesktopCommand {
            viewer: ViewerRef {
                id: "window-1".to_owned(),
                name: None,
            },
            capabilities: [Capability::V1, Capability::DESKTOP].concat(),
            command: ChatDesktopCommand {
                chat: self.now().chat,
                key: key.to_owned(),
                action,
            },
        };
        let outcome = self.runner.desktop_command(command).await.unwrap();
        assert!(outcome.is_ok(), "{outcome:?}");
    }

    pub(super) async fn say(&self, key: &str, text: &str) {
        self.say_with(key, text, Vec::new()).await;
    }

    pub(super) async fn say_with(&self, key: &str, text: &str, images: Vec<DeliveredImage>) {
        let action = ChatAction::Send {
            text: text.to_owned(),
            images: images.iter().map(|image| image.image.id.clone()).collect(),
            when: SendWhen::Queue,
        };
        let outcome = self.act(key, action, images).await;
        assert!(outcome.is_ok(), "{outcome:?}");
    }

    pub(super) async fn stop(&self, key: &str) {
        let outcome = self.act(key, ChatAction::Stop, Vec::new()).await;
        assert!(outcome.is_ok(), "{outcome:?}");
    }

    /// Answers the card that waits, once there is one.
    pub(super) async fn answer(&self, key: &str, answer: CardAnswer) {
        let pending = |item: &ChatItem| match &item.body {
            ItemBody::Card(card) => (card.state == CardState::Pending).then(|| item.id.clone()),
            _ => None,
        };
        let card = self.shows(|chat| chat.items.iter().find_map(pending)).await;
        let outcome = self
            .act(key, ChatAction::Answer { card, answer }, Vec::new())
            .await;
        assert!(outcome.is_ok(), "{outcome:?}");
    }

    pub(super) async fn decide(&self, key: &str, decision: PermissionDecision) {
        let answer = CardAnswer::Permission {
            decision,
            option: None,
            note: None,
        };
        self.answer(key, answer).await;
    }
}

fn snapshot_of(opened: Opened) -> ChatSnapshot {
    match opened.opened {
        ChatOpened::Snapshot(snapshot) => *snapshot,
        other => panic!("not a snapshot: {other:?}"),
    }
}

/// What a viewer sees, a line an item.
pub(super) fn words(chat: &ChatSnapshot) -> Vec<String> {
    let line = |item: &ChatItem| match &item.body {
        ItemBody::User { text, images, .. } if images.is_empty() => format!("person: {text}"),
        ItemBody::User { text, images, .. } => format!("person: {text} (+{})", images.len()),
        ItemBody::Assistant {
            text, is_streaming, ..
        } => {
            let more = if *is_streaming { "…" } else { "" };
            format!("codex: {text}{more}")
        }
        ItemBody::Tool(call) => format!("{}: {:?}", call.name, call.state),
        ItemBody::Card(card) => match &card.state {
            CardState::Pending => "asks".to_owned(),
            CardState::Answered {
                answer: CardAnswer::Permission { decision, .. },
                ..
            } => format!("asked: {decision:?}"),
            other => format!("card: {other:?}"),
        },
        ItemBody::TurnEnd { reason, .. } => format!("end: {reason:?}"),
        ItemBody::Notice { code, .. } => format!("notice: {code}"),
        other => format!("{other:?}"),
    };
    chat.items.iter().map(line).collect()
}
