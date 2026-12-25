//! How accounts actually run: Linux VMs through cm-instance, or, in development and tests, a
//! simulated runtime. Without either, starting an account fails with
//! `virtualization_unavailable`.

#[cfg(all(feature = "fake", unix))]
mod fake;
#[cfg(all(feature = "fake", unix))]
pub(crate) use self::fake::FakeAccount;
#[cfg(all(feature = "fake", unix))]
pub use self::fake::{CodexPerson, CodexTroubles, ToolsStanding};
mod command_name;
pub(crate) mod image;
pub(crate) mod real;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_model::{Instance, Provider, SessionId};
use cm_platform::{Paths, SecretStore};
use cm_proto::{
    ApiError, BootPhase, ErrorCode, ExitStatus, Program, RuntimeKind, Signal, TerminalEnv,
    TtyRequest, TtySize,
};
use tokio::sync::{mpsc, oneshot, watch};
use tokio_util::sync::CancellationToken;

pub(crate) use self::command_name::CommandName;
pub(crate) use self::real::{
    RealRuntime, RuntimeUpdate, SharingHandle, SharingTarget, TargetFolder,
};
use crate::children::ChildRegistry;
use crate::components::Components;
use crate::login::Logins;
use crate::options::{RuntimeChoice, Timing};
use crate::store_handle::StoreHandle;

/// In the data folder: what simulated accounts run as `claude` when it is there, so tests
/// can play Claude Code.
#[cfg(all(feature = "fake", unix))]
pub const SCRIPTED_CLAUDE: &str = "fake-claude";

/// Checks for the new account every two seconds this many times after a sign-in link is
/// handed over: Claude Code finishes in Linux, where the daemon cannot see it.
pub(crate) const SIGN_IN_CHECKS: u32 = 300;

/// What runtimes use from the rest of the daemon.
#[derive(Clone)]
pub(crate) struct Services {
    pub(crate) paths: Paths,
    /// The Mac home folder, whose Claude Code conversations can be shared.
    pub(crate) home: PathBuf,
    #[cfg_attr(windows, allow(dead_code))]
    pub(crate) children: ChildRegistry,
    /// The proxy engine processes behind proxies the gateway cannot dial itself.
    pub(crate) proxy_cores: Arc<crate::proxy_core::ProxyCores>,
    pub(crate) store: StoreHandle,
    pub(crate) secrets: Arc<dyn SecretStore>,
    pub(crate) components: Arc<Components>,
    pub(crate) logins: Arc<Logins>,
    pub(crate) engine_places: Arc<crate::engines::Places>,
    pub(crate) unverified: Arc<crate::engines::Unverified>,
    /// What one minute of the idle-stop preference lasts.
    pub(crate) idle_unit: Duration,
    /// Mac folders never shared with Linux: the app's own data and logs, and where the
    /// terminal commands live.
    pub(crate) protected_paths: Vec<PathBuf>,
    /// The folders outside the data folder that hold accounts' disks, never shared either.
    pub(crate) disk_locations: Arc<crate::disk_locations::DiskLocations>,
    /// This computer's MCP servers, offered to the accounts.
    pub(crate) mcp: Arc<crate::mcp::McpHost>,
    /// Google Chrome in the accounts' Linux, where their programs' pages go.
    pub(crate) guest_browser: Arc<crate::guest_browser::GuestBrowser>,
    pub(crate) preferences: tokio::sync::watch::Receiver<cm_model::Preferences>,
}

/// Receives what a runtime does on its own; the actor wraps it in a command.
pub(crate) type ReportFn = Box<dyn Fn(RuntimeUpdate) + Send + Sync>;

pub(crate) enum Runtime {
    #[cfg(all(feature = "fake", unix))]
    Fake(Arc<fake::FakeRuntime>),
    Real(Arc<RealRuntime>),
}

/// The part of a runtime that belongs to one account. Its actor owns it; handlers borrow it
/// for changes that apply while Linux runs (proxy, folders, sign-in).
#[derive(Clone)]
pub(crate) enum Account {
    #[cfg(all(feature = "fake", unix))]
    Fake(Arc<fake::FakeAccount>),
    Real(Arc<real::RealAccount>),
}

/// A running account, as produced by a successful boot.
pub(crate) enum Machine {
    #[cfg(all(feature = "fake", unix))]
    Fake(fake::FakeMachine),
    /// The VM lives in the account's runtime; this only marks that the boot finished.
    Real,
}

/// Receives the current boot phase and, within a phase, a percentage.
pub(crate) type ProgressFn = Box<dyn Fn(BootPhase, Option<u8>) + Send + Sync>;

/// What a session should run, already validated.
#[derive(Debug, Clone)]
pub(crate) struct SessionRequest {
    pub(crate) program: Program,
    /// Canonical path inside a shared folder.
    pub(crate) cwd: String,
    pub(crate) tty: Option<TtyRequest>,
    pub(crate) env: TerminalEnv,
    /// Opened by the `cm` command line (`claudeN`, `cm claude`, `cm shell`), not by the app or
    /// the daemon itself.
    pub(crate) is_command_line: bool,
    /// Started for a task of the crew, or by the daemon itself.
    pub(crate) is_team_task: bool,
    /// The `task` MCP server of a task's own run (`builtin:task/<task>/<token>`).
    pub(crate) task_tools: Option<String>,
    /// The `crew` MCP server of a goal's lead (`builtin:crew/lead/<goal>/<token>`).
    pub(crate) lead_tools: Option<String>,
    /// Variables the daemon itself sets for such a task, such as a git identity; clients
    /// never set these.
    pub(crate) task_env: Vec<(String, String)>,
    /// Whose sign-in its `claude` works with.
    pub(crate) engine: crate::engines::SessionEngine,
}

impl SessionRequest {
    /// Works from start to exit, however long it stays silent: a task's run, or Claude Code
    /// printing one answer (`-p`). Linux keeps its memory until it ends.
    pub(crate) fn is_task(&self) -> bool {
        self.is_team_task
            || matches!(&self.program, Program::Claude { args }
                if args.iter().any(|arg| arg == "-p" || arg == "--print"))
    }

    /// Where its `claude` shows, for the launch options only some places get.
    pub(crate) fn surface(&self) -> crate::claude_launch::Surface {
        if self.is_command_line && self.tty.is_some() {
            crate::claude_launch::Surface::CommandLine
        } else {
            crate::claude_launch::Surface::Elsewhere
        }
    }
}

#[derive(Debug)]
pub(crate) enum SessionInput {
    Data(Bytes),
    PasteImage {
        image: image::ImagePaste,
        completed: oneshot::Sender<Result<(), ApiError>>,
    },
    Resize(TtySize),
    Eof,
    Signal(Signal),
}

#[derive(Debug)]
pub(crate) enum SessionOutput {
    Stdout(Bytes),
    Stderr(Bytes),
    /// A program copied text (OSC 52); its bytes are not in `Stdout`. The relay decides
    /// whether the client puts it on the clipboard or the terminal sees the bytes.
    Clipboard(cm_instance::ClipboardWrite),
    /// Always the last message.
    Exit(ExitStatus),
}

/// Something the daemon asks Claude Code itself, not a conversation: `claude` with `args`, as
/// signed in at `place`, given `input` and then the end of its standard input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ClaudeQuestion {
    pub(crate) args: Vec<String>,
    pub(crate) place: cm_instance::EnginePlace,
    pub(crate) input: String,
    /// Bytes of its output read at most.
    pub(crate) limit: usize,
    /// It is ended after this long.
    pub(crate) time: Duration,
}

/// The running program behind a session.
pub(crate) struct SessionIo {
    pub(crate) input: mpsc::Sender<SessionInput>,
    pub(crate) output: mpsc::Receiver<SessionOutput>,
    /// Cancel to end the program; `Exit` follows.
    pub(crate) terminate: CancellationToken,
    /// Resolves once the program runs, for sessions that open in the background (such as
    /// `claude` waiting for its first-time setup). `None` means it runs already.
    pub(crate) ready: Option<oneshot::Receiver<Result<(), ApiError>>>,
}

/// Why accounts cannot run, decided when the daemon starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NoRuntime {
    /// None was asked for (`CM_RUNTIME=none`).
    NotChosen,
    /// The hypervisor was unavailable.
    Hypervisor,
    /// The signed Windows runtime failed verification or could not be read.
    #[cfg_attr(not(windows), allow(dead_code))]
    Verification(String),
    /// Something else, such as the VM helper or this computer's user account.
    Failed,
}

impl NoRuntime {
    /// `virtualization_unavailable`. On Windows its `reason` says what would fix it.
    pub(crate) fn error(&self) -> ApiError {
        self.error_for_platform(cfg!(windows))
    }

    fn error_for_platform(&self, windows: bool) -> ApiError {
        let error = ApiError::new(
            ErrorCode::VirtualizationUnavailable,
            "this build cannot run accounts",
        );
        // The Mac's texts have nothing to choose between.
        if windows {
            let error = error.with_param("reason", self.reason(cm_platform::hypervisor_status));
            match self {
                Self::Verification(detail) => error.with_param("detail", detail),
                _ => error,
            }
        } else {
            error
        }
    }

    /// The hypervisor is blamed only when it was unavailable at startup and still is; it is
    /// checked again, as the person may have fixed something since.
    fn reason(&self, hypervisor: impl FnOnce() -> cm_platform::HypervisorStatus) -> &'static str {
        match self {
            Self::Verification(_) => "runtime_verification_failed",
            Self::Failed => "runtime_failed",
            Self::NotChosen | Self::Hypervisor => hypervisor().reason().unwrap_or("runtime_failed"),
        }
    }
}

impl Runtime {
    /// The runtime `choice` asks for, or why accounts cannot run here.
    #[cfg_attr(not(all(feature = "fake", unix)), allow(unused_variables))]
    pub(crate) fn new(
        choice: RuntimeChoice,
        timing: Timing,
        services: Services,
    ) -> Result<Self, NoRuntime> {
        match choice {
            RuntimeChoice::Unavailable => Err(NoRuntime::NotChosen),
            RuntimeChoice::Virtualization => {
                RealRuntime::with_virtualization(services).map(|real| Self::Real(Arc::new(real)))
            }
            RuntimeChoice::Hypervisor(hypervisor) => {
                RealRuntime::with_hypervisor(hypervisor, services)
                    .map(|real| Self::Real(Arc::new(real)))
            }
            #[cfg(all(feature = "fake", unix))]
            RuntimeChoice::Fake => Ok(Self::Fake(Arc::new(
                fake::FakeRuntime::new(timing.fake_step, services.children.clone())
                    .with_scripted_claude(services.paths.data_dir().join(SCRIPTED_CLAUDE))
                    .with_mcp(Arc::clone(&services.mcp))
                    .with_engines(
                        Arc::clone(&services.engine_places),
                        Arc::clone(&services.unverified),
                    ),
            ))),
        }
    }

    /// The simulated runtime alone, for tests that need no other services.
    #[cfg(all(test, feature = "fake", unix))]
    pub(crate) fn simulated(step: Duration, children: ChildRegistry) -> Self {
        Self::Fake(Arc::new(fake::FakeRuntime::new(step, children)))
    }

    pub(crate) fn kind(&self) -> RuntimeKind {
        match *self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => RuntimeKind::Fake,
            Self::Real(_) => RuntimeKind::Real,
        }
    }

    /// The runtime of one account, created with its actor. What it does on its own (stop,
    /// crash, set up, sign in) is reported through `report`.
    #[cfg_attr(not(all(feature = "fake", unix)), allow(unused_variables))]
    pub(crate) fn account(&self, instance: &Instance, report: ReportFn) -> Account {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(runtime) => Account::Fake(Arc::new(runtime.account(instance, report))),
            Self::Real(runtime) => Account::Real(runtime.account(instance, report)),
        }
    }
}

impl Account {
    pub(crate) async fn export_disk_without_sessions(
        &self,
        workspace: PathBuf,
        cancel: &CancellationToken,
        progress: Option<cm_instance::ExportProgress>,
        gate: cm_instance::ExportGate<'_>,
    ) -> Result<cm_instance::ExportedDisk, ApiError> {
        match self {
            Self::Real(account) => {
                account
                    .export_disk_without_sessions(workspace, cancel, progress, gate)
                    .await
            }
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => Err(ApiError::new(
                ErrorCode::AccountArchiveUnsupported,
                "simulated Linux disks cannot provide a conversation exclusion proof",
            )),
        }
    }

    pub(crate) fn tcp_generation(&self) -> Option<u64> {
        match self {
            Self::Real(account) => account.tcp_generation(),
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => None,
        }
    }

    pub(crate) async fn open_tcp_for_generation(
        &self,
        generation: u64,
        port: u16,
    ) -> Result<cm_vm::GuestStream, ApiError> {
        match self {
            Self::Real(account) => account.open_tcp_for_generation(generation, port).await,
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => Err(ApiError::new(
                ErrorCode::GuestUnreachable,
                "the simulated runtime has no TCP services",
            )),
        }
    }

    pub(crate) async fn open_tcp(&self, port: u16) -> Result<cm_vm::GuestStream, ApiError> {
        match self {
            Self::Real(account) => account.open_tcp(port).await,
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => Err(ApiError::new(
                ErrorCode::GuestUnreachable,
                "the simulated runtime has no TCP services",
            )),
        }
    }

    /// Brings the account up, reporting each phase. Returns `cancelled` if `cancel` fires.
    pub(crate) async fn boot(
        &self,
        instance: &Instance,
        progress: &ProgressFn,
        cancel: &CancellationToken,
    ) -> Result<Machine, ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => account
                .boot(instance, progress, cancel)
                .await
                .map(Machine::Fake),
            Self::Real(account) => account.boot(instance, progress, cancel).await,
        }
    }

    /// Has nothing start or make Linux until the answer is dropped; `busy` unless it is stopped.
    /// A simulated account has no disk that could move.
    pub(crate) async fn keep_stopped(&self) -> Result<Option<cm_instance::KeptStopped>, ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => Ok(None),
            Self::Real(account) => account.keep_stopped().await.map(Some),
        }
    }

    /// Linux came up from the account's disk. Whatever a move left where the disk was is out of
    /// date once anything runs, so this is saved first ([`crate::disk_move::note_started`]).
    pub(crate) async fn note_started(&self) -> Result<(), ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => Ok(()),
            Self::Real(account) => account.note_started().await,
        }
    }

    /// Shuts the account down, gracefully unless `force` is or becomes cancelled. A real
    /// account is stopped even without a machine: its boot may still be under way.
    pub(crate) async fn stop(&self, machine: Option<Machine>, force: &CancellationToken) {
        match (self, machine) {
            #[cfg(all(feature = "fake", unix))]
            (Self::Fake(account), Some(Machine::Fake(machine))) => {
                account.stop(machine, force).await;
            }
            (Self::Real(account), _) => account.stop(force).await,
            #[cfg_attr(not(all(feature = "fake", unix)), allow(unreachable_patterns))]
            _ => {}
        }
    }

    /// A boot that was cancelled finished after all. The stop that cancelled it already
    /// stopped a real account, which may be starting again by now; a simulated machine ends
    /// what it was doing when it is dropped here.
    pub(crate) fn discard(&self, _machine: Machine) {}

    pub(crate) fn open_session(
        &self,
        machine: &Machine,
        instance: &Instance,
        id: SessionId,
        request: &SessionRequest,
    ) -> Result<SessionIo, ApiError> {
        match (self, machine) {
            #[cfg(all(feature = "fake", unix))]
            (Self::Fake(account), Machine::Fake(_)) => account.open_session(instance, id, request),
            (Self::Real(account), Machine::Real) => account.open_session(instance, id, request),
            #[cfg_attr(not(all(feature = "fake", unix)), allow(unreachable_patterns))]
            _ => Err(ApiError::internal(
                "the account's machine does not match its runtime",
            )),
        }
    }

    /// Installs `app` in the running Linux, or brings it up to date, when needed; `progress`
    /// hears how the download goes.
    pub(crate) async fn prepare_desktop(
        &self,
        app: cm_proto::DesktopApp,
        progress: &mut (dyn FnMut(cm_proto::DesktopInstallProgress) + Send),
    ) -> Result<(), ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => account.prepare_desktop(app, progress).await,
            Self::Real(account) => account.prepare_desktop(app, progress).await,
        }
    }

    /// Whether the running Linux has Google Chrome, for the sign-in links that follow.
    pub(crate) async fn has_browser(&self) -> bool {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => account.desktop_installed(cm_proto::DesktopApp::Chrome),
            Self::Real(account) => account.has_browser().await,
        }
    }

    /// Whether a program in the running Linux listens on `port` of its `localhost`; also when
    /// that cannot be told.
    pub(crate) async fn is_listening(&self, port: u16) -> bool {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => true,
            Self::Real(account) => account.is_listening(port).await,
        }
    }

    /// `app`'s session in the running Linux; it counts as activity while it is open.
    pub(crate) async fn open_desktop(
        &self,
        app: cm_proto::DesktopApp,
        buttons: cm_instance::DesktopButtons,
    ) -> Result<SessionIo, ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => Ok(account.open_desktop(app, buttons).await),
            Self::Real(account) => account.open_desktop(app, buttons).await,
        }
    }

    /// Whether anything comes back through the account's proxy. A simulated account has no
    /// network to tell.
    pub(crate) async fn is_proxy_up(&self, instance: &Instance) -> bool {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => false,
            Self::Real(account) => account.is_proxy_up(instance).await,
        }
    }

    /// The phase a start begins with.
    pub(crate) fn first_phase(&self) -> BootPhase {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => BootPhase::CheckingProxy,
            Self::Real(account) => account.first_phase(),
        }
    }

    /// How much longer than the usual budget a graceful stop gets now: Claude Desktop's
    /// sessions end before Linux powers off.
    pub(crate) fn extra_stop_time(&self) -> Duration {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => account.extra_stop_time(),
            Self::Real(account) => account.extra_stop_time(),
        }
    }

    /// Whether the runtime stops idle accounts itself, so the actor must not.
    pub(crate) fn stops_when_idle(&self) -> bool {
        matches!(self, Self::Real(_))
    }

    /// Follows the idle-stop preference while the runtime stops idle accounts itself.
    pub(crate) fn set_idle_minutes(&self, minutes: u32) {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => {}
            Self::Real(account) => account.set_idle_minutes(minutes),
        }
    }

    /// What the account goes by from now on, and settings that apply at the next start, such as
    /// CPUs and memory.
    pub(crate) async fn config_changed(&self, instance: &Instance) {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => account.config_changed(instance).await,
            Self::Real(account) => account.config_changed(instance),
        }
    }

    /// Whether its Linux goes by other settings than it was last told, which only a start takes;
    /// one that has yet to take them takes the newest.
    pub(crate) fn needs_restart(&self) -> bool {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => account.needs_restart(),
            Self::Real(account) => account.needs_restart(),
        }
    }

    /// The account's time zone and locale: at once while Linux runs, else at the next start.
    /// Simulated sessions read them from the account when they open.
    pub(crate) async fn set_environment(&self, instance: &Instance) -> Result<(), ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => account.set_environment(),
            Self::Real(account) => account.set_environment(instance).await,
        }
    }

    /// Whether the running Linux goes by the account's time zone. A boot does not fail when
    /// Linux did not take it.
    pub(crate) fn has_timezone(&self) -> bool {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => account.has_timezone(),
            Self::Real(account) => account.has_timezone(),
        }
    }

    /// What `argv` prints on stdout in Linux, run as the daemon's own session (never counted
    /// as activity): at most `limit` bytes, within `time`. An error unless Linux is ready; a
    /// simulated account runs nothing, and answers what a test says.
    pub(crate) async fn service_output(
        &self,
        argv: Vec<String>,
        limit: usize,
        time: std::time::Duration,
    ) -> Result<Vec<u8>, String> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => {
                let _ = (limit, time);
                account.answer(&argv)
            }
            Self::Real(account) => account.service_output(argv, limit, time).await,
        }
    }

    /// What Claude Code prints when it is asked `question`, in a session of the daemon's own as
    /// [`Self::service_output`]'s. An error unless Linux is ready; a simulated account asks a
    /// test's [`SCRIPTED_CLAUDE`].
    pub(crate) async fn ask_claude(&self, question: ClaudeQuestion) -> Result<Vec<u8>, String> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => account.ask_claude(question).await,
            Self::Real(account) => account.ask_claude(question).await,
        }
    }

    /// Its [`Instance::command`], which names it in errors.
    pub(crate) fn command(&self) -> String {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => account.command(),
            Self::Real(account) => account.command(),
        }
    }

    /// The account got Claude: a running Linux installs Claude Code at once, a stopped one when
    /// it starts.
    pub(crate) fn want_claude(&self) {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => account.want_claude(),
            Self::Real(account) => account.want_claude(),
        }
    }

    /// Ends what runs of Claude Code and Claude Desktop in the running Linux and takes both out;
    /// with `deletes_records` what they keep in the home folder as well. The account is to lose
    /// Claude once this is done. After a failure some of it may be gone:
    /// [`Self::want_claude`] puts it back.
    pub(crate) async fn remove_claude(&self, deletes_records: bool) -> Result<(), ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => account.remove_claude(deletes_records).await,
            Self::Real(account) => account.remove_claude(deletes_records).await,
        }
    }

    /// How far the installation of the account's Codex is.
    pub(crate) fn codex_install(&self) -> watch::Receiver<cm_instance::CodexInstall> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => account.codex_install(),
            Self::Real(account) => account.codex_install(),
        }
    }

    /// Waits until the account's Codex is installed and its service listens, which this starts;
    /// `instance_not_running` once Linux stops. Never starts Linux.
    pub(crate) async fn codex_ready(&self) -> Result<(), ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => account.codex_ready().await,
            Self::Real(account) => account.codex_ready().await,
        }
    }

    /// The same for a conversation that is about to open in `folder`, as Linux names it.
    pub(crate) async fn codex_ready_in(&self, folder: &str) -> Result<(), ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => account.codex_ready_in(folder).await,
            Self::Real(account) => account.codex_ready_in(folder).await,
        }
    }

    /// A relay of the account's own to its Codex's service, which must listen: one line of JSON
    /// each way for each message of the official server, and a few words of its own
    /// (`docs/codex.md`). It ends with the pipe. An error unless Linux runs; never counts as its
    /// being used.
    pub(crate) async fn codex_relay(&self) -> Result<crate::mcp::GuestPipe, ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => account.codex_relay(),
            Self::Real(account) => account.codex_relay().await,
        }
    }

    /// Ends the service of the account's Codex, which holds memory for as long as it runs, unless
    /// somebody uses it, as `false` says. [`Self::codex_ready`] starts it again.
    pub(crate) async fn rest_codex(&self) -> bool {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => account.rest_codex(),
            Self::Real(account) => account.rest_codex().await,
        }
    }

    /// The account got Codex while its Linux runs, or its installation is to be tried again.
    pub(crate) fn want_codex(&self) {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => account.want_codex(),
            Self::Real(account) => account.want_codex(),
        }
    }

    /// Ends the service of the account's Codex and takes the program out of the running Linux;
    /// with `deletes_records` the person's `~/.codex` as well, but for work trees that still have
    /// files in them.
    pub(crate) async fn remove_codex(&self, deletes_records: bool) -> Result<(), ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => account.remove_codex(deletes_records).await,
            Self::Real(account) => account.remove_codex(deletes_records).await,
        }
    }

    /// The conversations Claude Code has open inside Linux; empty unless Linux runs.
    pub(crate) async fn open_conversations(&self) -> Vec<cm_conversations::Registered> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => account.say_open_conversations().await,
            Self::Real(account) => account.open_conversations().await,
        }
    }

    /// Like [`Self::open_conversations`], but an error when Linux runs and could not say.
    pub(crate) async fn checked_open_conversations(
        &self,
    ) -> Result<Vec<cm_conversations::Registered>, ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => Ok(account.say_open_conversations().await),
            Self::Real(account) => account.checked_open_conversations().await,
        }
    }

    /// Clears the temporary files Claude Code left in Linux for `sessions`, conversations nobody
    /// goes on with, where nothing touched them for `quiet` or uses them. An error unless Linux
    /// is ready; a simulated account has none.
    pub(crate) async fn clear_scratch(
        &self,
        sessions: &[String],
        quiet: std::time::Duration,
    ) -> Result<cm_instance::ClearedScratch, String> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => {
                let _ = (sessions, quiet);
                Ok(cm_instance::ClearedScratch::default())
            }
            Self::Real(account) => account.clear_scratch(sessions, quiet).await,
        }
    }

    /// The Claude Code transcripts on Linux's own disk, newest first, reading only those not in
    /// `known` as they were. A simulated account keeps none.
    pub(crate) async fn list_conversations(
        &self,
        known: &[cm_instance::KnownTranscript],
    ) -> Result<cm_instance::TranscriptListing, ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => {
                let _ = known;
                Ok(cm_instance::TranscriptListing::default())
            }
            Self::Real(account) => account.list_conversations(known).await,
        }
    }

    /// The conversation view inside Linux; `None` unless Linux runs. A simulated account has
    /// none.
    pub(crate) async fn conversation_status(&self) -> Option<cm_instance::ConversationStatus> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => None,
            Self::Real(account) => account.conversation_status().await,
        }
    }

    /// The conversation view as Linux last mounted it, without asking Linux; `None` unless
    /// Linux runs. A simulated account cannot say.
    pub(crate) fn conversation_mount(&self) -> Option<cm_instance::ConversationMount> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => None,
            Self::Real(account) => account.conversation_mount(),
        }
    }

    /// How moving the conversations on Linux's own disk into the view goes, without asking
    /// Linux; `None` unless Linux runs and the view is mounted. A simulated account cannot say.
    pub(crate) fn conversation_move(&self) -> Option<cm_instance::ConversationMove> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => None,
            Self::Real(account) => account.conversation_move(),
        }
    }

    /// Ends the Claude Code processes in Linux that hold conversation `session`.
    pub(crate) async fn stop_conversation(
        &self,
        session: &str,
    ) -> Result<cm_instance::StoppedConversation, ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => Ok(account.end_conversation(session, false)),
            Self::Real(account) => account.stop_conversation(session).await,
        }
    }

    /// Like [`Self::stop_conversation`], but leaves the Claude Code that Claude Desktop runs.
    pub(crate) async fn release_conversation(
        &self,
        session: &str,
    ) -> Result<cm_instance::StoppedConversation, ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => Ok(account.end_conversation(session, true)),
            Self::Real(account) => account.release_conversation(session).await,
        }
    }

    /// Removes what belongs to conversation `session` alone under `~/.claude` in Linux. A
    /// simulated account keeps none.
    pub(crate) async fn remove_conversation_files(
        &self,
        session: &str,
    ) -> Result<cm_instance::RemovedConversationFiles, ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => {
                let _ = session;
                Ok(cm_instance::RemovedConversationFiles::default())
            }
            Self::Real(account) => account.remove_conversation_files(session).await,
        }
    }

    /// Writes a chat message's attached file into Linux, `~/.cache/cm/attachments/<folder>/<name>`,
    /// and answers its absolute path there; `instance_not_running` unless Linux runs, and
    /// `not_enough_disk` when its disk has too little free. A simulated account only remembers
    /// the file.
    pub(crate) async fn save_attachment(
        &self,
        folder: &str,
        name: &str,
        content: Bytes,
    ) -> Result<String, ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => account.save_attachment(folder, name, content),
            Self::Real(account) => account.save_attachment(folder, name, content).await,
        }
    }

    /// `~/.claude/CLAUDE.md` inside Linux, or Codex's `~/.codex/AGENTS.md`;
    /// `instance_not_running` unless Linux runs.
    pub(crate) async fn instructions(
        &self,
        of: Provider,
    ) -> Result<cm_proto::ClaudeInstructions, ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => Err(no_simulated_files()),
            Self::Real(account) => account.instructions(of).await,
        }
    }

    /// Saves that file if it still holds `revision`; `instructions_changed` otherwise.
    pub(crate) async fn save_instructions(
        &self,
        of: Provider,
        content: String,
        revision: Option<String>,
    ) -> Result<cm_proto::ClaudeInstructions, ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => {
                let _ = (content, revision);
                Err(no_simulated_files())
            }
            Self::Real(account) => account.save_instructions(of, content, revision).await,
        }
    }

    /// Makes `keys` the only keys this computer's own `ssh` may sign in to Linux with;
    /// `instance_not_running` unless Linux runs. A simulated account has no SSH server.
    pub(crate) async fn set_local_ssh_keys(&self, keys: &[String]) -> Result<(), ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => {
                let _ = keys;
                Ok(())
            }
            Self::Real(account) => account.set_local_ssh_keys(keys).await,
        }
    }

    /// The monitoring hook's files in Linux and who Claude Code is signed in as;
    /// `instance_not_running` unless Linux runs. A simulated account has no Linux files.
    pub(crate) async fn monitor_hooks_status(
        &self,
    ) -> Result<cm_instance::MonitorHooksStatus, ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => Err(no_simulated_files()),
            Self::Real(account) => account.monitor_hooks_status().await,
        }
    }

    /// Installs the monitoring hook and the managed settings that run it.
    pub(crate) async fn install_monitor_hooks(&self) -> Result<(), ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => Err(no_simulated_files()),
            Self::Real(account) => account.install_monitor_hooks().await,
        }
    }

    /// Removes the monitoring hook, its settings and the event file.
    pub(crate) async fn remove_monitor_hooks(&self) -> Result<(), ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => Err(no_simulated_files()),
            Self::Real(account) => account.remove_monitor_hooks().await,
        }
    }

    /// The receiver plugins Linux has a record of; `instance_not_running` unless Linux runs.
    pub(crate) async fn receiver_plugins(
        &self,
    ) -> Result<Vec<cm_instance::InstalledPlugin>, ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => account.receiver_plugins(),
            Self::Real(account) => account.receiver_plugins().await,
        }
    }

    /// Installs or upgrades a receiver plugin as root in Linux.
    pub(crate) async fn install_receiver_plugin(
        &self,
        plugin: &cm_instance::PluginPackage,
    ) -> Result<cm_instance::InstallOutcome, ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => account.install_receiver_plugin(plugin),
            Self::Real(account) => account.install_receiver_plugin(plugin).await,
        }
    }

    /// Runs a receiver plugin's uninstall script, if any, and deletes the plugin.
    pub(crate) async fn remove_receiver_plugin(
        &self,
        id: uuid::Uuid,
    ) -> Result<cm_instance::RemoveOutcome, ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => account.remove_receiver_plugin(id),
            Self::Real(account) => account.remove_receiver_plugin(id).await,
        }
    }

    /// Writes the renewal reminder `cm` shows in Claude Code, or removes it for `None`.
    pub(crate) async fn set_renewal_reminder(
        &self,
        reminder: Option<&serde_json::Value>,
    ) -> Result<(), ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => {
                let _ = reminder;
                Err(no_simulated_files())
            }
            Self::Real(account) => account.set_renewal_reminder(reminder).await,
        }
    }

    /// Follows the monitoring event file from `from` until the follower ends.
    pub(crate) async fn follow_monitor_events(
        &self,
        from: cm_instance::FollowPosition,
        sink: mpsc::Sender<cm_instance::FollowOutput>,
    ) -> Result<(), ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => {
                let _ = (from, sink);
                Err(no_simulated_files())
            }
            Self::Real(account) => account.follow_monitor_events(from, sink).await,
        }
    }

    /// The real runtime, for the readings of `instance.usage`; a simulated account has none.
    pub(crate) fn real(&self) -> Option<&Arc<real::RealAccount>> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => None,
            Self::Real(account) => Some(account),
        }
    }

    pub(crate) fn sharing(&self) -> Option<&SharingHandle> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => None,
            Self::Real(account) => Some(account.sharing()),
        }
    }

    /// Lets Linux reach the LAN directly, or stops it, at once. A simulated account has no
    /// network.
    pub(crate) fn set_lan_access(&self, enabled: bool) {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => {
                let _ = enabled;
            }
            Self::Real(account) => account.set_lan_access(enabled),
        }
    }

    /// Tells a running Linux where builds now run; a stopped one reads it at its next start.
    pub(crate) fn set_build_place(&self, place: cm_model::BuildPlace) {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => {
                let _ = place;
            }
            Self::Real(account) => account.set_build_place(place),
        }
    }

    /// Applies new proxy settings at once if Linux runs; otherwise the next start reads them.
    pub(crate) async fn proxy_changed(&self, instance: &Instance) {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => {}
            Self::Real(account) => account.proxy_changed(instance).await,
        }
    }

    /// What the account's Linux has exchanged through its gateway so far. A simulated account
    /// has no network and reports nothing ever moving.
    pub(crate) fn traffic(&self) -> cm_netstack::Traffic {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => cm_netstack::Traffic::default(),
            Self::Real(account) => account.net().traffic(),
        }
    }

    /// Keeps the account from stopping when idle until dropped.
    pub(crate) fn hold(&self) -> Option<cm_instance::ActivityGuard> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => None,
            Self::Real(account) => Some(account.hold()),
        }
    }

    /// The Claude account Linux was last read to be signed in with, and its plan. A
    /// simulated account has no Linux to read.
    pub(crate) fn last_signed_in(&self) -> Option<cm_instance::SignedInAccount> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => None,
            Self::Real(account) => account.last_signed_in(),
        }
    }

    /// The MCP connections the account's conversations hold open now; a simulated account
    /// has none.
    pub(crate) fn mcp_connections(&self) -> usize {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => 0,
            Self::Real(account) => account.mcp_connections(),
        }
    }

    /// The account's way to the MCP servers of this computer; a simulated account has none.
    pub(crate) fn mcp_bridge(&self) -> Option<Arc<crate::mcp::AccountBridge>> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => None,
            Self::Real(account) => Some(account.mcp_bridge()),
        }
    }

    /// Reads the account's two sign-ins of Claude Code now, and tells whoever shows them.
    pub(crate) async fn read_engines(&self) -> Result<cm_proto::ClaudeEngines, ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => account.read_engines(),
            Self::Real(account) => account
                .read_engines()
                .await
                .map_err(|error| crate::engines::launch::failed(&error)),
        }
    }

    /// Where `engine`'s account is or would be signed in, as Linux says now.
    pub(crate) async fn engine_place(
        &self,
        engine: cm_proto::ClaudeEngine,
    ) -> Result<(cm_instance::EnginePlace, cm_proto::ClaudeEngines), ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => account.engine_place(engine),
            Self::Real(account) => account.engine_place(engine).await,
        }
    }

    /// Whom Claude Code says it is signed in as in `place`.
    pub(crate) async fn engine_signed_in(
        &self,
        place: cm_instance::EnginePlace,
    ) -> Result<cm_instance::SignedInPlace, ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => Ok(account.engine_signed_in(place)),
            Self::Real(account) => account.engine_signed_in(place).await,
        }
    }

    /// `claude auth logout` in `place`.
    pub(crate) async fn engine_sign_out(
        &self,
        place: cm_instance::EnginePlace,
    ) -> Result<(), ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(account) => {
                account.engine_sign_out(place);
                Ok(())
            }
            Self::Real(account) => account.engine_sign_out(place).await,
        }
    }

    /// `claude` signing in, in a terminal nobody sees; the pages it asks for are `session`'s.
    pub(crate) async fn open_sign_in(
        &self,
        place: cm_instance::EnginePlace,
        args: Vec<String>,
        session: SessionId,
    ) -> Result<SessionIo, ApiError> {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => {
                let _ = (place, args, session);
                Err(no_simulated_files())
            }
            Self::Real(account) => account.open_sign_in(place, args, session).await,
        }
    }

    /// Reads which Claude account Linux is signed in with, after a sign-in may have changed it.
    pub(crate) fn refresh_signed_in(&self, attempts: u32) {
        match self {
            #[cfg(all(feature = "fake", unix))]
            Self::Fake(_) => {}
            Self::Real(account) => account.refresh_signed_in(attempts),
        }
    }
}

#[cfg(all(feature = "fake", unix))]
fn no_simulated_files() -> ApiError {
    ApiError::new(
        ErrorCode::GuestUnreachable,
        "the simulated runtime has no Linux files",
    )
}

#[cfg(test)]
mod tests {
    use std::io;

    use cm_platform::HypervisorStatus;

    use super::*;

    #[test]
    fn a_working_hypervisor_is_never_blamed() {
        let unexpected = || -> HypervisorStatus { panic!("the hypervisor worked at startup") };
        assert_eq!(
            NoRuntime::Verification("verification failed".into()).reason(unexpected),
            "runtime_verification_failed"
        );
        assert_eq!(NoRuntime::Failed.reason(unexpected), "runtime_failed");
        for cause in [NoRuntime::Hypervisor, NoRuntime::NotChosen] {
            assert_eq!(cause.reason(|| HypervisorStatus::Ready), "runtime_failed");
        }
    }

    #[test]
    fn a_missing_hypervisor_says_what_would_fix_it() {
        let reason = |status| NoRuntime::Hypervisor.reason(|| status);
        assert_eq!(reason(HypervisorStatus::FeatureOff), "feature_off");
        assert_eq!(reason(HypervisorStatus::RestartPending), "restart_pending");
        assert_eq!(reason(HypervisorStatus::NotRunning), "not_running");
        let unknown = HypervisorStatus::Unknown(io::Error::other("failed"));
        assert_eq!(reason(unknown), "unknown");
    }

    #[test]
    fn only_windows_errors_carry_a_reason() {
        let error = NoRuntime::Verification("verification failed".into()).error();
        assert_eq!(error.code, ErrorCode::VirtualizationUnavailable);
        assert_eq!(error.message, "this build cannot run accounts");
        let expected = cfg!(windows).then_some("runtime_verification_failed");
        assert_eq!(error.param("reason"), expected);
    }

    #[test]
    fn verification_details_are_only_in_windows_errors() {
        let detail = "read Linux assets: EOF while parsing a value at line 1 column 0";
        let cause = NoRuntime::Verification(detail.into());
        let windows = cause.error_for_platform(true);
        assert_eq!(windows.param("reason"), Some("runtime_verification_failed"));
        assert_eq!(windows.param("detail"), Some(detail));
        let mac = cause.error_for_platform(false);
        assert_eq!(mac.param("reason"), None);
        assert_eq!(mac.param("detail"), None);
        assert_eq!(mac.code, windows.code);
        assert_eq!(mac.message, windows.message);
    }
}
