//! A daemon whose `chat.start` runs scripted runners, with one account, a shared project folder
//! and a temporary home whose Claude Code library the tests write; and the app's side: hosts,
//! starts, watches and commands, and the bridge's lines a test plays.

use std::path::PathBuf;
use std::time::Duration;

use cm_client::{ChatWatch, ChatWatchItem, Client, ConnectOptions, watch_chat};
use cm_daemon::testing::{ScriptedConversation, ScriptedRunners, ready_and_hello, script_chats};
use cm_daemon::{Endpoints, Options, RuntimeChoice, Timing};
use cm_model::InstanceId;
use cm_proto::chat::{ChatCommandResult, ChatEvent, ChatOpened, ChatRef, ChatStarted};
use cm_proto::{
    ApiError, ChatHostEndedBy, ChatHostState, ChatRecord, ClientKind, DesktopViewer, NewChatHost,
    ViewerPlace, WatchChat, method,
};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::{RwLock, RwLockReadGuard};

use crate::common::{TestDaemon, canonical, fast_timing, project_dir, ready_instance, share};
pub use crate::lines::{event, permission, text, turn, turn_end, turn_start, user, user_ref};

pub const WAIT: Duration = Duration::from_secs(20);
/// How long an ended conversation is kept after its last viewer, here.
pub const KEPT: Duration = Duration::from_millis(400);
pub const TICK: Duration = Duration::from_millis(100);

/// Every test reads; the memory measurement writes, so that it runs alone.
static GATE: RwLock<()> = RwLock::const_new(());

pub struct Chats {
    pub daemon: TestDaemon,
    /// A command-line client.
    pub cli: Client,
    /// The app.
    pub app: Client,
    pub instance: InstanceId,
    pub project: TempDir,
    pub runners: ScriptedRunners,
    _gate: Option<RwLockReadGuard<'static, ()>>,
}

/// One conversation a test started.
pub struct Started {
    pub chat: ChatRef,
    pub host: String,
    pub script: ScriptedConversation,
}

pub async fn shared() -> RwLockReadGuard<'static, ()> {
    GATE.read().await
}

pub async fn alone() -> tokio::sync::RwLockWriteGuard<'static, ()> {
    GATE.write().await
}

/// A daemon whose home folder, and so whose Claude Code library, is in `dir`.
pub async fn launch(dir: TempDir, timing: Timing) -> TestDaemon {
    let shortcuts = crate::common::test_shortcuts(dir.path(), "/bin/zsh");
    let home = shortcuts.home.clone();
    TestDaemon::launch_with(dir, move |paths, secrets, open_app| Options {
        paths: paths.clone(),
        runtime: RuntimeChoice::Fake,
        secrets,
        home,
        timing,
        shortcuts,
        endpoints: Endpoints::unchecked(),
        open_app,
    })
    .await
}

pub fn app_options(daemon: &TestDaemon) -> ConnectOptions {
    ConnectOptions::existing(ClientKind::Gui, daemon.paths.socket())
}

impl Chats {
    pub async fn start() -> Self {
        Self::start_keeping(KEPT).await
    }

    /// [`Self::start`], an ended conversation nobody watches kept for `kept` instead of [`KEPT`].
    pub async fn start_keeping(kept: Duration) -> Self {
        let gate = shared().await;
        let daemon = launch(TempDir::new().unwrap(), fast_timing()).await;
        let mut chats = Self::on_keeping(daemon, kept).await;
        chats._gate = Some(gate);
        chats
    }

    /// On `daemon`, whose conversations from now on run on scripted runners.
    pub async fn on(daemon: TestDaemon) -> Self {
        Self::on_keeping(daemon, KEPT).await
    }

    async fn on_keeping(daemon: TestDaemon, kept: Duration) -> Self {
        let cli = daemon.client().await;
        let app = Client::connect(&app_options(&daemon)).await.unwrap();
        let instance = ready_instance(&cli, "Work").await.instance.id;
        let project = project_dir();
        share(&cli, project.path(), instance).await;
        let runners = script_chats(daemon.paths.data_dir(), kept, TICK).unwrap();
        Self {
            daemon,
            cli,
            app,
            instance,
            project,
            runners,
            _gate: None,
        }
    }

    pub async fn stop(self) {
        drop(self.cli);
        drop(self.app);
        self.daemon.stop().await;
    }

    /// The daemon stops and starts again on the same data and home, as an update makes it;
    /// conversations from then on run on scripted runners again.
    pub async fn restart(self) -> Self {
        let Self {
            daemon,
            cli,
            app,
            instance,
            project,
            _gate,
            ..
        } = self;
        drop((cli, app));
        let daemon = launch(daemon.stop().await, fast_timing()).await;
        let cli = daemon.client().await;
        let app = Client::connect(&app_options(&daemon)).await.unwrap();
        let runners = script_chats(daemon.paths.data_dir(), KEPT, TICK).unwrap();
        Self {
            daemon,
            cli,
            app,
            instance,
            project,
            runners,
            _gate,
        }
    }

    /// The project folder as the daemon names it.
    pub fn folder(&self) -> String {
        canonical(self.project.path()).to_str().unwrap().to_owned()
    }

    pub fn chat_instance(&self) -> cm_proto::chat::InstanceId {
        self.instance.to_string().parse().unwrap()
    }

    pub fn chat(&self, session: &str) -> ChatRef {
        ChatRef {
            instance: self.chat_instance(),
            session: session.to_owned(),
        }
    }

    /// The account's Claude Code library in this computer's home.
    pub fn library(&self) -> PathBuf {
        self.daemon.home().join(".claude").join("projects")
    }

    pub async fn host(&self) -> String {
        self.app
            .call::<method::ChatHostCreate>(NewChatHost {
                instance: "Work".into(),
                cwd: self.project.path().to_str().unwrap().into(),
                record: ChatRecord(json!({"v": 2, "tab": "t1"})),
                provider: None,
            })
            .await
            .unwrap()
            .id
    }

    /// `chat.start` in `host`, with `extra` fields.
    pub async fn try_start(&self, host: &str, extra: &Value) -> Result<ChatStarted, ApiError> {
        let mut params = json!({
            "instance": self.chat_instance(), "folder": self.folder(), "key": format!("start-{host}"),
            "text": "", "host": host,
        });
        if let (Some(params), Some(extra)) = (params.as_object_mut(), extra.as_object()) {
            params.extend(extra.clone());
        }
        let params = serde_json::from_value(params).unwrap();
        self.app.call::<method::ChatStart>(params).await
    }

    /// `chat.start` for a new tab's host, with `extra` fields; the bridge then says it is ready.
    pub async fn start_chat_with(&self, extra: Value) -> Started {
        let host = self.host().await;
        let started = self.try_start(&host, &extra).await.unwrap();
        assert_eq!(started.host.as_deref(), Some(host.as_str()));
        let script = self.runners.conversation(&host).unwrap();
        script.lines(ready_and_hello());
        Started {
            chat: started.chat,
            host,
            script,
        }
    }

    pub async fn start_chat(&self) -> Started {
        self.start_chat_with(json!({})).await
    }

    pub async fn watch(&self, chat: &ChatRef, window: &str, place: ViewerPlace) -> ChatWatch {
        self.watch_after(chat, window, place, None).await.unwrap()
    }

    pub async fn watch_after(
        &self,
        chat: &ChatRef,
        window: &str,
        place: ViewerPlace,
        after: Option<(String, u64)>,
    ) -> Result<ChatWatch, ApiError> {
        let params = WatchChat {
            chat: chat.clone(),
            epoch: after.as_ref().map(|(epoch, _)| epoch.clone()),
            after: after.map(|(_, after)| after),
            viewer: DesktopViewer {
                window: window.into(),
                place,
            },
        };
        watch_chat(&app_options(&self.daemon), params).await
    }

    /// Why chat host `host` ended; `None` while it lives.
    pub async fn ended_by(&self, host: &str) -> Option<ChatHostEndedBy> {
        let hosts = self
            .app
            .call::<method::ChatHostList>(cm_proto::ChatHostQuery::default())
            .await
            .unwrap();
        let found = hosts.into_iter().find(|found| found.id == host)?;
        match found.state {
            ChatHostState::Ended { ended_by } => Some(ended_by),
            _ => None,
        }
    }

    /// `chat.command` from the app, as `viewer` says when it names one.
    pub async fn command(
        &self,
        chat: &ChatRef,
        key: &str,
        action: Value,
        viewer: Option<&str>,
    ) -> Result<ChatCommandResult, ApiError> {
        let mut command = json!({"chat": chat, "key": key, "action": action});
        if let Some(viewer) = viewer {
            command["viewer"] = viewer.into();
        }
        self.app
            .call::<method::ChatCommandSend>(serde_json::from_value(command).unwrap())
            .await
    }
}

/// The next item, in time.
pub async fn next(watch: &mut ChatWatch) -> ChatWatchItem {
    tokio::time::timeout(WAIT, watch.next_item())
        .await
        .expect("an item in time")
        .expect("the watch goes on")
}

/// Items until one meets `done`, that one included.
pub async fn until(
    watch: &mut ChatWatch,
    mut done: impl FnMut(&ChatWatchItem) -> bool,
) -> Vec<ChatWatchItem> {
    let mut items = Vec::new();
    loop {
        let item = next(watch).await;
        let is_done = done(&item);
        items.push(item);
        if is_done {
            return items;
        }
    }
}

/// The events among `items`, in order.
pub fn events(items: &[ChatWatchItem]) -> Vec<ChatEvent> {
    items
        .iter()
        .flat_map(|item| match item {
            ChatWatchItem::Events(batch) => batch.events.clone(),
            ChatWatchItem::Opened(ChatOpened::Events { events, .. }) => events.clone(),
            _ => Vec::new(),
        })
        .collect()
}

pub fn has_event(item: &ChatWatchItem, wanted: impl Fn(&Value) -> bool) -> bool {
    match item {
        ChatWatchItem::Events(batch) => batch
            .events
            .iter()
            .any(|event| wanted(&serde_json::to_value(&event.body).unwrap())),
        _ => false,
    }
}

pub fn snapshot(item: &ChatWatchItem) -> &cm_proto::chat::ChatSnapshot {
    match item {
        ChatWatchItem::Opened(ChatOpened::Snapshot(snapshot)) => snapshot,
        other => panic!("not a snapshot: {other:?}"),
    }
}

/// Polls `condition` until it holds.
pub async fn eventually<F, Fut>(mut condition: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let deadline = tokio::time::Instant::now() + WAIT;
    while !condition().await {
        assert!(
            tokio::time::Instant::now() < deadline,
            "condition not met in time"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
