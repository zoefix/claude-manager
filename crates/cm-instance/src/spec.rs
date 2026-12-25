//! What the daemon tells a runtime: the account's settings and the host services it uses.

#[cfg(unix)]
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
#[cfg(unix)]
use std::time::{SystemTime, UNIX_EPOCH};

use cm_model::HardwareProfile;
use cm_netstack::ProxyConfig;
use cm_vm::Hypervisor;
use cm_vm::image::ImageCache;
use uuid::Uuid;

use crate::clock::HostClockWatch;
use crate::disk_location::DiskLocation;
use crate::error::InstanceError;

/// One account's settings.
#[derive(Debug, Clone)]
pub struct InstanceSpec {
    pub id: Uuid,
    pub resources: Resources,
    pub locale: String,
    pub timezone: String,
    /// `None` until the account has a proxy: the gateway then has no upstream at all and
    /// Linux does not start (`InstanceError::NoProxy`).
    pub proxy: Option<ProxyConfig>,
    /// Whether Linux may reach private (LAN) addresses directly from this computer; it can
    /// change while Linux runs (`InstanceRuntime::set_lan_access`).
    pub lan_access: bool,
    /// Where its builds run; it can change while Linux runs
    /// (`InstanceRuntime::set_build_place`).
    pub build_place: cm_model::BuildPlace,
    /// Whether the account has Claude, and whether it has Codex; one of the two at least.
    pub has_claude: bool,
    pub has_codex: bool,
    /// The Claude Code release Linux is held to, with Claude Code's own updates off; `None`
    /// follows the latest. A change applies at the next boot
    /// (`InstanceRuntime::set_claude_version`).
    pub claude_version: Option<cm_model::ClaudeVersion>,
    /// Whether Linux's web browser is a Google Chrome of its own.
    pub guest_browser: bool,
    /// The machine this account's Linux is told it runs on; fixed when it was created.
    pub hardware: HardwareProfile,
    pub projects: Vec<Project>,
    pub session_sharing: SessionSharing,
    /// Graceful stop after this many minutes without sessions; 0 never stops.
    pub idle_minutes: u32,
    /// Mac folders never shared, nor anything inside or above them, besides the built-in
    /// list: e.g. where the daemon installs the `claudeN` commands.
    pub protected_paths: Vec<PathBuf>,
    /// Every folder that holds accounts' Linux disks, this account's or not, protected in the
    /// same way. Canonical already, so never resolved: its disk may be asleep or away. The list
    /// can change at any time (`InstanceRuntime::set_disk_roots`).
    pub disk_roots: Vec<PathBuf>,
    /// The one that holds this account's disk, `None` for the data folder; it can change while
    /// Linux is stopped (`InstanceRuntime::set_disk_location`).
    pub disk_location: Option<DiskLocation>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resources {
    pub cpus: u32,
    pub memory_mib: u64,
    /// Only used when the disk is created; disks never shrink or rebase.
    pub disk_bytes: u64,
}

impl Default for Resources {
    fn default() -> Self {
        Self {
            cpus: 4,
            memory_mib: 4096,
            disk_bytes: cm_vm::disk::DEFAULT_DISK_SIZE,
        }
    }
}

/// A Mac folder shared with the account, mounted at the same path inside Linux.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    /// Canonical path, exactly as the daemon resolved it; it is checked but never
    /// re-resolved here, so a folder later replaced by a symbolic link is refused.
    pub path: PathBuf,
    /// Read-only for this account: the VM's share and the bind inside Linux both are.
    pub read_only: bool,
    /// What was at `path` when the folder was chosen.
    pub identity: FolderIdentity,
}

/// Which folder a path referred to, so a folder replaced under the same name is noticed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FolderIdentity {
    /// Inode number.
    pub file_id: u64,
    /// Creation time in nanoseconds since the Unix epoch; 0 on volumes without
    /// creation times, which are then compared by inode alone.
    pub birth_ns: i64,
}

impl FolderIdentity {
    #[cfg(windows)]
    pub fn of(path: &Path) -> io::Result<Self> {
        let found = cm_platform::inspect_folder(path).map_err(io::Error::other)?;
        Ok(Self {
            file_id: found.identity.file_id,
            birth_ns: found.identity.birth_ns,
        })
    }

    /// Blocks. The identity of what `path` currently names (following links).
    #[cfg(unix)]
    pub fn of(path: &Path) -> io::Result<Self> {
        Self::of_file(&File::open(path)?)
    }

    #[cfg(unix)]
    pub(crate) fn of_file(file: &File) -> io::Result<Self> {
        let metadata = file.metadata()?;
        Ok(Self {
            file_id: cm_platform::file_identity(file)?.1,
            birth_ns: metadata.created().map_or(0, nanos_since_epoch),
        })
    }

    /// Whether `found` is the same folder as `self` (the one that was chosen).
    pub(crate) fn matches(&self, found: &Self) -> bool {
        self.file_id == found.file_id && (self.birth_ns == 0 || self.birth_ns == found.birth_ns)
    }
}

#[cfg(unix)]
fn nanos_since_epoch(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_nanos()).unwrap_or(i64::MAX),
        Err(before) => i64::try_from(before.duration().as_nanos()).map_or(i64::MIN, |nanos| -nanos),
    }
}

/// Where `~/.claude/projects` inside Linux points.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SessionSharing {
    /// Conversations stay inside this account's disk.
    #[default]
    Off,
    /// The pool shared by all accounts ([`DataPaths::conversations`]).
    Instances,
    /// The Mac's own Claude Code conversations ([`DataPaths::mac_conversations`]).
    WithMac,
    /// Only this account's authorized shared-project host conversations.
    HostProjects(Uuid),
    /// The account's conversation view (`docs/conversation-sync.md`): its own projects, with
    /// those of its shared folders live from this computer's conversation library.
    Conversations(Uuid),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopMode {
    /// Power off from inside Linux, then ACPI, then force.
    Graceful,
    Force,
}

/// Host services shared by every runtime in the daemon.
pub struct Deps {
    pub hypervisor: Arc<dyn Hypervisor>,
    pub images: Arc<ImageCache>,
    pub paths: DataPaths,
    pub account: HostAccount,
    /// Sleep/wake detector; `None` leaves resume handling to explicit `host_resumed` calls.
    pub clock: Option<HostClockWatch>,
    /// The Debian packages that ship with the app; `None` installs them from Debian.
    pub packages: Option<crate::OfflinePackages>,
}

impl std::fmt::Debug for Deps {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Deps")
            .field("paths", &self.paths)
            .field("account", &self.account)
            .finish_non_exhaustive()
    }
}

/// Host-side locations a runtime reads and writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataPaths {
    /// Each account lives in `<instances>/<id>/`.
    pub instances: PathBuf,
    /// Conversation pool shared between accounts (`<data>/conversations`).
    pub conversations: PathBuf,
    /// The Mac's own conversations (`~/.claude/projects`): the conversation library.
    pub mac_conversations: PathBuf,
}

impl DataPaths {
    /// The account's own projects in its conversation view.
    pub fn private_conversations(&self, id: Uuid) -> PathBuf {
        self.instances.join(id.to_string()).join("conversations")
    }

    /// What the account's own project folders held when their conversations went to the library:
    /// kept, and not used by anything.
    pub fn merged_conversations(&self, id: Uuid) -> PathBuf {
        self.instances
            .join(id.to_string())
            .join("conversations-merged")
    }

    /// Where the conversations an account starts in the library are recorded.
    pub fn conversation_origins(&self, id: Uuid) -> PathBuf {
        self.instances
            .join(id.to_string())
            .join("conversation-origins.jsonl")
    }
}

/// The Mac account the Linux user mirrors (name, ids and home path).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostAccount {
    pub name: String,
    pub uid: u32,
    pub gid: u32,
    pub home: PathBuf,
}

impl HostAccount {
    #[cfg(windows)]
    pub fn current() -> Result<Self, InstanceError> {
        let home = cm_platform::user_home_dir()
            .map_err(InstanceError::io("looking up the Windows account"))?;
        let name = home
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .ok_or(InstanceError::UnknownHostAccount)?
            .to_owned();
        // Windows SIDs are not POSIX ids. The isolated Linux account uses regular guest ids.
        Ok(Self {
            name,
            uid: 1000,
            gid: 1000,
            home,
        })
    }

    /// The account this process runs as.
    #[cfg(unix)]
    pub fn current() -> Result<Self, InstanceError> {
        let user = nix::unistd::User::from_uid(nix::unistd::getuid())
            .map_err(|errno| InstanceError::io("looking up the Mac account")(errno.into()))?
            .ok_or(InstanceError::UnknownHostAccount)?;
        Ok(Self {
            name: user.name,
            uid: user.uid.as_raw(),
            gid: user.gid.as_raw(),
            home: user.dir,
        })
    }
}
