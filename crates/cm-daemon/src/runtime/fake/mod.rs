//! Simulated accounts: boot phases are timed steps and sessions run as processes on the Mac,
//! in the requested folder. Like a real account, a simulated one sets Claude Code up after
//! its first start, and `claude` sessions wait for that. Development and tests only; release
//! builds leave this out.

mod attachments;
mod boot;
mod claude;
mod codex;
mod command;
mod conversations;
mod desktop;
mod engines;
mod pipes;
mod plugins;
mod process;
mod programs;
mod pty;
mod question;
mod restart;
mod setup;
mod timezone;
mod tools;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bytes::Bytes;
use cm_model::{Instance, InstanceId};
use cm_proto::{ApiError, DesktopApp, ErrorCode, Program, SetupState};
use tokio::sync::{mpsc, oneshot, watch};
use tokio_util::sync::{CancellationToken, DropGuard};

pub use self::codex::{CodexPerson, CodexTroubles};
pub use self::tools::ToolsStanding;
use super::{
    CommandName, ProgressFn, ReportFn, SessionInput, SessionIo, SessionOutput, SessionRequest,
};
use crate::children::ChildRegistry;

/// Sessions read at most this much per chunk.
const CHUNK_SIZE: usize = 64 * 1024;
/// Chunks buffered in each direction before the reader waits.
const QUEUE_DEPTH: usize = 64;
/// How long an ended session may take to stop before it is killed.
const STOP_GRACE: Duration = Duration::from_secs(2);
/// How long output still in flight may take to arrive after the program exits.
const DRAIN_GRACE: Duration = Duration::from_secs(1);
/// Each simulated setup step lasts this many boot steps: a few seconds in development.
const SETUP_STEPS_PER_STEP: u32 = 25;
/// What a real account adds to a stop's budget while Claude Desktop is open.
const DESKTOP_END_TIME: Duration = Duration::from_secs(15);

pub(crate) struct FakeRuntime {
    step: Duration,
    children: ChildRegistry,
    booted: Mutex<HashSet<InstanceId>>,
    /// Accounts whose simulated setup finished, like Linux's record that it did.
    provisioned: Mutex<HashSet<InstanceId>>,
    /// Those whose Linux has Claude Code.
    claude_code: Mutex<HashSet<InstanceId>>,
    /// Accounts Claude cannot be taken out of, where a test says.
    claude_kept: Mutex<HashSet<InstanceId>>,
    /// What ends each account's Claude Desktop stand-ins.
    claude_desktops: Mutex<HashMap<InstanceId, Vec<CancellationToken>>>,
    codex: Mutex<HashMap<InstanceId, codex::Held>>,
    /// The receiver plugins each account's Linux holds.
    plugins: Mutex<HashMap<InstanceId, Vec<cm_instance::InstalledPlugin>>>,
    /// The newest files attached to messages in each account's Linux, by path.
    attachments: Mutex<HashMap<InstanceId, Vec<(String, Bytes)>>>,
    /// The bytes free on each account's disk, where a test says; room for any file otherwise.
    free_space: Mutex<HashMap<InstanceId, u64>>,
    /// The desktop apps each account's Linux has.
    desktops: Mutex<HashSet<(InstanceId, DesktopApp)>>,
    /// What each account's last Claude Desktop opening would have put in Linux and started.
    desktop_launches: Mutex<HashMap<InstanceId, serde_json::Value>>,
    /// The command line of each account's last Google Chrome session.
    chrome_launches: Mutex<HashMap<InstanceId, Vec<String>>>,
    /// Accounts whose Google Chrome does not install, where a test says.
    no_chrome: Mutex<HashSet<InstanceId>>,
    tools: tools::Tools,
    /// This computer's MCP servers, which decide Claude Desktop's features as for a real one.
    mcp: Option<Arc<crate::mcp::McpHost>>,
    /// Runs as `claude` instead of the built-in stand-in while it is an executable file, so
    /// a test can play Claude Code (`tests/chat_runner/support.rs`).
    scripted_claude: Option<std::path::PathBuf>,
    /// Each account's sign-ins of Claude Code, where a test says; signed in to Claude Code alone
    /// otherwise.
    sign_ins: Mutex<HashMap<InstanceId, cm_instance::SignIns>>,
    places: Arc<crate::engines::Places>,
    unverified: Arc<crate::engines::Unverified>,
    /// How many Claude Desktop stand-ins each account has running.
    open_desktops: Mutex<HashMap<InstanceId, usize>>,
    /// How long a graceful stop of each account takes, where a test says.
    stop_times: Mutex<HashMap<InstanceId, Duration>>,
    /// How long each account takes over a change of its settings, where a test says.
    slow_changes: Mutex<HashMap<InstanceId, Duration>>,
    settings: Mutex<HashMap<InstanceId, restart::Settings>>,
    /// Accounts whose last stop was forced before it finished.
    forced: Mutex<HashSet<InstanceId>>,
    /// Why accounts do not start, where a test says.
    refused_starts: Mutex<HashMap<InstanceId, ApiError>>,
    /// Accounts whose Linux does not always take its time zone, where a test says.
    refusals: Mutex<HashMap<InstanceId, timezone::Refusals>>,
    /// The programs each account runs, which its stop ends.
    programs: programs::Programs,
    /// What Claude Code has open in each account, and what its Linux answers, where a test says.
    conversations: Mutex<HashMap<InstanceId, conversations::Told>>,
}

/// One simulated account.
pub(crate) struct FakeAccount {
    runtime: Arc<FakeRuntime>,
    id: InstanceId,
    /// Names the account in errors.
    command: CommandName,
    report: Arc<ReportFn>,
    /// Claude Code's setup while the account runs; `claude` sessions wait for `Done`.
    setup: watch::Sender<Option<SetupState>>,
    /// The account is to have Claude, by what this runtime was told.
    has_claude: watch::Sender<bool>,
    codex: codex::Now,
}

/// A running simulated account. Dropping it ends its setup, Codex's included.
pub(crate) struct FakeMachine {
    _setup: DropGuard,
}

/// The daemon's ends of a session: where input comes from, where output goes, and how the
/// program is ended; `ended` is dropped once it exited and was collected, or never started.
pub(super) struct SessionEnds {
    pub(super) input: mpsc::Receiver<SessionInput>,
    pub(super) output: mpsc::Sender<SessionOutput>,
    pub(super) terminate: CancellationToken,
    pub(super) ended: DropGuard,
}

impl FakeRuntime {
    pub(crate) fn new(step: Duration, children: ChildRegistry) -> Self {
        Self {
            step,
            children,
            booted: Mutex::new(HashSet::new()),
            provisioned: Mutex::new(HashSet::new()),
            claude_code: Mutex::default(),
            claude_kept: Mutex::default(),
            claude_desktops: Mutex::default(),
            codex: Mutex::default(),
            plugins: Mutex::new(HashMap::new()),
            attachments: Mutex::default(),
            free_space: Mutex::default(),
            desktops: Mutex::new(HashSet::new()),
            desktop_launches: Mutex::new(HashMap::new()),
            chrome_launches: Mutex::default(),
            no_chrome: Mutex::default(),
            tools: tools::Tools::default(),
            mcp: None,
            scripted_claude: None,
            sign_ins: Mutex::new(HashMap::new()),
            places: Arc::default(),
            unverified: Arc::default(),
            open_desktops: Mutex::new(HashMap::new()),
            stop_times: Mutex::new(HashMap::new()),
            slow_changes: Mutex::default(),
            settings: Mutex::default(),
            forced: Mutex::new(HashSet::new()),
            refused_starts: Mutex::default(),
            refusals: Mutex::default(),
            programs: programs::Programs::default(),
            conversations: Mutex::default(),
        }
    }

    /// Decides Claude Desktop's features from `mcp`, as a real account does.
    pub(crate) fn with_mcp(mut self, mcp: Arc<crate::mcp::McpHost>) -> Self {
        self.mcp = Some(mcp);
        self
    }

    pub(crate) fn with_engines(
        mut self,
        places: Arc<crate::engines::Places>,
        unverified: Arc<crate::engines::Unverified>,
    ) -> Self {
        self.places = places;
        self.unverified = unverified;
        self
    }

    /// Runs `program` as `claude` whenever it is an executable file.
    pub(crate) fn with_scripted_claude(mut self, program: std::path::PathBuf) -> Self {
        self.scripted_claude = Some(program);
        self
    }

    /// The simulated account behind `instance`; what it does on its own goes to `report`.
    pub(crate) fn account(self: &Arc<Self>, instance: &Instance, report: ReportFn) -> FakeAccount {
        lock(&self.settings).insert(instance.id, restart::Settings::of(instance));
        FakeAccount {
            runtime: Arc::clone(self),
            id: instance.id,
            command: CommandName::of(instance),
            report: Arc::new(report),
            setup: watch::Sender::new(None),
            has_claude: watch::Sender::new(instance.has_claude),
            codex: codex::Now::new(instance.has_codex),
        }
    }

    fn setup_step(&self) -> Duration {
        self.step * SETUP_STEPS_PER_STEP
    }
}

impl FakeAccount {
    pub(crate) fn command(&self) -> String {
        self.command.get()
    }

    pub(crate) async fn boot(
        &self,
        instance: &Instance,
        progress: &ProgressFn,
        cancel: &CancellationToken,
    ) -> Result<FakeMachine, ApiError> {
        let runtime = &self.runtime;
        if let Some(refused) = lock(&runtime.refused_starts).get(&self.id) {
            return Err(refused.clone());
        }
        self.forget_taken_settings();
        let is_first_boot = !lock(&runtime.booted).contains(&self.id);
        boot::run(self, instance, is_first_boot, progress, cancel).await?;
        if cancel.is_cancelled() {
            return Err(ApiError::new(
                ErrorCode::Cancelled,
                "the start was cancelled",
            ));
        }
        lock(&runtime.booted).insert(self.id);
        // As for a real account, Linux is up without it.
        self.take_timezone();
        let ended = CancellationToken::new();
        self.take_codex(&ended);
        let simulation = setup::Simulation {
            runtime: Arc::clone(runtime),
            id: self.id,
            report: Arc::clone(&self.report),
            setup: self.setup.clone(),
            has_claude: self.has_claude.subscribe(),
            pause: runtime.step,
            step: runtime.setup_step(),
        };
        if simulation.is_complete() {
            // A Linux set up before it had Google Chrome gets it at its next start.
            if !lock(&runtime.no_chrome).contains(&self.id) {
                lock(&runtime.desktops).insert((self.id, DesktopApp::Chrome));
            }
            self.set_setup(SetupState::Done);
        } else {
            // As with a real account, setup starts once Linux is ready.
            self.set_setup(SetupState::Pending);
        }
        tokio::spawn(setup::run(simulation, ended.clone()));
        Ok(FakeMachine {
            _setup: ended.drop_guard(),
        })
    }

    /// Like Linux's, the stop ends the programs that run in the account and is over once they
    /// all ended, or once `force` says it may not wait any longer.
    pub(crate) async fn stop(&self, machine: FakeMachine, force: &CancellationToken) {
        drop(machine);
        self.setup.send_replace(None);
        let programs = programs::all_ended(self.runtime.programs.end(self.id));
        let takes = lock(&self.runtime.stop_times)
            .get(&self.id)
            .copied()
            .unwrap_or(self.runtime.step);
        let is_forced = tokio::select! {
            ((), ()) = futures::future::join(tokio::time::sleep(takes), programs) => false,
            () = force.cancelled() => true,
        };
        let mut forced = lock(&self.runtime.forced);
        if is_forced {
            forced.insert(self.id);
        } else {
            forced.remove(&self.id);
        }
    }

    /// Its Linux breaks while it runs.
    pub(crate) fn fail(&self) {
        let error = ApiError::new(ErrorCode::VmCrashed, "the simulated Linux broke");
        (self.report)(super::RuntimeUpdate::Failed(error));
    }

    /// Every start of this account fails with `error` from now on.
    pub(crate) fn refuse_starts(&self, error: ApiError) {
        lock(&self.runtime.refused_starts).insert(self.id, error);
    }

    /// Makes installing Google Chrome fail for this account, or work again.
    pub(crate) fn break_chrome(&self, is_broken: bool) {
        let mut broken = lock(&self.runtime.no_chrome);
        if is_broken {
            broken.insert(self.id);
        } else {
            broken.remove(&self.id);
        }
    }

    /// Its sessions get as far with their tools as `standing` says from now on.
    pub(crate) fn tools_stand(&self, standing: ToolsStanding) {
        self.runtime.tools.stand(self.id, standing);
    }

    /// As for a real account: the time Claude Desktop gets to end while a stand-in runs.
    pub(crate) fn extra_stop_time(&self) -> Duration {
        let is_open = lock(&self.runtime.open_desktops)
            .get(&self.id)
            .is_some_and(|open| *open > 0);
        if is_open {
            DESKTOP_END_TIME
        } else {
            Duration::ZERO
        }
    }

    /// Makes this account take `takes` over each change of its settings.
    pub(crate) fn slow_changes(&self, takes: Duration) {
        lock(&self.runtime.slow_changes).insert(self.id, takes);
    }

    pub(crate) async fn config_changed(&self, instance: &Instance) {
        self.command.follow(instance);
        let takes = lock(&self.runtime.slow_changes).get(&self.id).copied();
        if let Some(takes) = takes {
            tokio::time::sleep(takes).await;
        }
        self.change_settings(instance);
    }

    /// Makes a graceful stop of this account take `takes`.
    #[cfg(test)]
    pub(crate) fn set_stop_time(&self, takes: Duration) {
        lock(&self.runtime.stop_times).insert(self.id, takes);
    }

    /// Whether the last stop was forced before it finished.
    #[cfg(test)]
    pub(crate) fn was_forced(&self) -> bool {
        lock(&self.runtime.forced).contains(&self.id)
    }

    /// A `claude` session opens once setup is done, like in Linux; a shell opens at once.
    pub(crate) fn open_session(
        &self,
        instance: &Instance,
        id: cm_model::SessionId,
        request: &SessionRequest,
    ) -> Result<SessionIo, ApiError> {
        let (input, input_queue) = mpsc::channel(QUEUE_DEPTH);
        let (output_queue, output) = mpsc::channel(QUEUE_DEPTH);
        let terminate = CancellationToken::new();
        let is_claude = matches!(request.program, Program::Claude { .. });
        let ended = self
            .runtime
            .programs
            .add(self.id, is_claude, terminate.clone());
        let ends = SessionEnds {
            input: input_queue,
            output: output_queue,
            terminate: terminate.clone(),
            ended,
        };
        if codex::is_relay(&request.program) {
            self.relay_conversation(ends);
            return Ok(SessionIo {
                input,
                output,
                terminate,
                ready: None,
            });
        }
        let engine = match request.program {
            Program::Claude { .. } => self.engine_env(instance, request),
            Program::Shell { .. } => Ok(Vec::new()),
        };
        let engine = match engine {
            Ok(env) => {
                self.runtime.places.decided(id, !env.is_empty());
                env
            }
            // As a real one's session, which opens in the background, says it.
            Err(error) => {
                let (opened, ready) = oneshot::channel();
                let _ = opened.send(Err(error));
                return Ok(SessionIo {
                    input,
                    output,
                    terminate,
                    ready: Some(ready),
                });
            }
        };
        let mut command =
            command::prepare(instance, request, self.runtime.scripted_claude.as_deref());
        command.env.extend(engine);
        let children = self.runtime.children.clone();
        let tty = request.tty.clone();
        let start = move |ends: SessionEnds| match &tty {
            Some(tty) => pty::spawn(command, tty, &children, ends),
            None => pipes::spawn(command, &children, ends),
        };
        let is_set_up = matches!(*self.setup.borrow(), Some(SetupState::Done));
        let is_ready = is_set_up && self.runtime.tools.are_ready(self.id);
        let ready = if is_claude && !is_ready {
            let (opened, ready) = oneshot::channel();
            let setup = self.setup.subscribe();
            let tools = self
                .runtime
                .tools
                .get(self.id, request, ends.terminate.clone());
            tokio::spawn(async move {
                let result = match wait_for_setup(setup, &ends.terminate).await {
                    Ok(()) => tools.await.and_then(|()| start(ends)),
                    Err(error) => Err(error),
                };
                let _ = opened.send(result);
            });
            Some(ready)
        } else {
            start(ends)?;
            None
        };
        Ok(SessionIo {
            input,
            output,
            terminate,
            ready,
        })
    }

    /// Reported before sessions waiting for it see it, as Linux's own state changes first.
    fn set_setup(&self, state: SetupState) {
        (self.report)(super::RuntimeUpdate::Setup(state.clone()));
        self.setup.send_replace(Some(state));
    }
}

/// Waits until setup is done, or fails when the session or the account ends first.
async fn wait_for_setup(
    mut setup: watch::Receiver<Option<SetupState>>,
    terminate: &CancellationToken,
) -> Result<(), ApiError> {
    let done = setup.wait_for(|state| matches!(state, Some(SetupState::Done) | None));
    let finished = tokio::select! {
        finished = done => finished.map(|state| state.is_some()),
        () = terminate.cancelled() => {
            return Err(ApiError::new(ErrorCode::Cancelled, "the session ended before it opened"));
        }
    };
    match finished {
        Ok(true) => Ok(()),
        Ok(false) | Err(_) => Err(ApiError::new(
            ErrorCode::InstanceNotRunning,
            "the account stopped before Claude Code was set up",
        )),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    // The sets stay consistent even if a holder panicked.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
