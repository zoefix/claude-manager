//! The scripts the fake guest recognises, and what it answers to each.

use std::time::Duration;

use uuid::Uuid;

use super::fake_codex::variables;
use super::fake_guest::GuestOs;
use crate::{InstalledPlugin, PluginState};

const MOUNTINFO: &str = "22 1 254:1 / / rw,relatime shared:1 - ext4 /dev/vda1 rw\n";
pub(super) const STEP_DELAY: Duration = Duration::from_millis(30);
/// A fake follower prints what the event file holds, then ends after this.
const FOLLOW_PAUSE: Duration = Duration::from_millis(200);
/// The fake event file's inode.
const EVENTS_INODE: u64 = 1;

pub(super) struct Reply {
    pub stdout: String,
    pub stderr: String,
    pub code: u32,
    pub powers_off: bool,
    /// Long steps take a moment, so their state is observable.
    pub delay: Duration,
    /// After `delay` the connection goes, before the exit status.
    pub loses_connection: bool,
}

impl Reply {
    pub(super) fn ok(stdout: impl Into<String>) -> Self {
        Self {
            stdout: stdout.into(),
            stderr: String::new(),
            code: 0,
            powers_off: false,
            delay: Duration::ZERO,
            loses_connection: false,
        }
    }

    pub(super) fn code(code: u32) -> Self {
        Self {
            code,
            ..Self::ok("")
        }
    }
}

/// Every script cm-instance sends, how to recognise it, and whether it must run as root.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Script {
    AssetsVersion,
    AssetsInstall,
    Mountinfo,
    MountPlan,
    Clock,
    MarkerCheck,
    MarkerCheckWithoutClaude,
    CloudInitFollow,
    CloudInitStatus,
    SystemRepair,
    AptSources,
    MissingPackages,
    BundledPackages,
    NetworkPackages,
    Environment,
    Timezone,
    Hostname,
    Builds,
    SharedGit,
    ClaudePin,
    ClaudeDownloads,
    ClaudeRemove,
    Verify,
    Marker,
    MarkerWithoutClaude,
    Poweroff,
    SignedIn,
    LocalSshKeys,
    MonitorStatus,
    MonitorInstall,
    MonitorRemove,
    MonitorClear,
    MonitorRenewal,
    MonitorFollow,
    DesktopAccountWatch,
    SignIns,
    EnginePlace,
    PluginStatus,
    PluginInstall,
    PluginRemove,
    CacheTrim,
    ReportingOn,
    ReportingOff,
    LoadAverage,
    Usage,
    Upkeep,
    ArchiveCopier,
    ConversationsMoved,
    ConversationReport,
    OpenConversations,
    ListConversations,
    ClearScratch,
    BrowserWire,
    BrowserUnwire,
    BrowserLeftover,
    BrowserStatus,
    BrowserInstall,
    BrowserUpdate,
    DesktopStatus,
    DesktopInstall,
    DesktopUpdate,
    DesktopRemove,
    DesktopPurge,
    AptStop,
    DiskIdentity,
}

/// Words only the disk initializer has, which brings `cm_disk_boot.py` along.
const DISK_IDENTITY_SCRIPT: &str = "cm_disk_boot = types.ModuleType(";
/// Words only `conversation.py`, `list.py` and `clear.py` have.
const CONVERSATION_SCRIPT: &str = "def show_open():";
const LIST_SCRIPT: &str = "def known_transcripts():";
const SCRATCH_SCRIPT: &str = "def folders_in(base, uid):";
const CLAUDE_REMOVE: &str = "# cm-claude-code: remove\n";

impl Script {
    fn recognise(script: &str) -> Option<Self> {
        // First: they mention other scripts' words. Only `open` of `conversation.py` is faked.
        if script.contains(DISK_IDENTITY_SCRIPT) {
            return Some(Self::DiskIdentity);
        }
        if script.contains(CONVERSATION_SCRIPT) {
            return script
                .trim_end()
                .ends_with(" open")
                .then_some(Self::OpenConversations);
        }
        if script.contains(LIST_SCRIPT) {
            return Some(Self::ListConversations);
        }
        if script.contains(SCRATCH_SCRIPT) {
            return Some(Self::ClearScratch);
        }
        let kinds = [
            // First: the helpers' sources mention other scripts' words.
            (Self::ArchiveCopier, ARCHIVE_CONFIG_START),
            (Self::BrowserWire, "# cm-browser: wire\n"),
            // Before `BrowserUnwire`, whose script it contains.
            (Self::BrowserLeftover, "# cm-browser: leftover\n"),
            (Self::BrowserUnwire, "# cm-browser: unwire\n"),
            (Self::BrowserStatus, "# cm-browser: status\n"),
            (Self::BrowserInstall, "# cm-browser: install\n"),
            (Self::BrowserUpdate, "# cm-browser: update\n"),
            (Self::DesktopStatus, "# cm-desktop: status\n"),
            (Self::DesktopInstall, "# cm-desktop: install\n"),
            (Self::DesktopUpdate, "# cm-desktop: update\n"),
            (Self::DesktopRemove, "# cm-desktop: remove\n"),
            (Self::DesktopPurge, "# cm-desktop: purge\n"),
            (Self::AptStop, "# cm-desktop: stop\n"),
            (Self::PluginStatus, "# cm-plugins: status\n"),
            (Self::PluginInstall, "# cm-plugins: install\n"),
            (Self::PluginRemove, "# cm-plugins: remove\n"),
            (Self::MonitorStatus, "# cm-monitor: status\n"),
            (Self::MonitorInstall, "# cm-monitor: install\n"),
            (Self::MonitorRemove, "# cm-monitor: remove\n"),
            (Self::MonitorClear, "# cm-monitor: clear\n"),
            (Self::MonitorRenewal, "# cm-monitor: renewal\n"),
            (Self::MonitorFollow, "# cm-monitor: follow\n"),
            (Self::DesktopAccountWatch, "# cm-desktop-account: watch\n"),
            (Self::SignIns, "# cm-engines: read\n"),
            (Self::EnginePlace, "# cm-engines: place\n"),
            (Self::Builds, "# cm-builds: install\n"),
            (Self::SharedGit, "# cm-shared-git: install\n"),
            (Self::ClaudePin, "# cm-claude-code: pin\n"),
            (Self::ClaudeDownloads, "# cm-claude-code: downloads\n"),
            (Self::ClaudeRemove, CLAUDE_REMOVE),
            (Self::AptSources, "# cm-packages: sources\n"),
            (Self::MissingPackages, "# cm-packages: missing\n"),
            (Self::BundledPackages, "# cm-packages: offline\n"),
            (Self::NetworkPackages, "# cm-packages: network\n"),
            (Self::AssetsVersion, "cat /etc/cm/assets-version"),
            (Self::AssetsInstall, "CM_ASSET_END_OF_FILE"),
            (Self::Mountinfo, "cat /proc/self/mountinfo"),
            (Self::MountPlan, "cm_bind() {"),
            // After `MountPlan`, which names the report too.
            (Self::ConversationsMoved, "# cm-conversations: moved\n"),
            (
                Self::ConversationReport,
                cm_guest::mounts::CONVERSATIONS_MIGRATION_REPORT,
            ),
            (Self::Clock, "date -u -s @"),
            // Before `MarkerCheck`, and `MarkerWithoutClaude` before `Marker`: these name a
            // file whose name begins as theirs.
            (
                Self::MarkerCheckWithoutClaude,
                "test -f /var/lib/cm/provisioned-without-claude",
            ),
            (Self::MarkerCheck, "test -f /var/lib/cm/provisioned"),
            (Self::CloudInitFollow, "cloud-init status --wait"),
            (Self::CloudInitStatus, "cloud-init status --format=json"),
            (Self::SystemRepair, "usermod -aG"),
            (Self::Environment, "timedatectl set-timezone"),
            (Self::Timezone, "# cm-environment: time zone\n"),
            (Self::Hostname, "hostnamectl set-hostname"),
            // Before `Verify`: reading the sign-in also asks `claude --version`.
            (Self::SignedIn, "oauthAccount"),
            (Self::Verify, "claude\" --version"),
            (
                Self::MarkerWithoutClaude,
                "> /var/lib/cm/provisioned-without-claude",
            ),
            (Self::Marker, "> /var/lib/cm/provisioned"),
            (Self::Poweroff, "systemctl --no-block poweroff"),
            (Self::LocalSshKeys, "cm-local-access"),
            (Self::CacheTrim, "/sys/fs/cgroup/memory.reclaim"),
            (Self::ReportingOn, "# cm-memory: reporting on\n"),
            (Self::ReportingOff, "# cm-memory: reporting off\n"),
            (Self::LoadAverage, "cat /proc/loadavg"),
            (Self::Usage, "# cm-usage\n"),
            (Self::Upkeep, "# cm-upkeep\n"),
        ];
        kinds
            .into_iter()
            .find(|(_, needle)| script.contains(needle))
            .map(|(kind, _)| kind)
    }

    fn needs_root(self) -> bool {
        !matches!(
            self,
            Self::AssetsVersion
                | Self::LoadAverage
                | Self::Timezone
                | Self::Usage
                | Self::Mountinfo
                | Self::MarkerCheck
                | Self::MarkerCheckWithoutClaude
                | Self::MissingPackages
                | Self::Verify
                | Self::ClaudeDownloads
                | Self::SignedIn
                | Self::LocalSshKeys
                | Self::MonitorStatus
                | Self::MonitorClear
                | Self::MonitorRenewal
                | Self::MonitorFollow
                | Self::DesktopAccountWatch
                | Self::ConversationsMoved
                | Self::ConversationReport
                | Self::OpenConversations
                | Self::ListConversations
                | Self::SignIns
                | Self::EnginePlace
                | Self::BrowserStatus
                | Self::DesktopStatus
        )
    }
}

/// What the `authorized_keys` helper reads from its stdin.
#[derive(serde::Deserialize)]
struct LocalSshKeysRequest {
    keys: Vec<String>,
}

/// What the guest answers to `script` (with `input` on its stdin), recording it in `os`.
pub(super) fn respond(
    os: &mut GuestOs,
    script: &str,
    input: &[u8],
    is_root: bool,
    is_stuck: bool,
) -> Reply {
    os.scripts.push(script.to_owned());
    answer(os, script, input, is_root, is_stuck)
}

/// [`respond`] without recording the script: the query helper answers without running it.
pub(super) fn answer(
    os: &mut GuestOs,
    script: &str,
    input: &[u8],
    is_root: bool,
    is_stuck: bool,
) -> Reply {
    if let Some(reply) = super::fake_codex::answer(os, script, is_root) {
        return reply;
    }
    let Some(kind) = Script::recognise(script) else {
        return Reply {
            stderr: "fake guest: unknown script\n".into(),
            ..Reply::code(1)
        };
    };
    if kind.needs_root() != is_root {
        return Reply {
            stderr: format!(
                "fake guest: {kind:?} must run as root: {}\n",
                kind.needs_root()
            ),
            ..Reply::code(99)
        };
    }
    match kind {
        Script::AssetsVersion => Reply::ok(if os.assets_installed {
            format!("{}\n", cm_guest::assets::ASSETS_VERSION)
        } else {
            String::new()
        }),
        Script::AssetsInstall => {
            os.assets_installed = true;
            Reply::ok("")
        }
        Script::Mountinfo => Reply::ok(MOUNTINFO),
        Script::MarkerCheck => Reply::code(if os.provisioned { 0 } else { 1 }),
        Script::MarkerCheckWithoutClaude => {
            Reply::code(if os.provisioned_without_claude { 0 } else { 1 })
        }
        Script::CloudInitFollow => {
            Reply::ok("Cloud-init v. 25.1.4 running 'init'\nCloud-init v. 25.1.4 finished\n")
        }
        Script::CloudInitStatus => {
            Reply::ok(r#"{"status": "done", "extended_status": "done", "errors": []}"#)
        }
        Script::AptSources if os.sources_rewritten => Reply::ok(""),
        Script::AptSources => {
            os.sources_rewritten = true;
            Reply::ok(
                "apt sources: no more source package indexes in /etc/apt/sources.list.d/debian.sources\n",
            )
        }
        Script::MissingPackages if os.packages_installed => Reply::ok(""),
        Script::MissingPackages => Reply::ok("git\nncurses-term\n"),
        Script::BundledPackages => {
            os.uploads.push(input.len());
            // A tar archive: 512-byte blocks.
            if input.is_empty() || !input.len().is_multiple_of(512) || os.bundled_failures > 0 {
                os.bundled_failures = os.bundled_failures.saturating_sub(1);
                return Reply {
                    stderr: "E: Unmet dependencies. Try 'apt --fix-broken install'\n".into(),
                    ..Reply::code(100)
                };
            }
            os.packages_installed = true;
            Reply {
                delay: STEP_DELAY,
                ..Reply::ok("installing from the packages that ship with Claude Manager: git\n")
            }
        }
        Script::NetworkPackages if os.package_failures > 0 => {
            os.package_failures -= 1;
            Reply {
                stderr: "E: Unable to fetch some archives\n".into(),
                ..Reply::code(100)
            }
        }
        Script::NetworkPackages => {
            os.packages_installed = true;
            Reply {
                delay: STEP_DELAY.max(os.network_install_time),
                ..Reply::ok(
                    "Reading package lists...\ncm-download-size 1000\ndlstatus:1:50.0:Retrieving file 1 of 2\nSetting up git\n",
                )
            }
        }
        Script::Hostname => {
            let name = script
                .lines()
                .find_map(|line| line.strip_prefix("name="))
                .map(|quoted| quoted.trim_matches('\'').to_owned());
            os.hostname = name.clone();
            Reply::ok(format!(
                "{}
",
                name.unwrap_or_default()
            ))
        }
        Script::Environment => {
            let value = |name: &str| {
                script
                    .lines()
                    .find_map(|line| line.strip_prefix(&format!("{name}=")))
                    .map(|quoted| quoted.trim_matches('\'').to_owned())
                    .unwrap_or_default()
            };
            os.environment = Some((value("zone"), value("locale")));
            let is_failing = os.timezone_failures > 0;
            if is_failing {
                os.timezone_failures -= 1;
            } else if os.environment_exit != 3 {
                os.timezone = Some(value("zone"));
            }
            Reply {
                delay: os.environment_delay,
                stderr: if is_failing {
                    "Failed to set time zone: Connection timed out\n".into()
                } else {
                    String::new()
                },
                ..Reply::code(if is_failing { 1 } else { os.environment_exit })
            }
        }
        Script::Timezone => {
            let asked = script.lines().find_map(|line| line.strip_prefix("zone="));
            let is_so = asked.map(|quoted| quoted.trim_matches('\'')) == os.timezone.as_deref();
            Reply::code(if is_so { 0 } else { 1 })
        }
        Script::Builds if os.build_install_failures > 0 => {
            os.build_install_failures -= 1;
            Reply {
                stderr: "OSError: [Errno 28] No space left on device\n".into(),
                ..Reply::code(1)
            }
        }
        Script::Builds => match serde_json::from_slice::<BuildsRequest>(input) {
            Ok(request) => {
                os.build_place = Some(request.place);
                Reply::ok("{\"changed\": []}\n")
            }
            Err(_) => Reply {
                stderr: "refused: place\n".into(),
                ..Reply::code(2)
            },
        },
        Script::SharedGit => Reply::ok("{\"changed\": []}\n"),
        Script::Verify => Reply::ok(format!(
            "{} (Claude Code)\n",
            os.claude_version.as_deref().unwrap_or("2.1.999")
        )),
        Script::ClaudeDownloads => Reply::ok(""),
        Script::ClaudePin => {
            let wanted = script
                .lines()
                .find_map(|line| line.strip_prefix("want="))
                .map(|value| value.trim_matches('\''))
                .unwrap_or_default();
            os.claude_pin = (!wanted.is_empty()).then(|| wanted.to_owned());
            Reply::ok("")
        }
        Script::ClaudeRemove => claude_remove(os, script),
        Script::SignedIn => Reply::ok(signed_in(os)),
        Script::LocalSshKeys => match serde_json::from_slice::<LocalSshKeysRequest>(input) {
            Ok(request) => {
                os.local_ssh_keys = Some(request.keys);
                Reply::ok("{\"state\":\"saved\"}\n")
            }
            Err(_) => Reply {
                stderr: "authorized keys failed: ValueError\n".into(),
                ..Reply::code(1)
            },
        },
        Script::MonitorStatus => Reply::ok(monitor_status(os)),
        Script::MonitorInstall => match serde_json::from_slice::<MonitorFiles>(input) {
            Ok(files) => {
                os.monitor_files = Some((sha256(&files.hook), sha256(&files.settings)));
                let plugin = crate::monitor_hooks::plugin_digest(&files.marketplace);
                let marketplace = if os.monitor_plugin.as_ref() == Some(&plugin) {
                    "current"
                } else {
                    "installed"
                };
                os.monitor_plugin = Some(plugin);
                Reply::ok(format!(
                    "{{\"state\":\"installed\",\"marketplace\":\"{marketplace}\"}}\n"
                ))
            }
            Err(_) => Reply {
                stderr: "JSONDecodeError: bad request\n".into(),
                ..Reply::code(1)
            },
        },
        Script::MonitorRemove => {
            os.monitor_files = None;
            Reply::ok("{\"state\":\"removed\"}\n")
        }
        Script::MonitorClear => {
            os.monitor_events.clear();
            os.renewal_reminder = None;
            Reply::ok("{\"state\":\"cleared\"}\n")
        }
        Script::MonitorRenewal if input.is_empty() => {
            os.renewal_reminder = None;
            Reply::ok("{\"state\":\"removed\"}\n")
        }
        Script::MonitorRenewal => {
            os.renewal_reminder = Some(String::from_utf8_lossy(input).into_owned());
            Reply::ok("{\"state\":\"written\"}\n")
        }
        Script::MonitorFollow => Reply {
            delay: FOLLOW_PAUSE,
            ..Reply::ok(monitor_follow(os, script))
        },
        // One look: the real one stays and says each change.
        Script::DesktopAccountWatch => {
            let now = Some((os.desktop_account.clone(), os.signed_in_email.clone()));
            let is_new = os.desktop_account_told != now;
            os.desktop_account_told = now;
            Reply {
                delay: FOLLOW_PAUSE,
                ..Reply::ok(if is_new { "C\n" } else { "K\n" })
            }
        }
        Script::SignIns => Reply::ok(sign_ins(os)),
        Script::EnginePlace => {
            if script.contains(r#""action":"signOut""#) {
                match script.contains(r#""place":"second""#) {
                    true => os.second_email = None,
                    false => os.signed_in_email = None,
                }
            }
            Reply::ok(engine_place(os, script))
        }
        Script::PluginStatus => Reply::ok(plugin_status(os)),
        Script::PluginInstall => plugin_install(os, script, input),
        Script::PluginRemove => plugin_remove(os, script),
        Script::Marker => {
            os.provisioned = true;
            Reply::ok("")
        }
        Script::MarkerWithoutClaude => {
            os.provisioned_without_claude = true;
            Reply::ok("")
        }
        Script::Poweroff => {
            os.desktops_at_poweroff.push(os.desktops_running);
            Reply {
                powers_off: !is_stuck,
                ..Reply::ok("")
            }
        }
        Script::MountPlan if os.mount_failures > 0 => {
            os.mount_failures -= 1;
            Reply {
                stderr: "cm: conversations in use are still being copied into the view\n".into(),
                ..Reply::code(1)
            }
        }
        Script::MountPlan | Script::Clock | Script::SystemRepair => Reply::ok(""),
        // The lock was not free in time; the real one waits longer.
        Script::ConversationsMoved if os.is_move_held => Reply {
            delay: FOLLOW_PAUSE,
            ..Reply::code(75)
        },
        Script::ConversationsMoved | Script::ConversationReport => match &os.conversation_report {
            Some(report) => Reply::ok(report.as_str()),
            None => Reply {
                stderr: "head: cannot open the report: No such file or directory\n".into(),
                ..Reply::code(1)
            },
        },
        Script::CacheTrim => Reply::ok("1048576 262144\n"),
        Script::ReportingOn | Script::ReportingOff => Reply {
            delay: os.reporting_delay,
            ..Reply::ok("")
        },
        Script::LoadAverage => Reply::ok(
            os.load_average
                .as_deref()
                .unwrap_or("0.02 0.05 0.01 1/120 4321\n"),
        ),
        Script::Usage => {
            // Each answer counts 1000 more ticks, a quarter of them busy.
            os.usage_probes += 1;
            let ticks = os.usage_probes * 1000;
            Reply::ok(format!(
                "cpu  {} 0 0 {} 0 0 0 0 0 0\nMemTotal: 4194304 kB\nMemAvailable: 3145728 kB\nActive(file): 262144 kB\nInactive(file): 131072 kB\n",
                ticks / 4,
                ticks * 3 / 4,
            ))
        }
        Script::Upkeep => Reply::ok(""),
        Script::BrowserWire => {
            os.is_browser_wired = true;
            Reply::ok("")
        }
        Script::BrowserUnwire | Script::BrowserLeftover => {
            os.is_browser_wired = false;
            Reply::ok("")
        }
        Script::BrowserStatus if os.is_chrome_installed => {
            let files = os.chrome_files.as_deref().unwrap_or("");
            let now = if os.is_chrome_update_due { 86_500 } else { 200 };
            Reply::ok(format!("arch arm64\n{files}stamp checked=100\nnow {now}\n"))
        }
        Script::BrowserStatus => Reply::ok("arch arm64\nmissing google-chrome-stable\nnow 200\n"),
        // Fails before the download starts, so it is not tried again.
        Script::BrowserInstall if os.chrome_failures > 0 => {
            os.chrome_failures -= 1;
            Reply {
                stderr: "E: Unable to locate package google-chrome-stable\n".into(),
                ..Reply::code(100)
            }
        }
        Script::BrowserInstall => {
            os.is_chrome_installed = true;
            if let Some(files) = stamped_files(script) {
                os.chrome_files = Some(files);
            }
            Reply {
                delay: STEP_DELAY.max(os.chrome_install_time),
                ..Reply::ok("cm-desktop-phase network\ncm-desktop-phase files\n")
            }
        }
        Script::DesktopStatus if os.is_claude_desktop_installed => {
            let files = os.claude_desktop_files.as_deref().unwrap_or("");
            let unlisted = match os.is_claude_desktop_unlisted {
                true => "missing /etc/apt/sources.list.d/claude-desktop.list\n",
                false => "",
            };
            let now = if os.is_claude_desktop_update_due {
                86_500
            } else {
                200
            };
            Reply {
                delay: os.claude_desktop_status_delay,
                ..Reply::ok(format!(
                    "arch arm64\n{unlisted}{files}stamp checked=100\nnow {now}\n"
                ))
            }
        }
        Script::DesktopStatus => Reply::ok("arch arm64\nmissing claude-desktop\nnow 200\n"),
        Script::DesktopInstall => {
            os.is_claude_desktop_installed = true;
            os.is_claude_desktop_unlisted = false;
            if let Some(files) = stamped_files(script) {
                os.claude_desktop_files = Some(files);
            }
            Reply {
                delay: STEP_DELAY.max(os.claude_desktop_install_time),
                ..Reply::ok("cm-desktop-phase network\ncm-desktop-phase files\n")
            }
        }
        Script::DesktopUpdate if os.claude_desktop_update_failures > 0 => {
            os.claude_desktop_update_failures -= 1;
            Reply {
                stdout: "cm-desktop-phase network\n".into(),
                stderr: "E: Failed to fetch https://downloads.claude.ai/x.deb\n".into(),
                ..Reply::code(100)
            }
        }
        // Downloaded; installed only once no session is open.
        Script::DesktopUpdate if os.desktops_running > 0 => Reply {
            delay: STEP_DELAY,
            ..Reply::ok("cm-desktop-phase network\ncm-desktop-pending\n")
        },
        Script::DesktopUpdate => {
            os.is_claude_desktop_update_due = false;
            Reply {
                delay: STEP_DELAY.max(os.claude_desktop_update_time),
                ..Reply::ok("cm-desktop-phase network\ncm-desktop-phase files\n")
            }
        }
        Script::DesktopRemove => {
            os.claude_desktop_files = None;
            os.is_claude_desktop_unlisted = true;
            let is_installed = os.is_claude_desktop_installed;
            Reply::ok(if is_installed { "installed\n" } else { "" })
        }
        Script::DesktopPurge if os.claude_desktop_removal_failures > 0 => {
            os.claude_desktop_removal_failures -= 1;
            Reply {
                stderr: "another apt or dpkg still holds the dpkg lock\n".into(),
                ..Reply::code(crate::packages::scripts::EXIT_LOCKED)
            }
        }
        Script::DesktopPurge => {
            os.is_claude_desktop_installed = false;
            Reply {
                delay: STEP_DELAY,
                ..Reply::ok("Removing claude-desktop (1.2.3) ...\n")
            }
        }
        // Installs with Chrome open as well.
        Script::BrowserUpdate => {
            os.is_chrome_update_due = false;
            Reply {
                delay: STEP_DELAY.max(os.chrome_update_time),
                ..Reply::ok("cm-desktop-phase network\ncm-desktop-phase files\n")
            }
        }
        Script::AptStop => Reply::ok("stopped\n"),
        Script::DiskIdentity => disk_identity(os),
        Script::ArchiveCopier => archive_copier(os, script),
        Script::OpenConversations if os.open_conversations_unreadable => Reply {
            stderr:
                "cannot tell which conversations are open: the sessions folder: Permission denied\n"
                    .into(),
            ..Reply::code(1)
        },
        Script::OpenConversations => Reply::ok(
            os.open_conversations
                .iter()
                .map(|line| format!("{line}\n"))
                .collect::<String>(),
        ),
        Script::ListConversations => Reply::ok(
            os.guest_listing
                .as_deref()
                .unwrap_or("{\"done\":true,\"partial\":false}\n"),
        ),
        Script::ClearScratch => {
            os.scratch_requests
                .push(String::from_utf8_lossy(input).into_owned());
            Reply::ok(
                os.scratch_answer
                    .as_deref()
                    .unwrap_or("{\"cleared\":{},\"kept\":{}}\n"),
            )
        }
    }
}

/// Takes Claude Code out, or only ends what runs of it, which nothing here does by itself.
fn claude_remove(os: &mut GuestOs, script: &str) -> Reply {
    let told = script
        .split_once(CLAUDE_REMOVE)
        .map_or("", |(_, told)| told);
    let told = variables(told);
    let is_told = |name: &str| told.get(name).is_some_and(|it| it == "yes");
    let (only_ends, deletes_records) = (is_told("only_ends"), is_told("deletes_records"));
    os.claude_removals.push(told);
    if deletes_records && os.is_claude_folder_linked {
        return Reply {
            stderr: "will not delete ~/.claude: it is a link to another folder\n".into(),
            ..Reply::code(3)
        };
    }
    if only_ends {
        return Reply::ok("");
    }
    // The first thing the real one does.
    if std::mem::take(&mut os.provisioned) {
        os.provisioned_without_claude = true;
    }
    if os.claude_removal_failures > 0 {
        os.claude_removal_failures -= 1;
        return Reply {
            stderr: "rm: cannot remove '2.1.325': Input/output error\n".into(),
            ..Reply::code(1)
        };
    }
    if deletes_records {
        os.signed_in_email = None;
        os.second_email = None;
        os.desktop_account = None;
    }
    Reply::ok("")
}

/// Like the disk initializer on a copy of the base image, whose identities are the same for
/// every account: each of the copy's is new.
fn disk_identity(os: &mut GuestOs) -> Reply {
    if os.disk_identity_failures > 0 {
        os.disk_identity_failures -= 1;
        let report = serde_json::json!({
            "schema": 1,
            "complete": false,
            "error": "filesystem_tool_failed",
            "tool": "tune2fs",
        });
        return Reply {
            stdout: format!("{report}\n"),
            ..Reply::code(1)
        };
    }
    let partition = |number: u32| {
        serde_json::json!({
            "number": number,
            "previousGuid": Uuid::from_u128(u128::from(number)),
            "guid": Uuid::new_v4(),
        })
    };
    let efi = Uuid::new_v4().simple().to_string().to_uppercase();
    let report = serde_json::json!({
        "schema": 1,
        "complete": true,
        "previousRootUuid": Uuid::from_u128(101),
        "rootUuid": Uuid::new_v4(),
        "previousEfiUuid": "8244-AC0B",
        "efiUuid": format!("{}-{}", &efi[..4], &efi[4..8]),
        "previousDiskGuid": Uuid::from_u128(102),
        "diskGuid": Uuid::new_v4(),
        "partitions": [partition(1), partition(15)],
        "bootReferencesUpdated": 8,
    });
    Reply::ok(format!("{report}\n"))
}

const ARCHIVE_CONFIG_START: &str = "<<'CM_ARCHIVE_CONFIG'\n";

/// Whether the export worker's copier was asked only to identify the sign-in (`true`) or to
/// copy (`false`); `None` for any other script or settings the copier refuses.
pub(super) fn archive_copier_mode(script: &str) -> Option<bool> {
    let (_, rest) = script.split_once(ARCHIVE_CONFIG_START)?;
    let (config, _) = rest.split_once("\nCM_ARCHIVE_CONFIG\n")?;
    let config: serde_json::Map<String, serde_json::Value> = serde_json::from_str(config).ok()?;
    match config.get("identify") {
        None => Some(false),
        Some(serde_json::Value::Bool(true)) => Some(true),
        Some(_) => None,
    }
}

/// Like the copier: identifying answers with the address `~/.claude.json` holds and how many
/// worktrees Codex has; a copy fails, as the fake guest has no disks to copy.
fn archive_copier(os: &GuestOs, script: &str) -> Reply {
    let failed = |error: &str| Reply {
        stdout: format!(
            "{}\n",
            serde_json::json!({"schema": 1, "complete": false, "error": error})
        ),
        ..Reply::code(1)
    };
    match archive_copier_mode(script) {
        Some(true) => {
            let mut account = serde_json::Map::new();
            if let Some(email) = &os.signed_in_email {
                account.insert("emailAddress".into(), email.clone().into());
            }
            Reply::ok(format!(
                "{}\n",
                serde_json::json!({"schema": 1, "complete": true, "account": account,
                    "codexWorktrees": os.codex_worktrees})
            ))
        }
        Some(false) => failed("archive_copy_failed"),
        None => failed("invalid_request"),
    }
}

/// What the build guard's installer reads from its stdin, as far as the fake guest cares.
#[derive(serde::Deserialize)]
struct BuildsRequest {
    place: String,
}

/// What the monitoring helper's `install` reads from its stdin.
#[derive(serde::Deserialize)]
struct MonitorFiles {
    hook: String,
    settings: String,
    marketplace: std::collections::BTreeMap<String, String>,
}

fn sha256(text: &str) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// What the account script and the monitoring helper add where Claude Desktop recorded an
/// account.
fn desktop_account(os: &GuestOs) -> serde_json::Map<String, serde_json::Value> {
    let mut fields = serde_json::Map::new();
    if let Some(email) = &os.desktop_account {
        fields.insert("desktopEmail".into(), email.clone().into());
        if os.signed_in_email.is_some() && !os.is_sign_in_copied {
            fields.insert("cliLogin".into(), "stored".into());
        }
    }
    fields
}

/// What the engines' script reads: Claude Code's own place and the second one.
fn sign_ins(os: &GuestOs) -> String {
    let is_own = os.signed_in_email.is_some() && !os.is_sign_in_copied;
    let mut own = serde_json::json!({
        "login": if is_own { "stored" } else { "none" },
        "ended": is_own && os.has_login_ended,
    });
    if let Some(email) = &os.signed_in_email {
        own["email"] = email.clone().into();
    }
    let mut found = serde_json::json!({"cli": own});
    if let Some(email) = &os.second_email {
        found["second"] = serde_json::json!({"login": "stored", "ended": false, "email": email});
    }
    if let Some(email) = &os.desktop_account {
        found["desktop"] = email.clone().into();
    }
    format!("{found}\n")
}

/// A place made ready, and whom Claude Code says it is signed in as there.
fn engine_place(os: &GuestOs, script: &str) -> String {
    let is_second = script.contains(r#""place":"second""#);
    let (env, email) = if is_second {
        (
            serde_json::json!({"CLAUDE_CONFIG_DIR": "/home/user/.claude-desktop"}),
            &os.second_email,
        )
    } else {
        (serde_json::json!({}), &os.signed_in_email)
    };
    let status = serde_json::json!({"isSignedIn": email.is_some(), "email": email});
    format!("{}\n", serde_json::json!({"env": env, "status": status}))
}

/// The account script's answer: the address and the plan fields, as one JSON object.
fn signed_in(os: &GuestOs) -> String {
    let mut fields = desktop_account(os);
    if let Some(email) = &os.signed_in_email {
        fields.insert("emailAddress".into(), email.clone().into());
        fields.extend(os.signed_in_plan.clone());
        if let Some(version) = &os.claude_version {
            fields.insert("claudeVersion".into(), version.clone().into());
        }
        if os.has_login_ended {
            fields.insert("loginEnded".into(), true.into());
        }
    }
    format!("{}\n", serde_json::Value::Object(fields))
}

fn monitor_status(os: &GuestOs) -> String {
    let file = |digest: Option<&String>| match digest {
        Some(digest) => serde_json::json!({"state": "present", "sha256": digest}),
        None => serde_json::json!({"state": "missing"}),
    };
    let account = match &os.signed_in_email {
        Some(email) => serde_json::json!({"state": "signedIn", "email": email}),
        None => serde_json::json!({"state": "signedOut"}),
    };
    let files = os.monitor_files.as_ref();
    let mut status = serde_json::json!({
        "hook": file(files.map(|(hook, _)| hook)),
        "settings": file(files.map(|(_, settings)| settings)),
        "marketplace": os.monitor_plugin,
        "account": account,
    });
    if let Some(status) = status.as_object_mut() {
        status.extend(desktop_account(os));
    }
    format!("{status}\n")
}

/// The event file's lines after the offset the follower was given.
fn monitor_follow(os: &GuestOs, script: &str) -> String {
    let mut arguments = script.rsplit(' ');
    let offset: u64 = arguments
        .next()
        .and_then(|offset| offset.trim().parse().ok())
        .unwrap_or(0);
    let inode: u64 = arguments
        .next()
        .and_then(|inode| inode.parse().ok())
        .unwrap_or(0);
    let total: u64 = os
        .monitor_events
        .iter()
        .map(|line| line.len() as u64 + 1)
        .sum();
    let mut output = String::new();
    let from = if inode != EVENTS_INODE || offset > total {
        output.push_str(&format!("P {EVENTS_INODE} 0\n"));
        0
    } else {
        offset
    };
    let mut end = 0;
    for line in &os.monitor_events {
        end += line.len() as u64 + 1;
        if end > from {
            output.push_str(&format!("L {EVENTS_INODE} {end} {line}\n"));
        }
    }
    output.push_str("K\n");
    output
}

/// The helper's arguments: the quoted words after the operation, at the end of the script.
fn plugin_arguments(script: &str, count: usize) -> Vec<String> {
    let mut words: Vec<String> = script
        .rsplit(' ')
        .take(count)
        .map(|word| word.trim().trim_matches('\'').to_owned())
        .collect();
    words.reverse();
    words
}

fn plugin_status(os: &GuestOs) -> String {
    let records: Vec<serde_json::Value> = os
        .receiver_plugins
        .values()
        .map(|plugin| {
            serde_json::json!({
                "id": plugin.id,
                "name": plugin.name,
                "sha256": plugin.sha256,
                "state": match plugin.state {
                    PluginState::Installed => "installed",
                    PluginState::Failed => "failed",
                },
                "exitCode": plugin.exit_code,
                "at": "2026-11-15T00:00:00Z",
                "output": plugin.output,
            })
        })
        .collect();
    format!("{}\n", serde_json::Value::Array(records))
}

/// Like the helper: skips a package that is installed, otherwise "runs" `install.sh`, which
/// fails while `plugin_install_failures` lasts.
fn plugin_install(os: &mut GuestOs, script: &str, input: &[u8]) -> Reply {
    let [id, name, sha256, user] =
        <[String; 4]>::try_from(plugin_arguments(script, 4)).expect("four arguments");
    let refused = |why: &str| Reply {
        stderr: format!("refused: {why}\n"),
        ..Reply::code(3)
    };
    let Ok(id) = id.parse::<Uuid>() else {
        return refused("id");
    };
    if user.is_empty() {
        return refused("user");
    }
    if sha256_bytes(input) != sha256 {
        return refused("sha256 mismatch");
    }
    let is_installed = os
        .receiver_plugins
        .get(&id)
        .is_some_and(|plugin| plugin.state == PluginState::Installed && plugin.sha256 == sha256);
    if is_installed {
        return Reply::ok("{\"state\":\"installed\",\"skipped\":true}\n");
    }
    os.plugin_scripts
        .push(format!("install.sh {name} {sha256}"));
    let is_failing = os.plugin_install_failures > 0;
    os.plugin_install_failures = os.plugin_install_failures.saturating_sub(1);
    let (state, exit_code, output) = if is_failing {
        (PluginState::Failed, 1, "install.sh: failed\n")
    } else {
        (PluginState::Installed, 0, "installed\n")
    };
    os.receiver_plugins.insert(
        id,
        InstalledPlugin {
            id,
            name,
            sha256,
            state,
            exit_code: Some(exit_code),
            output: output.to_owned(),
        },
    );
    Reply::ok(if is_failing {
        serde_json::json!({"state": "failed", "exitCode": exit_code, "output": output}).to_string()
            + "\n"
    } else {
        "{\"state\":\"installed\"}\n".to_owned()
    })
}

/// Like the helper: "runs" `uninstall.sh`, which fails while `plugin_uninstall_failures`
/// lasts, and forgets the plugin either way.
fn plugin_remove(os: &mut GuestOs, script: &str) -> Reply {
    let [id, _user] = <[String; 2]>::try_from(plugin_arguments(script, 2)).expect("two arguments");
    let Ok(id) = id.parse::<Uuid>() else {
        return Reply {
            stderr: "refused: id\n".into(),
            ..Reply::code(3)
        };
    };
    let Some(plugin) = os.receiver_plugins.remove(&id) else {
        return Reply::ok("{\"state\":\"removed\"}\n");
    };
    os.plugin_scripts
        .push(format!("uninstall.sh {}", plugin.name));
    if os.plugin_uninstall_failures > 0 {
        os.plugin_uninstall_failures -= 1;
        return Reply::ok(
            "{\"state\":\"uninstallFailed\",\"exitCode\":1,\"output\":\"uninstall.sh: failed\\n\"}\n",
        );
    }
    Reply::ok("{\"state\":\"removed\"}\n")
}

fn sha256_bytes(data: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The stamp lines of the hashes an installation of Google Chrome that places our files
/// writes (`printf 'display=%s\nlauncher=%s\nportal=%s\n' D L P`); `None` for one that does not.
fn stamped_files(script: &str) -> Option<String> {
    let (_, rest) = script.split_once("portal=%s\\n")?;
    let (_, rest) = rest.split_once(' ')?;
    let hashes: Vec<&str> = rest.split_whitespace().take(3).collect();
    let [display, launcher, portal] = hashes[..] else {
        return None;
    };
    let is_hash =
        |hash: &str| hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit());
    hashes.iter().all(|hash| is_hash(hash)).then(|| {
        format!("stamp display={display}\nstamp launcher={launcher}\nstamp portal={portal}\n")
    })
}
