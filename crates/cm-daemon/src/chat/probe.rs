//! A runner for the tests of the `fake` build (`tests/chat_runner.rs`), until the service's
//! methods reach runners: it starts one on a host as the service would, with the bridge's
//! program replaced by one the test plays, and hands out what a viewer sees.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use cm_chat::conversation::{HistoryBoundary, ViewerCommand, ViewerDesktopCommand};
use cm_proto::chat::desktop::{ChatAppRequest, ChatDesktop, ChatDesktopCommand, DesktopAction};
use cm_proto::chat::{
    Capability, ChatCommand, ChatCommandResult, ChatEndReason, ChatEvent, ChatImage, ChatOpened,
    ChatRef, ChatStatus, OpenChat, PermissionModeId, ViewerKind, ViewerRef,
};
use cm_proto::{ApiError, ChatHostRole, Program, TtySize};
use tokio::sync::broadcast;

use super::by_provider::ByProvider;
use super::handle::{DeliveredImage, RunnerEvent, RunnerHandle, RunnerStart};
use super::persist;
use super::runner::config::{
    LaunchChoice, LaunchStart, OwnServer, OwnedLaunch, RunnerConfig, WorktreeLaunch,
};
use super::runner::{DaemonOpener, RoleOpener, RoleSpec};
use super::runners::DaemonStarter;
use crate::chat_host::{Host, Owned};
use crate::daemon::Daemon;

/// How the test starts its conversation.
#[derive(Debug, Clone)]
pub enum ProbeLaunch {
    New(String),
    Resume(String),
    Fork(String),
    /// As [繼續] would, from what the host `.0` kept in its `conversation.json`.
    Saved(String),
}

#[derive(Debug, Clone)]
pub struct ProbeStart {
    pub host: String,
    pub launch: ProbeLaunch,
    pub mode: Option<PermissionModeId>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub worktree: Option<String>,
    pub size: Option<TtySize>,
    /// What runs as the bridge instead of `python3 -I -c …`.
    pub bridge: Vec<String>,
    /// Runs it as a team's 駕駛員 conversation whose `claude` must get going this soon after its
    /// terminal opened (`runner::lead_start`).
    pub lead: Option<std::time::Duration>,
    /// Runs it as a conversation this plugin opened (`plugin_tier`, `runner::plugin_start`).
    pub plugin: Option<cm_proto::PluginActor>,
    /// Runs it as a sub-session that a conversation with another agent started
    /// (`runner::start_prompt`).
    pub tells_trust: bool,
}

#[derive(Debug, Clone)]
pub enum ProbeEvent {
    Events {
        chat: ChatRef,
        events: Vec<ChatEvent>,
    },
    Succeeded {
        previous: ChatRef,
        next: ChatRef,
    },
    Named {
        stand_in: ChatRef,
        chat: ChatRef,
    },
    DesktopChanged,
    AppRequest(ChatAppRequest),
    /// The subscription fell behind by this many batches; open again.
    Lagged(u64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProbeStatus {
    pub chat: ChatRef,
    pub chain: Vec<ChatRef>,
    pub status: ChatStatus,
    pub title: String,
    pub is_unseen: bool,
    pub ended: Option<ChatEndReason>,
    /// Its plugin said `hello`.
    pub is_linked: bool,
    /// A 駕駛員's `claude` that could not get going by itself.
    pub is_stuck: bool,
    /// What its terminal last showed, when its `claude` ended before its `hello`.
    pub last_words: Option<String>,
    /// Why its `claude` was refused or ended unanswered.
    pub refused: Option<cm_proto::ErrorCode>,
}

/// What a host's bridge runs instead of `python3 -I -c …`, by the host's id.
pub type BridgeProgram = Arc<dyn Fn(&str) -> Vec<String> + Send + Sync>;

/// What follows `python3 -I -c` in an account's Linux: it runs the program the daemon writes as
/// the bridge's first line of input.
pub const BRIDGE_LOADER: &str = super::guest::BRIDGE_LOADER;

/// How a test makes a conversation's runner fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatFault {
    /// Its task panics.
    Panic,
    /// Its task ends as if it had been let go, though nobody did.
    Stop,
}

/// How quickly a test's conversations are rebuilt, and how often at most.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RebuildTiming {
    pub first_delay: std::time::Duration,
    pub max_rebuilds: usize,
    pub window: std::time::Duration,
}

impl RebuildTiming {
    pub(crate) fn policy(self) -> crate::chat::recovery::RecoveryPolicy {
        crate::chat::recovery::RecoveryPolicy {
            first_delay: self.first_delay,
            max_rebuilds: self.max_rebuilds,
            window: self.window,
            ..crate::chat::recovery::RecoveryPolicy::default()
        }
    }
}

/// From now on `daemon`'s conversations start on its own runners, as a real one's do, the bridge
/// of each host with Claude running `bridge(host)` instead of `python3 -I -c …`. The simulated
/// account plays the relay of one with Codex.
pub(crate) fn run_on_own_runners(daemon: &Arc<Daemon>, bridge: BridgeProgram) {
    let opener = Replacing {
        opener: DaemonOpener {
            daemon: Arc::downgrade(daemon),
        },
        bridge,
    };
    let claude = Arc::new(DaemonStarter::new(Arc::new(opener)));
    let own = daemon.chat.starter();
    daemon
        .chat
        .use_starter(Arc::new(ByProvider::new(claude, own)));
}

/// The daemon's own opener, with the bridge's program replaced by one the test plays.
pub(crate) struct Replacing {
    pub(crate) opener: DaemonOpener,
    pub(crate) bridge: BridgeProgram,
}

#[async_trait]
impl RoleOpener for Replacing {
    async fn open(
        &self,
        host: &Arc<Host>,
        role: ChatHostRole,
        mut spec: RoleSpec,
    ) -> Result<Owned, ApiError> {
        if role == ChatHostRole::Bridge {
            spec.program = Program::Shell {
                argv: Some((self.bridge)(&host.id)),
            };
        }
        self.opener.open(host, role, spec).await
    }

    fn account_down(&self, host: &Host) -> Option<cm_proto::NoticeCode> {
        self.opener.account_down(host)
    }

    fn sign_in_failed(&self, host: &Host) {
        self.opener.sign_in_failed(host);
    }

    fn runs_version(&self, host: &Host, version: &str) {
        self.opener.runs_version(host, version);
    }

    fn account_text(&self, host: &Host) -> Vec<Arc<crate::plugins::account::AccountText>> {
        self.opener.account_text(host)
    }

    fn models(
        &self,
        host: &Host,
        engine: Option<cm_proto::ClaudeEngine>,
    ) -> Vec<cm_proto::chat::ModelChoice> {
        self.opener.models(host, engine)
    }

    fn model_changes(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        self.opener.model_changes()
    }
}

fn viewer() -> ViewerRef {
    ViewerRef {
        id: "probe".into(),
        name: None,
    }
}

pub struct ChatProbe {
    handle: RunnerHandle,
    events: Option<broadcast::Receiver<RunnerEvent>>,
    folder: PathBuf,
}

pub(crate) async fn start(daemon: Arc<Daemon>, setup: ProbeStart) -> Result<ChatProbe, ApiError> {
    let host = crate::chat_host::handlers::host(&daemon, &setup.host).await?;
    let config = match setup.launch {
        ProbeLaunch::Saved(from) => {
            let from = crate::chat_host::handlers::host(&daemon, &from).await?;
            let folder = from.folder.clone();
            let saved = tokio::task::spawn_blocking(move || persist::load(&folder))
                .await
                .ok()
                .flatten()
                .ok_or_else(|| ApiError::invalid_request("nothing was kept"))?;
            saved
                .resume_config()
                .ok_or_else(|| ApiError::invalid_request("nothing was kept"))?
        }
        launch => {
            let start = match launch {
                ProbeLaunch::New(session) => LaunchStart::New { session },
                ProbeLaunch::Resume(session) => LaunchStart::Resume { session },
                ProbeLaunch::Fork(session) => LaunchStart::Fork { session },
                ProbeLaunch::Saved(_) => unreachable!("handled above"),
            };
            let choice = LaunchChoice {
                provider: cm_model::Provider::Claude,
                mode: setup.mode,
                model: setup.model,
                effort: setup.effort,
                tier: None,
                worktree: setup.worktree.map(|name| WorktreeLaunch {
                    name: Some(name),
                    ..WorktreeLaunch::default()
                }),
                engine: None,
                last_engine: None,
                plugin: setup
                    .plugin
                    .map(crate::chat::plugin_tier::PluginLaunch::new),
            };
            let mut config = RunnerConfig::new(start, choice);
            config.size = setup.size;
            config.owned = setup.lead.map(|ready_within| OwnedLaunch {
                server: OwnServer::Lead("builtin:crew/lead/otest1/k0123456789ab".into()),
                env: Vec::new(),
                person: Default::default(),
                instructions: "You lead the team.".into(),
                ready_within,
                fallback_mode: None,
            });
            config.tells_trust = setup.tells_trust;
            config
        }
    };
    let bridge = setup.bridge;
    let opener = Replacing {
        opener: DaemonOpener {
            daemon: Arc::downgrade(&daemon),
        },
        bridge: Arc::new(move |_: &str| bridge.clone()),
    };
    let folder = host.folder.clone();
    let handle = RunnerHandle::start(RunnerStart {
        host,
        opener: Arc::new(opener),
        config,
    })?;
    Ok(ChatProbe {
        handle,
        events: None,
        folder,
    })
}

impl ChatProbe {
    /// `chat.open`; events after it come from [`ChatProbe::next_event`].
    pub async fn open(&mut self, request: OpenChat) -> Option<ChatOpened> {
        let opened = self.handle.open(request).await.ok()?;
        self.events = Some(opened.events);
        Some(opened.opened)
    }

    pub async fn next_event(&mut self) -> Option<ProbeEvent> {
        let event = match self.events.as_mut()?.recv().await {
            Ok(event) => event,
            Err(broadcast::error::RecvError::Lagged(count)) => {
                return Some(ProbeEvent::Lagged(count));
            }
            Err(broadcast::error::RecvError::Closed) => return None,
        };
        Some(match event {
            RunnerEvent::Events { chat, events } => ProbeEvent::Events {
                chat,
                events: events.to_vec(),
            },
            RunnerEvent::Succeeded { previous, next } => ProbeEvent::Succeeded {
                previous: previous.chat().clone(),
                next,
            },
            RunnerEvent::Named { stand_in, chat } => ProbeEvent::Named { stand_in, chat },
            RunnerEvent::DesktopChanged => ProbeEvent::DesktopChanged,
            RunnerEvent::AppRequest(request) => ProbeEvent::AppRequest(request),
        })
    }

    /// `chat.command` from the desktop, with the bytes of the images it names.
    pub async fn command(
        &self,
        command: ChatCommand,
        images: Vec<(ChatImage, Vec<u8>)>,
    ) -> Result<ChatCommandResult, String> {
        let viewer = ViewerCommand {
            viewer: viewer(),
            kind: ViewerKind::Desktop,
            is_persons: true,
            capabilities: [Capability::V1, Capability::DESKTOP].concat(),
            command,
            images: images.iter().map(|(image, _)| image.clone()).collect(),
            checked: None,
        };
        let delivered = images
            .into_iter()
            .map(|(image, bytes)| DeliveredImage { image, bytes })
            .collect();
        match self.handle.command(viewer, delivered).await {
            Ok(Ok(result)) => Ok(result),
            Ok(Err(refused)) => Err(refused.to_string()),
            Err(gone) => Err(gone.to_string()),
        }
    }

    /// `chat.desktopCommand` from the desktop.
    pub async fn desktop_command(
        &self,
        key: &str,
        action: DesktopAction,
    ) -> Result<ChatCommandResult, String> {
        let command = ViewerDesktopCommand {
            viewer: viewer(),
            capabilities: [Capability::V1, Capability::DESKTOP].concat(),
            command: ChatDesktopCommand {
                chat: self.handle.status().borrow().chat.clone(),
                key: key.into(),
                action,
            },
        };
        match self.handle.desktop_command(command).await {
            Ok(Ok(result)) => Ok(result),
            Ok(Err(refused)) => Err(refused.to_string()),
            Err(gone) => Err(gone.to_string()),
        }
    }

    /// `chat.desktop`.
    pub async fn desktop(&self) -> Option<ChatDesktop> {
        self.handle.desktop().await.ok()
    }

    pub async fn history_boundary(&self) -> Option<HistoryBoundary> {
        self.handle.history_boundary().await.ok()
    }

    pub async fn approx_bytes(&self) -> Option<usize> {
        self.handle.approx_bytes().await.ok()
    }

    pub async fn drop_full_texts(&self) -> Option<usize> {
        self.handle.drop_full_texts().await.ok()
    }

    pub fn status(&self) -> ProbeStatus {
        let status = self.handle.status().borrow().clone();
        ProbeStatus {
            chat: status.chat,
            chain: status.chain,
            status: status.status,
            title: status.title,
            is_unseen: status.is_unseen,
            ended: status.ended,
            is_linked: status.is_linked,
            is_stuck: status.stuck.is_some(),
            last_words: status.last_words,
            refused: status.refused,
        }
    }

    pub async fn seen(&self) {
        let _ = self.handle.seen().await;
    }

    pub async fn close(&self) {
        self.handle.close().await;
    }

    pub async fn finished(&self) {
        self.handle.finished().await;
    }

    /// Makes the runner fail as `fault` says.
    pub async fn fault(&self, fault: ChatFault) {
        self.handle.fault(fault).await;
    }

    /// Where the host keeps its files, `conversation.json` among them.
    pub fn folder(&self) -> &Path {
        &self.folder
    }
}
