//! The daemon of [`Run`], its bridges and Claude Codes played by the test, driven through the
//! local protocol as the app drives it (`chat.start`, `chat.watch`, `chat.command` and the
//! rest), on the daemon's own runners and the chat service in front of them.

use std::sync::Arc;
use std::time::Duration;

use cm_client::{ChatWatch, ChatWatchItem, Client, ConnectOptions, watch_chat};
use cm_proto::chat::{ChatCommandResult, ChatEvent, ChatOpened, ChatRef, ChatStarted};
use cm_proto::{ApiError, ClientKind, DesktopViewer, ViewerPlace, WatchChat, method};
use serde_json::{Value, json};

use crate::common::{TestDaemon, canonical, fast_timing};
use crate::support::{Run, WAIT, commands_until, file_until, hello};

const KEPT: Duration = Duration::from_millis(400);
const TICK: Duration = Duration::from_millis(100);

pub struct Served {
    pub run: Run,
    /// The app; calls may run at once.
    pub app: Arc<Client>,
}

impl Served {
    pub async fn start() -> Self {
        Self::serve(Run::start().await).await
    }

    pub async fn serve(run: Run) -> Self {
        let ctl = run.ctl.path().to_owned();
        let script =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/fake_chats/bridge.pl");
        let bridge = Arc::new(move |host: &str| {
            let folder = ctl.join(&host[..8]);
            std::fs::create_dir_all(folder.join("say")).unwrap();
            vec![
                "perl".to_owned(),
                script.to_str().unwrap().to_owned(),
                folder.to_str().unwrap().to_owned(),
            ]
        });
        cm_daemon::testing::run_chats(run.daemon.paths.data_dir(), bridge, KEPT, TICK).unwrap();
        let options = ConnectOptions::existing(ClientKind::Gui, run.daemon.paths.socket());
        let app = Arc::new(Client::connect(&options).await.unwrap());
        Self { run, app }
    }

    pub async fn stop(self) {
        drop(self.app);
        self.run.stop().await;
    }

    /// Conversations started from now on are rebuilt as `timing` says.
    pub fn rebuild_within(&self, timing: cm_daemon::testing::RebuildTiming) {
        cm_daemon::testing::rebuild_chats_within(self.run.daemon.paths.data_dir(), timing).unwrap();
    }

    /// The daemon stops and starts again on the same data, as an update makes it: its hosts
    /// come back ended, the programs gone.
    pub async fn restart(self) -> Self {
        let Self { run, app } = self;
        drop(app);
        let Run {
            daemon,
            client,
            project,
            ctl,
        } = run;
        drop(client);
        let dir = daemon.stop().await;
        let daemon = TestDaemon::start_in(dir, fast_timing()).await;
        let client = daemon.client().await;
        Self::serve(Run {
            daemon,
            client,
            project,
            ctl,
        })
        .await
    }

    /// `chat.start` in a new host with `extra` fields; the host and what it answered.
    pub async fn start_chat(&self, extra: Value) -> (String, ChatStarted) {
        let host = self.run.host().await;
        let started = self.start_in(&host.id, extra).await.unwrap();
        assert_eq!(started.host.as_deref(), Some(host.id.as_str()));
        (host.id, started)
    }

    pub async fn start_in(&self, host: &str, extra: Value) -> Result<ChatStarted, ApiError> {
        let listed = self.run.hosts().await;
        let instance = listed
            .iter()
            .find(|listed| listed.id == host)
            .unwrap()
            .instance;
        let mut params = json!({
            "instance": instance.to_string(), "key": format!("start-{host}"), "text": "",
            "folder": canonical(self.run.project.path()), "host": host,
            "size": {"cols": 100, "rows": 30},
        });
        if let (Some(params), Some(extra)) = (params.as_object_mut(), extra.as_object()) {
            params.extend(extra.clone());
        }
        self.app
            .call::<method::ChatStart>(serde_json::from_value(params).unwrap())
            .await
    }

    /// Waits for the `run`th Claude Code, then plays the plugin's `hello` in `session` and
    /// waits for the questions the runner asks after it and for the mode its footer shows,
    /// which a phone's commands are checked against.
    pub async fn hello(&self, host: &str, run: u32, session: &str) {
        file_until(&self.run.ctl_file(&format!("claude-{run}.args")), |bytes| {
            !bytes.is_empty()
        })
        .await;
        self.run.say(host, &[hello(session)]);
        commands_until(&self.run.bridge(host), |command| {
            command["type"] == "read_modes"
        })
        .await;
        eventually(|| self.is_mode_known(host)).await;
    }

    async fn is_mode_known(&self, host: &str) -> bool {
        let hosts = self.run.hosts().await;
        let chat = hosts
            .into_iter()
            .find(|listed| listed.id == host)
            .and_then(|listed| listed.chat);
        let Some(chat) = chat else { return false };
        let data = self.run.daemon.paths.data_dir();
        let now = cm_daemon::testing::chat_now(data, &chat).await;
        matches!(now, Some(Ok(now)) if now.mode.is_some())
    }

    pub async fn watch(&self, chat: &ChatRef, window: &str, place: ViewerPlace) -> ChatWatch {
        let params = WatchChat {
            chat: chat.clone(),
            epoch: None,
            after: None,
            viewer: DesktopViewer {
                window: window.into(),
                place,
            },
        };
        let options = ConnectOptions::existing(ClientKind::Gui, self.run.daemon.paths.socket());
        watch_chat(&options, params).await.unwrap()
    }

    /// `chat.command` from the app, as window place `viewer` when it names one.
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

/// The next item of a watch, in time.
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

/// Whether an item holds an event whose JSON `wanted` takes.
pub fn has(item: &ChatWatchItem, wanted: impl Fn(&Value) -> bool) -> bool {
    match item {
        ChatWatchItem::Events(batch) => batch
            .events
            .iter()
            .any(|event| wanted(&serde_json::to_value(&event.body).unwrap())),
        _ => false,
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
