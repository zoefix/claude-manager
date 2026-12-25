//! Runs one account: its VM, network gateway, guest access, and lifecycle.
//!
//! [`InstanceRuntime`] composes `cm-vm` (the VM), `cm-netstack` (the only
//! network path, through the account's SOCKS5 proxy) and `cm-guest` (SSH over
//! vsock). See `docs/instance.md`.

mod account;
mod account_copy;
mod activity;
mod archive_export;
mod attachments;
mod boot;
mod boot_limit;
mod builds;
mod claude_code;
mod claude_instructions;
mod clock;
mod cloud_init;
mod codex;
mod cold_cache;
mod connect;
mod conversation_dirs;
mod conversation_files;
mod conversation_list;
mod conversation_move;
mod conversation_status;
mod create;
mod desktop;
mod disk_identity;
mod disk_location;
mod engine_place;
mod environment;
mod error;
mod exit_ip;
mod exit_watch;
mod folder_checks;
mod folder_looks;
#[cfg_attr(windows, path = "windows/folder_rules.rs")]
mod folder_rules;
mod free_page_reporting;
mod geolocation;
mod guest_browser;
mod guest_path;
mod guest_queries;
mod hidden_folders;
mod host_sessions;
mod hostname;
mod idle;
mod install;
mod install_watch;
mod instance_dir;
mod kept_stopped;
mod late_folders;
mod lifecycle;
mod linux_usage;
mod local_ssh_keys;
mod machine;
mod memory_trim;
mod monitor_hooks;
mod open_conversations;
mod own_conversations;
mod packages;
mod prepare;
mod progress;
#[cfg_attr(windows, path = "windows/project_path.rs")]
mod project_path;
mod provision;
mod receiver_plugins;
mod runtime;
mod scratch;
mod session;
mod shared_git;
mod shares;
mod spec;
mod state;
mod store;
#[cfg(feature = "test-util")]
pub mod testing;
mod upkeep;
mod usage;

pub use account::{
    ClaudePlan, CliLogin, EnginePlace, EngineStanding, Engines, PlaceSignIn, SignInOrganization,
    SignIns, SignedInAccount,
};
pub use account_copy::{preserve_copied_network_identity, recorded_network_mac};
pub use activity::{ActivityCounts, ActivityGuard};
pub use archive_export::{
    ExportFound, ExportGate, ExportPhase, ExportProgress, ExportedDisk, clear_worker_leftovers,
    export_found_damaged_disk, export_space_needed,
};
pub use attachments::{FOLDER as ATTACHMENTS_FOLDER, space_needed as attachment_space_needed};
pub use builds::{SHELL_PREFIX as BUILD_SHELL_PREFIX, session_settings as build_guard_settings};
pub use claude_code::ClaudeCodeState;
pub use claude_instructions::{Instructions, MAX_INSTRUCTIONS_BYTES};
pub use clock::{HostClockWatch, HostResumed};
pub use cm_guest::assets::{MCP_ACCOUNT, MCP_BRIDGE, MCP_FILES, MCP_REGISTRATION, SESSION_SYNC};
pub use cm_guest::{
    ClipboardWrite, ExitStatus, MAX_CLIPBOARD_TEXT, Pty, SessionEvent, SessionInput, Signal,
};
pub use cm_netstack::{
    ConnectError, LookupError, NetStack, ProxyAuth, ProxyConfig, ProxyHealth, ProxyKind,
};
pub use codex::{CodexError, CodexInstall};
pub use conversation_files::{RemovedConversationFiles, StoppedConversation};
pub use conversation_list::{
    KnownTranscript, ListedTranscript, MAX_LISTED_TRANSCRIPTS, TranscriptFile, TranscriptListing,
};
pub use conversation_status::{
    ConversationLayout, ConversationMount, ConversationMove, ConversationStatus, MigrationReport,
    MountProblem, MountProblemKind,
};
pub use desktop::{
    ChatConfigState, ChromeError, DESKTOP_ACCOUNT_HOOK, DESKTOP_CHAT_PREFIX, DesktopAssets,
    DesktopButtons, DesktopError, DesktopPlugin, DesktopPreparation, DesktopPrepared,
    DesktopProgress, DesktopSession, PluginProblem,
};
pub use disk_identity::initialize_disk_identity;
pub use disk_location::DiskLocation;
pub use engine_place::{OWN_IS_A_LINK, ReadyPlace, SignedInPlace, TAKEN};
pub use error::InstanceError;
pub use exit_ip::{
    ExitIp, ExitIpError, ExitIpService, ExitIpSource, check_claude_exit_with, check_exit_ip,
    check_exit_ip_with,
};
pub use exit_watch::{ExitWatch, Exits};
pub use geolocation::{
    GeocodedPlace, GeolocationError, GeolocationService, IpLocation, proxy_cache_key,
};
pub use guest_path::{guest_path, host_path};
pub use host_sessions::{HostSessionSync, HostSessionSyncReport, host_session_directory};
pub use install::{FileProgress, InstallProgress};
pub use instance_dir::InstanceDir;
pub use kept_stopped::KeptStopped;
pub use linux_usage::LinuxUsage;
pub use local_ssh_keys::{
    GuestSshIdentity, LocalSshKeysError, MAX_LOCAL_SSH_KEYS, PublicKeyProblem,
    recorded_ssh_identity,
};
pub use monitor_hooks::{
    ClaudeSignIn, FollowOutput, FollowPosition, HookEvent, HookKind, HookLine, LineSource,
    MonitorHooksStatus, MonitorHooksVersion, MonitorLine, RefusalLine, RefusalSignal, RootFile,
    SessionAccount, UsageLimit, UsageLine,
};
pub use packages::{OfflinePackages, PackagesError};
pub use project_path::Rejection;
pub use receiver_plugins::{
    InstallOutcome, InstalledPlugin, PluginPackage, PluginState, RemoveOutcome,
};
pub use runtime::InstanceRuntime;
pub use scratch::ClearedScratch;
pub use session::{SessionCommand, SessionHandle, SessionId, SessionImageInput, SessionRequest};
pub use shares::conversation_folder;
pub use spec::{
    DataPaths, Deps, FolderIdentity, HostAccount, InstanceSpec, Project, Resources, SessionSharing,
    StopMode,
};
pub use state::{
    BootPhase, Failure, FailureKind, InstanceEvent, InstanceState, LogSource, ProvisionStep,
    Provisioning, StopCause,
};
pub use usage::MachineUsage;
