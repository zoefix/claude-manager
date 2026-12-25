//! Running programs in a helper's Linux: started like `claudeN` starts it, as sessions of
//! the account without a terminal (`docs/protocol.md` `terminal.attach` pipe mode).

use std::path::PathBuf;
use std::sync::{OnceLock, Weak};
use std::time::Duration;

use cm_instance::ClearedScratch;
use cm_model::{FolderId, InstanceId, Provider, SessionId};
use cm_proto::{ClientKind, InstanceState, Program, SessionKind, SetupState, TerminalEnv};
use futures::future::BoxFuture;
use jiff::Timestamp;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::daemon::Daemon;
use crate::instance::{OpenedSession, SessionOpen};
pub(crate) use crate::meters::LinuxCapacity;
use crate::runtime::{SessionInput, SessionIo, SessionOutput, SessionRequest};

/// A program running in a helper's Linux. Dropping it ends the program.
pub(crate) struct Process {
    pub(crate) input: mpsc::Sender<SessionInput>,
    /// Ends with `Exit`, or closes when the program could not be followed.
    pub(crate) output: mpsc::Receiver<SessionOutput>,
    /// Cancel to end the program; `Exit` follows.
    pub(crate) terminate: CancellationToken,
    pub(crate) _keep: Box<dyn Send>,
}

/// A task's folder for the account that is to work on it (`docs/delegation.md`
/// 〈自動共用資料夾〉).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FolderShare {
    pub(crate) folder: FolderId,
    pub(crate) account: InstanceId,
    pub(crate) task: cm_store::TaskShare,
}

/// Where tasks run. The daemon's accounts in practice; a script in tests.
pub(crate) trait Linux: Send + Sync + 'static {
    /// Starts the account if needed and waits until programs can run in it.
    fn prepare(&self, account: InstanceId) -> BoxFuture<'static, Result<(), String>>;

    /// Starts `program` in the account's Linux at `cwd`, a path on this computer inside a
    /// folder shared with it, with `env` added to its environment. `claude` gets the
    /// account's MCP servers but never the team tools; with `tools`, also its task's own
    /// `task` server.
    fn open(
        &self,
        account: InstanceId,
        program: Program,
        cwd: PathBuf,
        env: Vec<(String, String)>,
        origin: String,
        tools: Option<String>,
    ) -> BoxFuture<'static, Result<Process, String>>;

    fn state(&self, account: InstanceId) -> InstanceState;

    /// Claude Code in the account's Linux still names an account whose sign-in has ended
    /// (`InstanceStatus::sign_in_ended`): nothing works there until someone signs in again.
    fn is_sign_in_ended(&self, account: InstanceId) -> bool;

    /// The account's seat is reported to its organisation (`InstanceStatus::monitored`): the
    /// crew board routes nothing to it by itself (`docs/crew-board.md`).
    fn is_monitored(&self, _account: InstanceId) -> bool {
        false
    }

    /// What a choice of engine comes to in the account now; `None` where nothing is known of it.
    fn engine(
        &self,
        _account: InstanceId,
        _choice: Option<cm_proto::ClaudeEngine>,
    ) -> Option<crate::engines::standing::Standing> {
        None
    }

    /// The MCP connections the account's conversations hold open now; none while its Linux
    /// does not run.
    fn mcp_connections(&self, account: InstanceId) -> usize;

    /// Has the account read again who Claude Code is signed in as: one of its runs failed
    /// for its sign-in, which may have just ended.
    fn recheck_sign_in(&self, account: InstanceId);

    /// When the account's Linux last became ready; `None` while it does not run.
    fn running_since(&self, account: InstanceId) -> Option<Timestamp>;

    /// What `claude -p /usage` (`quota::probe`) prints in the account's Linux, run as the
    /// daemon's own session, never counted as activity; an error unless its Linux is ready.
    fn read_usage(&self, account: InstanceId) -> BoxFuture<'static, Result<Vec<u8>, String>>;

    /// Clears the temporary files Claude Code left in the account's Linux for `sessions`,
    /// conversations nobody goes on with, where nothing touched them for `quiet` or uses them.
    /// Never counted as activity; an error unless its Linux is ready.
    fn clear_scratch(
        &self,
        _account: InstanceId,
        _sessions: Vec<String>,
        _quiet: Duration,
    ) -> BoxFuture<'static, Result<ClearedScratch, String>> {
        Box::pin(std::future::ready(Ok(ClearedScratch::default())))
    }

    /// Lets the account see and change the task's folder: at once while its Linux runs, else
    /// from its next start. Changes nothing for an account that may change it already.
    fn share_folder(&self, share: FolderShare) -> BoxFuture<'static, Result<(), String>>;

    /// What the account's running Linux has left for more sessions (memory, processors, open
    /// sessions), read now unless read moments ago, waiting at most a moment for it; `None`
    /// while it does not run or has not answered lately. Never starts it.
    fn read_capacity(&self, account: InstanceId) -> BoxFuture<'static, Option<LinuxCapacity>>;

    /// This computer's own memory now (`scheduler::host`); `None`, which holds nothing, when it
    /// cannot be read.
    fn host_memory(&self) -> Option<super::scheduler::host::HostMemory> {
        None
    }
}

/// Most of `/usage`'s output read, and how long it may take.
const USAGE_OUTPUT: usize = 256 * 1024;
const USAGE_TIME: Duration = Duration::from_secs(45);

/// The daemon's accounts.
#[derive(Default)]
pub(crate) struct Accounts {
    daemon: OnceLock<Weak<Daemon>>,
}

impl Accounts {
    pub(crate) fn bind(&self, daemon: Weak<Daemon>) {
        let _ = self.daemon.set(daemon);
    }

    fn daemon(&self) -> Option<std::sync::Arc<Daemon>> {
        self.daemon.get().and_then(Weak::upgrade)
    }
}

impl Linux for Accounts {
    fn prepare(&self, account: InstanceId) -> BoxFuture<'static, Result<(), String>> {
        let daemon = self.daemon();
        Box::pin(async move {
            let daemon = daemon.ok_or("Claude Manager is stopping")?;
            prepare(&daemon, account).await
        })
    }

    fn open(
        &self,
        account: InstanceId,
        program: Program,
        cwd: PathBuf,
        env: Vec<(String, String)>,
        origin: String,
        tools: Option<String>,
    ) -> BoxFuture<'static, Result<Process, String>> {
        let daemon = self.daemon();
        Box::pin(async move {
            let daemon = daemon.ok_or("Claude Manager is stopping")?;
            open(&daemon, account, program, cwd, env, origin, tools).await
        })
    }

    fn state(&self, account: InstanceId) -> InstanceState {
        self.daemon().map_or(InstanceState::Stopped, |daemon| {
            daemon.instances.status(account).state
        })
    }

    fn running_since(&self, account: InstanceId) -> Option<Timestamp> {
        let status = self.daemon()?.instances.status(account);
        (status.state == InstanceState::Running).then_some(status.since)
    }

    fn is_sign_in_ended(&self, account: InstanceId) -> bool {
        self.daemon()
            .and_then(|daemon| daemon.instances.get(account))
            .is_some_and(|handle| handle.with_status(|status| status.sign_in_ended))
    }

    fn is_monitored(&self, account: InstanceId) -> bool {
        // Unknown counts as monitored: nothing crosses into it unasked.
        let Some(daemon) = self.daemon() else {
            return true;
        };
        if !daemon.monitoring.is_evaluated(account) {
            return true;
        }
        daemon.instances.get(account).is_none_or(|handle| {
            handle.with_status(|status| status.monitored || status.desktop_monitored)
        })
    }

    fn engine(
        &self,
        account: InstanceId,
        choice: Option<cm_proto::ClaudeEngine>,
    ) -> Option<crate::engines::standing::Standing> {
        Some(
            self.daemon()?
                .instances
                .get(account)?
                .engine_standing(choice),
        )
    }
    fn mcp_connections(&self, account: InstanceId) -> usize {
        self.daemon()
            .and_then(|daemon| daemon.instances.get(account))
            .and_then(|handle| {
                handle
                    .account()
                    .map(crate::runtime::Account::mcp_connections)
            })
            .unwrap_or(0)
    }

    fn recheck_sign_in(&self, account: InstanceId) {
        if let Some(account) = self
            .daemon()
            .and_then(|daemon| daemon.instances.get(account))
            .and_then(|handle| handle.account().cloned())
        {
            account.refresh_signed_in(1);
        }
    }

    fn read_usage(&self, account: InstanceId) -> BoxFuture<'static, Result<Vec<u8>, String>> {
        let handle = self
            .daemon()
            .and_then(|daemon| daemon.instances.get(account));
        Box::pin(async move {
            let account = handle
                .as_ref()
                .filter(|handle| handle.has(Provider::Claude))
                .and_then(|handle| handle.account())
                .ok_or("the account does not run, or has no Claude")?;
            account
                .service_output(super::quota::usage_command(), USAGE_OUTPUT, USAGE_TIME)
                .await
        })
    }

    fn clear_scratch(
        &self,
        account: InstanceId,
        sessions: Vec<String>,
        quiet: Duration,
    ) -> BoxFuture<'static, Result<ClearedScratch, String>> {
        let handle = self
            .daemon()
            .and_then(|daemon| daemon.instances.get(account));
        Box::pin(async move {
            let account = handle
                .as_ref()
                .and_then(|handle| handle.account())
                .ok_or("the account does not run")?;
            account.clear_scratch(&sessions, quiet).await
        })
    }

    fn share_folder(&self, share: FolderShare) -> BoxFuture<'static, Result<(), String>> {
        let daemon = self.daemon();
        Box::pin(async move {
            let daemon = daemon.ok_or("Claude Manager is stopping")?;
            crate::sharing::share_for_task(&daemon, share.folder, share.account, share.task)
                .await
                .map(|_| ())
        })
    }

    fn read_capacity(&self, account: InstanceId) -> BoxFuture<'static, Option<LinuxCapacity>> {
        let daemon = self.daemon();
        Box::pin(async move {
            let daemon = daemon?;
            let reading = {
                let daemon = std::sync::Arc::clone(&daemon);
                async move { daemon.meters.capacity(&daemon, account).await }
            };
            crate::meters::within_budget(reading, || daemon.meters.last_capacity(account)).await
        })
    }

    fn host_memory(&self) -> Option<super::scheduler::host::HostMemory> {
        super::scheduler::host::HostMemory::read()
    }
}

pub(crate) async fn prepare(daemon: &Daemon, account: InstanceId) -> Result<(), String> {
    let instance = daemon
        .store
        .call(move |store| store.instance(account))
        .await
        .map_err(|error| error.message)?
        .ok_or("the account no longer exists")?;
    let handle = daemon
        .instances
        .get(account)
        .ok_or("the account no longer exists")?;
    let mut status = handle.watch_status();
    if status.borrow().state != InstanceState::Running {
        daemon
            .auth
            .permit(&instance)
            .map_err(|error| error.message)?;
        handle.start(false).await.map_err(|error| error.message)?;
    }
    loop {
        let (state, setup) = {
            let current = status.borrow_and_update();
            (current.state.clone(), current.setup.clone())
        };
        match state {
            // Programs such as git come with the first-time setup.
            InstanceState::Running
                if !matches!(
                    setup,
                    Some(SetupState::Pending | SetupState::Running { .. })
                ) =>
            {
                return Ok(());
            }
            InstanceState::Running | InstanceState::Starting { .. } => {}
            InstanceState::Failed { error } => return Err(error.message),
            InstanceState::Stopped
            | InstanceState::Stopping
            | InstanceState::Moving { .. }
            | InstanceState::Deleting => {
                return Err("the account stopped before it was ready".into());
            }
        }
        status
            .changed()
            .await
            .map_err(|_| "the account no longer exists")?;
    }
}

async fn open(
    daemon: &Daemon,
    account: InstanceId,
    program: Program,
    cwd: PathBuf,
    env: Vec<(String, String)>,
    origin: String,
    tools: Option<String>,
) -> Result<Process, String> {
    let handle = daemon
        .instances
        .get(account)
        .ok_or("the account no longer exists")?;
    let kind = match program {
        Program::Claude { .. } => SessionKind::Claude,
        Program::Shell { .. } => SessionKind::Shell,
    };
    let cwd = cwd
        .to_str()
        .ok_or("the folder's path is not valid text")?
        .to_owned();
    let open = SessionOpen {
        id: SessionId::generate(),
        request: SessionRequest {
            program,
            cwd,
            tty: None,
            env: TerminalEnv::default(),
            is_command_line: false,
            is_team_task: true,
            task_tools: tools,
            lead_tools: None,
            task_env: env,
            engine: Default::default(),
        },
        kind,
        client: ClientKind::Cli,
        origin,
    };
    start(&handle, open).await
}

/// Opens a session the daemon itself follows, and waits until its program started.
pub(super) async fn start(
    handle: &crate::instance::InstanceHandle,
    open: SessionOpen,
) -> Result<Process, String> {
    let OpenedSession {
        io,
        activity,
        terminate_on_drop,
        ..
    } = handle
        .open_session(open)
        .await
        .map_err(|error| error.message)?;
    let SessionIo {
        input,
        output,
        terminate,
        ready,
    } = io;
    let process = Process {
        input,
        output,
        terminate,
        _keep: Box::new((activity, terminate_on_drop)),
    };
    if let Some(ready) = ready {
        match ready.await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => return Err(error.message),
            Err(_) => return Err("the program went away before it started".into()),
        }
    }
    Ok(process)
}
