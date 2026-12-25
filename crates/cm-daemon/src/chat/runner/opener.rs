//! Opening a host's roles for the runner, checked as `terminal.attach` checks a client's
//! session (the account's pass, the shared folder, the task limit), and the runner's end of a
//! role once it is open: input written in order without ever waiting, and a way to end it.

use std::sync::{Arc, Weak};

use async_trait::async_trait;
use bytes::Bytes;
use cm_chat::wire::BridgeCommand;
use cm_model::SessionId;
use cm_proto::chat::ModelChoice;
use cm_proto::{
    ApiError, ChatHostRole, ClaudeEngine, ClientKind, InstanceState, NoticeCode, Program,
    SessionKind, TerminalEnv, TtyRequest, TtySize,
};
use tokio::sync::{mpsc, oneshot, watch};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::config::OwnServer;
use crate::chat::KeptRecord;
use crate::chat::claims::gone_on_from;
use crate::chat_host::{HeldStart, Host, Owned};
use crate::cross_account::Standing;
use crate::daemon::Daemon;
use crate::handlers::folders;
use crate::instance::SessionOpen;
use crate::plugins::account::AccountText;
use crate::runtime::{SessionInput, SessionRequest};

/// What the runner opens a role with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RoleSpec {
    pub(crate) program: Program,
    /// The terminal's size; none for the bridge, which runs on pipes.
    pub(crate) tty: Option<TtySize>,
    pub(crate) env: TerminalEnv,
    pub(crate) clipboard: bool,
    pub(crate) sub_session: bool,
    /// The server of a conversation the daemon runs.
    pub(crate) server: Option<OwnServer>,
    /// Variables the daemon sets for such a conversation's session.
    pub(crate) own_env: Vec<(String, String)>,
    /// Whose sign-in its `claude` works with.
    pub(crate) engine: crate::engines::SessionEngine,
}

#[async_trait]
pub(crate) trait RoleOpener: Send + Sync {
    /// Checks and starts `role` of `host` with nobody watching.
    async fn open(
        &self,
        host: &Arc<Host>,
        role: ChatHostRole,
        spec: RoleSpec,
    ) -> Result<Owned, ApiError>;

    /// Why nothing can run in `host`'s account now, `None` while it is up. A conversation that
    /// goes on by itself asks before it opens a role, which starts the account. Always up
    /// without an account behind it.
    fn account_down(&self, _host: &Host) -> Option<NoticeCode> {
        None
    }

    /// Claude Code in `host`'s account said a turn failed for its sign-in, which may have just
    /// ended: the account reads who is signed in again. Nothing without an account behind it.
    fn sign_in_failed(&self, _host: &Host) {}

    /// The `claude` of a conversation in `host`'s account said its version, which may be another
    /// than the account's list of models is from. Nothing without an account behind it.
    fn runs_version(&self, _host: &Host, _version: &str) {}

    /// What `host`'s account offers a conversation that takes `engine`, the account's own choice
    /// for `None`. Nothing without an account behind it.
    fn models(&self, _host: &Host, _engine: Option<ClaudeEngine>) -> Vec<ModelChoice> {
        Vec::new()
    }

    /// Goes up whenever [`Self::models`] may say something else.
    fn model_changes(&self) -> Option<watch::Receiver<u64>> {
        None
    }

    /// The skills, commands and agents of the plugins attached to `host`'s account, which its
    /// conversations' `claude` loads as it starts. None without an account behind it.
    fn account_text(&self, _host: &Host) -> Vec<Arc<AccountText>> {
        Vec::new()
    }
    /// What the plugin of a conversation starting in `host` is told of the agents its account
    /// has. Nothing where that is one alone, or without an account behind it.
    async fn session_agents(&self, _host: &Host) -> Option<BridgeCommand> {
        None
    }
    /// What the app may do about Claude Code's question whether to go on with `session`, which
    /// another account started (`docs/cross-account.md`), answered on the channel as finding out
    /// takes a while. Without an account behind it, nothing is known.
    fn account_standing(
        &self,
        _host: &Host,
        _session: &str,
        _engine: Option<ClaudeEngine>,
    ) -> oneshot::Receiver<Standing> {
        let (sender, answer) = oneshot::channel();
        let _ = sender.send(Standing::Unknown);
        answer
    }
    /// Whether the person agrees now that the app copies conversations between accounts of
    /// `organization`.
    fn has_agreed(&self, _organization: Uuid) -> bool {
        false
    }
}

/// Opens roles in the daemon's own accounts.
pub(crate) struct DaemonOpener {
    pub(crate) daemon: Weak<Daemon>,
}

#[async_trait]
impl RoleOpener for DaemonOpener {
    async fn open(
        &self,
        host: &Arc<Host>,
        role: ChatHostRole,
        spec: RoleSpec,
    ) -> Result<Owned, ApiError> {
        let daemon = self
            .daemon
            .upgrade()
            .ok_or_else(|| ApiError::internal("the daemon is stopping"))?;
        let (instance, handle) =
            crate::resolve::handle(&daemon, &host.instance.to_string()).await?;
        if handle.status().state != InstanceState::Running {
            daemon.auth.permit(&instance)?;
        }
        let cwd = folders::require_shared(&daemon, &instance, &host.cwd).await?;
        let kind = match spec.program {
            Program::Claude { .. } => SessionKind::Claude,
            Program::Shell { .. } => SessionKind::Shell,
        };
        let sub_session = spec
            .sub_session
            .then(|| daemon.team.open_sub_session(instance.id));
        let (lead_tools, task_tools) = match spec.server {
            Some(OwnServer::Lead(id)) => (Some(id), None),
            Some(OwnServer::Member(id)) => (None, Some(id)),
            None => (None, None),
        };
        let record = gone_on_from(&spec.program)
            .map(|session| KeptRecord::of(&daemon, instance.id, session));
        let request = SessionRequest {
            program: spec.program,
            cwd,
            tty: spec.tty.map(|size| TtyRequest {
                cols: size.cols,
                rows: size.rows,
                term: "xterm-256color".into(),
            }),
            env: spec.env,
            is_command_line: false,
            // A member's run is a task's: no `team` of its account's, and Linux keeps its memory.
            is_team_task: task_tools.is_some(),
            task_tools,
            lead_tools,
            task_env: spec.own_env,
            engine: spec.engine,
        };
        let open = SessionOpen {
            id: SessionId::generate(),
            request,
            kind,
            client: ClientKind::Gui,
            origin: "Claude Manager".into(),
        };
        let start = HeldStart {
            handle,
            open,
            clipboard: spec.clipboard,
            sub_session,
            record,
        };
        tracing::info!(host = %host.id, session = %start.open.id, ?role, "starting a chat's own session");
        crate::chat_host::start_owned(Arc::clone(host), role, start)
    }

    fn account_down(&self, host: &Host) -> Option<NoticeCode> {
        let Some(daemon) = self.daemon.upgrade() else {
            return Some(NoticeCode::DaemonStopping);
        };
        let is_up = daemon.instances.get(host.instance).is_some_and(|handle| {
            handle.with_status(|status| status.state == InstanceState::Running)
        });
        if is_up {
            None
        } else if daemon.shutdown.is_cancelled() {
            Some(NoticeCode::DaemonStopping)
        } else {
            Some(NoticeCode::InstanceStopping)
        }
    }

    fn account_standing(
        &self,
        host: &Host,
        session: &str,
        engine: Option<ClaudeEngine>,
    ) -> oneshot::Receiver<Standing> {
        let (sender, answer) = oneshot::channel();
        let daemon = self.daemon.clone();
        let account = host.instance;
        let session = session.to_owned();
        tokio::spawn(async move {
            let standing = match daemon.upgrade() {
                Some(daemon) => {
                    crate::cross_account::standing(&daemon, account, &session, engine).await
                }
                None => Standing::Unknown,
            };
            let _ = sender.send(standing);
        });
        answer
    }

    fn models(&self, host: &Host, engine: Option<ClaudeEngine>) -> Vec<ModelChoice> {
        self.daemon.upgrade().map_or_else(Vec::new, |daemon| {
            crate::claude_models::of(&daemon, host.instance, engine).models
        })
    }

    fn model_changes(&self) -> Option<watch::Receiver<u64>> {
        Some(self.daemon.upgrade()?.claude_models.changes())
    }

    fn has_agreed(&self, organization: Uuid) -> bool {
        self.daemon
            .upgrade()
            .is_some_and(|daemon| crate::cross_account::has_agreed(&daemon, organization))
    }

    fn sign_in_failed(&self, host: &Host) {
        let Some(daemon) = self.daemon.upgrade() else {
            return;
        };
        let account = daemon
            .instances
            .get(host.instance)
            .and_then(|handle| handle.account().cloned());
        if let Some(account) = account {
            tracing::info!(host = %host.id, "a chat's turn failed for its sign-in; reading the sign-in again");
            account.refresh_signed_in(1);
        }
    }

    fn runs_version(&self, host: &Host, version: &str) {
        if let Some(daemon) = self.daemon.upgrade() {
            crate::claude_models::runs(&daemon, host.instance, version);
        }
    }

    fn account_text(&self, host: &Host) -> Vec<Arc<AccountText>> {
        let Some(daemon) = self.daemon.upgrade() else {
            return Vec::new();
        };
        daemon
            .plugins
            .offers(host.instance)
            .into_iter()
            .filter_map(|offer| offer.text)
            .collect()
    }

    async fn session_agents(&self, host: &Host) -> Option<BridgeCommand> {
        let daemon = self.daemon.upgrade()?;
        daemon.chat.sub_sessions.greeting(host).await
    }
}

/// The runner's end of a role it opened.
pub(crate) struct RoleLink {
    pub(crate) generation: u64,
    writer: mpsc::UnboundedSender<Bytes>,
    stop: CancellationToken,
    /// The runner saw this session end.
    pub(crate) is_over: bool,
}

impl RoleLink {
    pub(crate) fn new(owned: Owned) -> Self {
        let Owned {
            generation,
            input,
            stop,
        } = owned;
        let (writer, mut written) = mpsc::unbounded_channel::<Bytes>();
        tokio::spawn(async move {
            while let Some(bytes) = written.recv().await {
                if input.send(SessionInput::Data(bytes)).await.is_err() {
                    break;
                }
            }
        });
        Self {
            generation,
            writer,
            stop,
            is_over: false,
        }
    }

    /// Writes `bytes` after everything written before, without waiting for the program.
    pub(crate) fn write(&self, bytes: impl Into<Bytes>) {
        let _ = self.writer.send(bytes.into());
    }

    pub(crate) fn stop(&self) {
        self.stop.cancel();
    }
}
