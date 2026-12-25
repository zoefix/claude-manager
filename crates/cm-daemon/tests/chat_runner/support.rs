//! A daemon with one account and a shared project, a bridge and a Claude Code the test plays,
//! and what a viewer of the runner's conversation sees.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_client::{Client, ConnectOptions, HeldSession, attach_chat_host};
use cm_daemon::testing::{ChatProbe, ProbeEvent, ProbeLaunch, ProbeStart};
use cm_proto::chat::{ChatAction, ChatCommand, ChatEvent, ChatOpened, ChatRef, OpenChat, SendWhen};
use cm_proto::method;
use cm_proto::{
    AttachChatHost, ChatHost, ChatHostRole, ChatRecord, ClientKind, NewChatHost, TtySize,
};
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::common::{TestDaemon, fast_timing, project_dir, ready_instance, share};

pub const WAIT: Duration = Duration::from_secs(30);
pub const SESSION: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
pub const NEXT: &str = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

fn script(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/fake_chats")
        .join(name)
}

pub struct Run {
    pub daemon: TestDaemon,
    pub client: Client,
    pub project: TempDir,
    /// What the bridges and Claude Codes the test plays keep and read: in `TMPDIR`, short.
    pub ctl: TempDir,
}

impl Run {
    pub async fn start() -> Self {
        Self::in_daemon(TestDaemon::start_with_timing(fast_timing()).await).await
    }

    /// The same in a daemon the test started its own way.
    pub async fn in_daemon(daemon: TestDaemon) -> Self {
        let ctl = TempDir::new().unwrap();
        let script = std::fs::read_to_string(script("claude.pl"))
            .unwrap()
            .replace("__CTL__", ctl.path().to_str().unwrap());
        let claude = daemon.paths.data_dir().join(cm_daemon::SCRIPTED_CLAUDE);
        std::fs::write(&claude, script).unwrap();
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
        let client = daemon.client().await;
        let instance = ready_instance(&client, "Work").await.instance.id;
        let project = project_dir();
        share(&client, project.path(), instance).await;
        Self {
            daemon,
            client,
            project,
            ctl,
        }
    }

    pub async fn stop(self) {
        drop(self.client);
        self.daemon.stop().await;
    }

    pub async fn host(&self) -> ChatHost {
        self.client
            .call::<method::ChatHostCreate>(NewChatHost {
                instance: "Work".into(),
                cwd: self.project.path().to_str().unwrap().into(),
                record: ChatRecord(json!({"v": 2})),
                provider: None,
            })
            .await
            .unwrap()
    }

    pub async fn hosts(&self) -> Vec<ChatHost> {
        self.client
            .call::<method::ChatHostList>(cm_proto::ChatHostQuery::default())
            .await
            .unwrap()
    }

    /// The folder the bridge of `host` keeps what it is sent in.
    pub fn bridge(&self, host: &str) -> PathBuf {
        let folder = self.ctl.path().join(&host[..8]);
        std::fs::create_dir_all(folder.join("say")).unwrap();
        folder
    }

    pub async fn chat(&self, host: &str, launch: ProbeLaunch) -> ChatProbe {
        self.chat_with(host, launch, |_| {}).await
    }

    pub async fn chat_with(
        &self,
        host: &str,
        launch: ProbeLaunch,
        change: impl FnOnce(&mut ProbeStart),
    ) -> ChatProbe {
        let bridge = self.bridge(host);
        let mut setup = ProbeStart {
            host: host.into(),
            launch,
            mode: None,
            model: None,
            effort: None,
            worktree: None,
            size: Some(cm_proto::TtySize {
                cols: 100,
                rows: 30,
            }),
            bridge: vec![
                "perl".into(),
                script("bridge.pl").to_str().unwrap().into(),
                bridge.to_str().unwrap().into(),
            ],
            lead: None,
            plugin: None,
            tells_trust: false,
        };
        change(&mut setup);
        cm_daemon::testing::start_chat(self.daemon.paths.data_dir(), setup)
            .await
            .unwrap()
            .unwrap()
    }

    /// The bridge of `host` prints `lines`.
    pub fn say(&self, host: &str, lines: &[Value]) {
        let say = self.bridge(host).join("say");
        let count = std::fs::read_dir(&say).unwrap().count();
        let name = format!("{:06}-{}", count, uuid_ish());
        let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        std::fs::write(say.join(format!("{name}.tmp")), text).unwrap();
        std::fs::rename(say.join(format!("{name}.tmp")), say.join(name)).unwrap();
    }

    /// The `run`th Claude Code prints `text`, or floods `mib` of lines with `flood`.
    pub fn screen(&self, run: u32, name: &str, text: &str) {
        let folder = self.ctl.path().join(format!("screen-{run}"));
        std::fs::write(folder.join(format!("{name}.tmp")), text).unwrap();
        std::fs::rename(folder.join(format!("{name}.tmp")), folder.join(name)).unwrap();
    }

    pub fn ctl_file(&self, name: &str) -> PathBuf {
        self.ctl.path().join(name)
    }

    /// The terminal pane of `host`, as the desktop's window attaches to it.
    pub async fn terminal(&self, host: &str) -> HeldSession {
        let app = ConnectOptions::existing(ClientKind::Gui, self.daemon.paths.socket());
        let params = AttachChatHost {
            host: host.into(),
            role: ChatHostRole::Terminal,
            after: None,
        };
        attach_chat_host(&app, params).await.unwrap()
    }

    /// The size the terminal of `host` has now.
    pub async fn size_of(&self, host: &str) -> Option<TtySize> {
        let hosts = self.hosts().await;
        let host = hosts.iter().find(|listed| listed.id == host)?;
        host.terminal.as_ref()?.size
    }

    /// Waits until the terminal of `host` is `size`.
    pub async fn until_size(&self, host: &str, size: TtySize) {
        let deadline = tokio::time::Instant::now() + WAIT;
        while self.size_of(host).await != Some(size) {
            assert!(
                tokio::time::Instant::now() < deadline,
                "the terminal never took {size:?}: {:?}",
                self.size_of(host).await
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

fn uuid_ish() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

/// Waits until `path` exists and its contents satisfy `enough`.
pub async fn file_until(path: &Path, enough: impl Fn(&[u8]) -> bool) -> Vec<u8> {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        if let Ok(bytes) = std::fs::read(path)
            && enough(&bytes)
        {
            return bytes;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "{} never got there: {:?}",
            path.display(),
            std::fs::read(path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

pub fn contains(bytes: &[u8], wanted: &[u8]) -> bool {
    bytes.windows(wanted.len()).any(|window| window == wanted)
}

/// The commands the bridge was sent, as JSON, through the first that `last` takes.
pub async fn commands_until(bridge: &Path, last: impl Fn(&Value) -> bool) -> Vec<Value> {
    let bytes = file_until(&bridge.join("commands.jsonl"), |bytes| {
        parse_lines(bytes).iter().any(&last)
    })
    .await;
    parse_lines(&bytes)
}

pub fn parse_lines(bytes: &[u8]) -> Vec<Value> {
    String::from_utf8_lossy(bytes)
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

pub fn kinds(commands: &[Value]) -> Vec<String> {
    commands
        .iter()
        .map(|command| command["type"].as_str().unwrap_or_default().to_owned())
        .collect()
}

pub fn event(event: Value) -> Value {
    json!({"type": "event", "event": event})
}

pub fn hello(session: &str) -> Value {
    json!({"type": "hello", "protocol": 2, "cli": "2.1.330", "model": "claude-opus-5-5",
        "effort": "high", "session": session, "plugin": "1.0.0"})
}

pub fn send(chat: &ChatRef, key: &str, text: &str) -> ChatCommand {
    ChatCommand {
        chat: chat.clone(),
        key: key.into(),
        action: ChatAction::Send {
            text: text.into(),
            images: Vec::new(),
            when: SendWhen::Queue,
        },
        viewer: None,
    }
}

/// A viewer's log: the snapshot it opened with, then every event, numbered without a gap.
pub struct Viewer {
    pub snapshot: Box<cm_proto::chat::ChatSnapshot>,
    pub next: u64,
    pub events: Vec<ChatEvent>,
    pub chat: ChatRef,
    pub others: Vec<ProbeEvent>,
}

pub async fn open(probe: &mut ChatProbe) -> Viewer {
    let opened = probe
        .open(OpenChat {
            chat: probe.status().chat,
            epoch: None,
            after: None,
        })
        .await
        .unwrap();
    let ChatOpened::Snapshot(snapshot) = opened else {
        panic!("a viewer without a seq gets a snapshot");
    };
    Viewer {
        next: snapshot.next,
        events: Vec::new(),
        chat: snapshot.chat.clone(),
        others: Vec::new(),
        snapshot,
    }
}

impl Viewer {
    /// Takes events until `enough` holds for what came so far; every batch goes on from the
    /// last, with no gap and nothing twice.
    pub async fn until(&mut self, probe: &mut ChatProbe, enough: impl Fn(&Viewer) -> bool) {
        self.within(probe, WAIT, enough).await;
    }

    pub async fn within(
        &mut self,
        probe: &mut ChatProbe,
        wait: Duration,
        enough: impl Fn(&Viewer) -> bool,
    ) {
        let deadline = tokio::time::Instant::now() + wait;
        while !enough(self) {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            let event = tokio::time::timeout(left, probe.next_event())
                .await
                .unwrap_or_else(|_| panic!("events never got there: {:#?}", self.events.last()))
                .expect("the runner goes on");
            match event {
                ProbeEvent::Events { chat, events } => {
                    if chat != self.chat {
                        self.others.push(ProbeEvent::Events { chat, events });
                        continue;
                    }
                    for event in events {
                        assert_eq!(event.seq, self.next, "events come in order, once each");
                        self.next += 1;
                        self.events.push(event);
                    }
                }
                ProbeEvent::Lagged(count) => panic!("the viewer lagged by {count}"),
                other => self.others.push(other),
            }
        }
    }

    pub fn has(&self, wanted: impl Fn(&cm_proto::chat::ChatEventBody) -> bool) -> bool {
        self.events.iter().any(|event| wanted(&event.body))
    }
}
