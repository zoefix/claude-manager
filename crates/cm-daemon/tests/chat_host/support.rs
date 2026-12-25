//! A daemon with one account and a shared project folder, and the app's side of held chats:
//! creating hosts, starting their roles and watching them again.

use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use bytes::Bytes;
use cm_client::{Client, ConnectOptions, HeldEvent, HeldSession, attach_chat_host, start_held};
use cm_daemon::Timing;
use cm_model::InstanceId;
use cm_proto::method;
use cm_proto::{
    ApiError, AttachChatHost, AttachParams, ChatHost, ChatHostQuery, ChatHostReplay, ChatHostRole,
    ChatHostSlot, ChatRecord, ClientKind, NewChatHost, PreferencesPatch, Program, TerminalEnv,
    TtyRequest, TtySize,
};
use serde_json::json;
use tempfile::TempDir;

use crate::common::{TestDaemon, fast_timing, project_dir, ready_instance, share};

/// How long a busy computer may take over what a test here waits for. None of it can come from
/// one of the daemon's own timers unnoticed: a bridge closed 30 seconds after its terminal ended
/// gives another reason than any test expects.
pub const WAIT: Duration = Duration::from_secs(60);

pub struct Held {
    pub daemon: TestDaemon,
    pub client: Client,
    pub instance: InstanceId,
    pub project: TempDir,
}

impl Held {
    pub async fn start() -> Self {
        Self::start_with(fast_timing(), None).await
    }

    /// With `idle` minutes of the idle-stop preference.
    pub async fn start_with(timing: Timing, idle: Option<u32>) -> Self {
        let daemon = TestDaemon::start_with_timing(timing).await;
        Self::on(daemon, idle).await
    }

    pub async fn on(daemon: TestDaemon, idle: Option<u32>) -> Self {
        let client = daemon.client().await;
        if idle.is_some() {
            client
                .call::<method::PrefsUpdate>(PreferencesPatch {
                    idle_stop_minutes: idle,
                    ..PreferencesPatch::default()
                })
                .await
                .unwrap();
        }
        let instance = ready_instance(&client, "Work").await.instance.id;
        let project = project_dir();
        share(&client, project.path(), instance).await;
        Self {
            daemon,
            client,
            instance,
            project,
        }
    }

    /// Stops the daemon, and with it every program the test started.
    pub async fn stop(self) {
        drop(self.client);
        self.daemon.stop().await;
    }

    pub fn app(&self) -> ConnectOptions {
        ConnectOptions::existing(ClientKind::Gui, self.daemon.paths.socket())
    }

    pub async fn create(&self) -> ChatHost {
        self.create_with(json!({"v": 1, "tab": "t1"}))
            .await
            .unwrap()
    }

    pub async fn create_with(&self, record: serde_json::Value) -> Result<ChatHost, ApiError> {
        self.client
            .call::<method::ChatHostCreate>(NewChatHost {
                instance: "Work".into(),
                cwd: self.project.path().to_str().unwrap().into(),
                record: ChatRecord(record),
                provider: None,
            })
            .await
    }

    pub fn program(&self, argv: &[&str], tty: Option<(u16, u16)>) -> AttachParams {
        AttachParams {
            instance: "Work".into(),
            program: Program::Shell {
                argv: Some(argv.iter().map(|arg| (*arg).to_owned()).collect()),
            },
            cwd: self.project.path().to_str().unwrap().into(),
            tty: tty.map(|(cols, rows)| TtyRequest {
                cols,
                rows,
                term: String::new(),
            }),
            env: TerminalEnv::default(),
            origin: "test".into(),
            clipboard: false,
            sub_session: false,
        }
    }

    /// From now on `claude` runs `script` here, whatever it is started with.
    pub fn play_claude(&self, script: &str) {
        let claude = self
            .daemon
            .paths
            .data_dir()
            .join(cm_daemon::SCRIPTED_CLAUDE);
        std::fs::write(&claude, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// `claude`, taking `session` up.
    pub fn resuming(&self, session: &str) -> AttachParams {
        AttachParams {
            program: Program::Claude {
                args: vec!["--resume".into(), session.into()],
            },
            ..self.program(&[], Some((80, 24)))
        }
    }

    pub async fn start_role(
        &self,
        host: &str,
        role: ChatHostRole,
        params: AttachParams,
    ) -> HeldSession {
        let slot = ChatHostSlot {
            id: host.into(),
            role,
        };
        let mut session = start_held(&self.app(), params, slot).await.unwrap();
        loop {
            match next(&mut session).await {
                HeldEvent::Ready => return session,
                HeldEvent::Progress(_) => {}
                other => panic!("the session did not start: {other:?}"),
            }
        }
    }

    pub async fn attach(
        &self,
        host: &str,
        role: ChatHostRole,
        after: Option<u64>,
    ) -> Result<HeldSession, ApiError> {
        let params = AttachChatHost {
            host: host.into(),
            role,
            after,
        };
        attach_chat_host(&self.app(), params).await
    }

    pub async fn hosts(&self) -> Vec<ChatHost> {
        self.client
            .call::<method::ChatHostList>(ChatHostQuery::default())
            .await
            .unwrap()
    }

    pub async fn host(&self, id: &str) -> Option<ChatHost> {
        self.hosts().await.into_iter().find(|host| host.id == id)
    }

    /// Waits until the host, while it is still listed, meets `condition`.
    pub async fn until(&self, id: &str, condition: impl Fn(&ChatHost) -> bool) -> ChatHost {
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            if let Some(host) = self.host(id).await
                && condition(&host)
            {
                return host;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "the chat host did not get there: {:?}",
                self.host(id).await
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    pub async fn status(&self) -> cm_proto::InstanceStatus {
        self.client
            .call::<method::InstanceGet>(cm_proto::InstanceTarget {
                instance: "Work".into(),
            })
            .await
            .unwrap()
            .status
    }
}

pub async fn next(session: &mut HeldSession) -> HeldEvent {
    tokio::time::timeout(WAIT, session.next_event())
        .await
        .expect("an event in time")
        .expect("the stream stays open")
}

/// What a viewer was given before `live`, and the live output after it.
#[derive(Debug, Default)]
pub struct Watched {
    pub replay: Option<ChatHostReplay>,
    /// Replayed output and size changes, in order; adjacent output joined.
    pub pieces: Vec<Piece>,
    pub live: Option<u64>,
    pub output: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Output(Vec<u8>),
    Resize(TtySize),
}

impl Watched {
    pub fn replayed(&self) -> Vec<u8> {
        self.pieces
            .iter()
            .filter_map(|piece| match piece {
                Piece::Output(bytes) => Some(bytes.as_slice()),
                Piece::Resize(_) => None,
            })
            .collect::<Vec<_>>()
            .concat()
    }
}

/// Reads a `chatHost.attach` stream through `live`, then live output until `enough` holds.
pub async fn watch(session: &mut HeldSession, enough: impl Fn(&[u8]) -> bool) -> Watched {
    let mut watched = Watched::default();
    while watched.live.is_none() || !enough(&watched.output) {
        match next(session).await {
            HeldEvent::Replay(replay) => watched.replay = Some(replay),
            HeldEvent::Resize(size) if watched.live.is_none() => {
                watched.pieces.push(Piece::Resize(size))
            }
            HeldEvent::Resize(_) => {}
            HeldEvent::Stdout(bytes) if watched.live.is_none() => {
                push_output(&mut watched.pieces, &bytes)
            }
            HeldEvent::Stdout(bytes) => watched.output.extend_from_slice(&bytes),
            HeldEvent::Live { next } => watched.live = Some(next),
            other => panic!("unexpected while watching: {other:?}"),
        }
    }
    watched
}

fn push_output(pieces: &mut Vec<Piece>, bytes: &Bytes) {
    if let Some(Piece::Output(last)) = pieces.last_mut() {
        last.extend_from_slice(bytes);
    } else {
        pieces.push(Piece::Output(bytes.to_vec()));
    }
}

/// Live output of a session that just started, until `enough` holds.
pub async fn output_until(session: &mut HeldSession, enough: impl Fn(&[u8]) -> bool) -> Vec<u8> {
    let mut output = Vec::new();
    while !enough(&output) {
        match next(session).await {
            HeldEvent::Stdout(bytes) => output.extend_from_slice(&bytes),
            HeldEvent::Resize(_) | HeldEvent::Notice(_) => {}
            other => panic!("unexpected output: {other:?}"),
        }
    }
    output
}

/// The events left on a stream, through its last.
pub async fn rest(session: &mut HeldSession) -> Vec<HeldEvent> {
    let mut events = Vec::new();
    while let Some(event) = tokio::time::timeout(WAIT, session.next_event())
        .await
        .expect("the stream ends in time")
    {
        events.push(event);
    }
    events
}

pub fn contains(bytes: &[u8], text: &str) -> bool {
    bytes
        .windows(text.len())
        .any(|window| window == text.as_bytes())
}

/// The numbers a counting loop printed, one a line, the last line left out when unfinished.
pub fn counted(bytes: &[u8]) -> Vec<u64> {
    let text = String::from_utf8_lossy(bytes);
    let mut lines: Vec<&str> = text.split('\n').collect();
    lines.pop();
    lines
        .into_iter()
        .map(|line| line.trim_end_matches('\r').parse().unwrap())
        .collect()
}

/// Whether `numbers` count up by one from 1.
pub fn is_counting(numbers: &[u64]) -> bool {
    numbers
        .iter()
        .zip(1..)
        .all(|(number, expected)| *number == expected)
}
