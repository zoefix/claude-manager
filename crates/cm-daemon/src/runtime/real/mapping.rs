//! Translations between the daemon's view of an account and cm-instance's: settings into an
//! `InstanceSpec`, Linux states into boot phases and setup states, failures into error codes.

use cm_instance::{
    CodexError, CodexInstall, ExitStatus as GuestExit, Failure, FailureKind, InstanceError,
    InstanceSpec, InstanceState, ProvisionStep, Provisioning, Resources, SessionSharing,
};
use cm_model::{Instance, Provider, Resources as AccountResources};
use cm_proto::{
    ApiError, BootPhase, CodexSetup, ErrorCode, ExitStatus, ProxyHealth, SetupState, SetupStep,
    Signal, provider,
};

use std::io;
use std::time::Duration;

use cm_instance::{InstallProgress, LocalSshKeysError, Rejection};
use cm_proto::SetupProgress;

use crate::disk_locations::Away;
use crate::errors::Chain;
use crate::region::todays_name;

const GIB: u64 = 1 << 30;
/// Error details are for logs and bug reports; long guest output is cut.
const MAX_DETAIL_CHARS: usize = 600;

/// The settings a new runtime starts with. It has no proxy: its gateway forwards nothing and
/// Linux cannot start until a start loads the account's proxy. Folders and conversation
/// sharing also arrive before the first boot. `protected` are Mac folders never to be shared,
/// besides cm-instance's own list.
pub(crate) fn spec(instance: &Instance, protected: &[std::path::PathBuf]) -> InstanceSpec {
    InstanceSpec {
        id: instance.id.as_uuid(),
        hardware: instance.hardware.clone(),
        resources: resources(&instance.resources),
        locale: instance.environment.locale.as_str().to_owned(),
        // Linux has today's names alone; the account keeps the one it was given.
        timezone: todays_name(instance.environment.timezone.as_str()).to_owned(),
        proxy: None,
        lan_access: instance.lan_access,
        build_place: instance.build_place,
        has_claude: instance.has_claude,
        has_codex: instance.has_codex,
        claude_version: instance.claude_version,
        // The runtime sets it (`crate::guest_browser::IS_SUPPORTED`).
        guest_browser: false,
        projects: Vec::new(),
        session_sharing: SessionSharing::Off,
        idle_minutes: 0,
        protected_paths: protected.to_vec(),
        // The runtime sets both (`crate::disk_locations`).
        disk_roots: Vec::new(),
        disk_location: None,
    }
}

pub(crate) fn resources(resources: &AccountResources) -> Resources {
    Resources {
        cpus: resources.cpus,
        memory_mib: u64::from(resources.memory_mib),
        disk_bytes: u64::from(resources.disk_gib) * GIB,
    }
}

/// The boot phase shown for a Linux state, if it is one of the boot's own.
pub(crate) fn boot_phase(state: &InstanceState) -> Option<BootPhase> {
    match state {
        InstanceState::Starting => Some(BootPhase::StartingLinux),
        InstanceState::Booting(cm_instance::BootPhase::TidyingFirmware) => {
            Some(BootPhase::TidyingFirmware)
        }
        InstanceState::Booting(cm_instance::BootPhase::WaitingForSsh) => {
            Some(BootPhase::WaitingForLinux)
        }
        InstanceState::Booting(cm_instance::BootPhase::CloudInit) => {
            Some(BootPhase::FirstTimeSetup)
        }
        InstanceState::Booting(cm_instance::BootPhase::Preparing) => {
            Some(BootPhase::ConnectingFolders)
        }
        InstanceState::Ready { .. } => Some(BootPhase::Ready),
        InstanceState::Creating
        | InstanceState::Stopped(_)
        | InstanceState::Stopping
        | InstanceState::Failed(_) => None,
    }
}

/// The setup state shown for Linux's provisioning; `progress` belongs to the steps that
/// download: Claude Code's, and packages when they come from Debian.
pub(crate) fn setup(
    provisioning: &Provisioning,
    progress: Option<SetupProgress>,
    account: &str,
) -> SetupState {
    match provisioning {
        Provisioning::Pending => SetupState::Pending,
        Provisioning::Running(step) => SetupState::Running {
            step: match step {
                ProvisionStep::System => SetupStep::System,
                ProvisionStep::Packages => SetupStep::Packages,
                ProvisionStep::ClaudeCode => SetupStep::ClaudeCode,
            },
            progress: progress.filter(|_| *step != ProvisionStep::System),
        },
        Provisioning::Done => SetupState::Done,
        Provisioning::Failed(message) => SetupState::Failed {
            error: ApiError::new(
                ErrorCode::ClaudeNotInstalled,
                "Claude Code is not installed",
            )
            .with_param("account", account)
            .with_param("detail", detail(message)),
        },
        Provisioning::Unreleased(version) => SetupState::Failed {
            error: unreleased(*version, account),
        },
        Provisioning::SwitchFailed { version, message } => SetupState::Failed {
            error: switch_failed(*version, message, account),
        },
    }
}

/// The account is held to a Claude Code release that does not exist.
fn unreleased(version: cm_model::ClaudeVersion, account: &str) -> ApiError {
    ApiError::new(
        ErrorCode::ClaudeVersionUnavailable,
        format!("Claude Code {version} has not been released"),
    )
    .with_param("account", account)
    .with_param("version", version)
}

/// The installed Claude Code could not be switched to the release the account is held to.
fn switch_failed(version: cm_model::ClaudeVersion, message: &str, account: &str) -> ApiError {
    ApiError::new(
        ErrorCode::ClaudeVersionSwitchFailed,
        format!("cannot switch Claude Code to {version}"),
    )
    .with_param("account", account)
    .with_param("version", version)
    .with_param("detail", detail(message))
}

/// Claude Code in Linux for clients.
pub(crate) fn claude_code(state: &cm_instance::ClaudeCodeState) -> cm_proto::ClaudeCodeStatus {
    cm_proto::ClaudeCodeStatus {
        version: state.version.clone(),
        pinned: state.pinned,
    }
}

/// How far the installation of the account's Codex is, for clients.
pub(crate) fn codex_setup(install: &CodexInstall, account: &str) -> CodexSetup {
    match install {
        CodexInstall::Waiting => CodexSetup::Waiting,
        CodexInstall::Installing { percent } => CodexSetup::Installing { percent: *percent },
        CodexInstall::Ready { .. } => CodexSetup::Ready,
        CodexInstall::Failed { detail } => CodexSetup::Failed {
            error: codex_error(&CodexError::NotInstalled(detail.clone()), account),
        },
    }
}

/// Why the account's Codex cannot be used. What Codex and its service say can quote the person's
/// own settings: that is for the person alone, in a parameter, never in the message, which may be
/// logged.
pub(crate) fn codex_error(error: &CodexError, account: &str) -> ApiError {
    match error {
        CodexError::NotInstalled(why) => {
            crate::codex::not_installed().with_param("detail", detail(why))
        }
        CodexError::Settings(said) => ApiError::new(
            ErrorCode::CodexSettingsBroken,
            "Codex does not take the settings in ~/.codex/config.toml",
        )
        .with_param("reason", detail(said)),
        CodexError::Service(said) => ApiError::new(
            ErrorCode::CodexServerFailed,
            "the account's Codex service did not start",
        )
        .with_param("detail", detail(said)),
    }
    .with_param("account", account)
}

/// A setup download's progress for clients. `retry_left` is how long until the next try,
/// when waiting for one; sizes beyond `u32` saturate.
pub(crate) fn install_progress(
    progress: &InstallProgress,
    retry_left: Option<Duration>,
) -> SetupProgress {
    let saturated = |value: u64| u32::try_from(value).unwrap_or(u32::MAX);
    SetupProgress {
        attempt: progress.attempt,
        bytes: saturated(progress.bytes),
        bytes_per_second: saturated(progress.bytes_per_second),
        // Whole seconds, rounded up: "1 s" until the very end.
        retry_in_seconds: retry_left.map(|left| {
            saturated(
                left.as_millis()
                    .div_ceil(1000)
                    .try_into()
                    .unwrap_or(u64::MAX),
            )
        }),
        done: progress
            .file
            .map(|file| saturated(file.done.min(file.total))),
        total: progress.file.map(|file| saturated(file.total)),
    }
}

pub(crate) fn proxy_health(health: cm_instance::ProxyHealth) -> ProxyHealth {
    match health {
        cm_instance::ProxyHealth::Unknown => ProxyHealth::Unknown,
        cm_instance::ProxyHealth::Healthy => ProxyHealth::Healthy,
        cm_instance::ProxyHealth::Degraded => ProxyHealth::Degraded,
        cm_instance::ProxyHealth::Down => ProxyHealth::Down,
        cm_instance::ProxyHealth::AuthFailed => ProxyHealth::AuthFailed,
    }
}

/// Why Linux stopped or failed on its own, as the account's last error.
pub(crate) fn failure(failure: &Failure, account: &str) -> ApiError {
    let code = match failure.kind {
        FailureKind::Launch => ErrorCode::VmStartFailed,
        FailureKind::Crashed => ErrorCode::VmCrashed,
        FailureKind::BootTimeout | FailureKind::HostKeyMismatch | FailureKind::Guest => {
            ErrorCode::GuestUnreachable
        }
    };
    let error = ApiError::new(code, failure.to_string())
        .with_param("account", account)
        .with_param("detail", detail(&failure.message));
    match failure.reason {
        Some(reason) => error.with_param("reason", reason),
        None => error,
    }
}

/// Below this much free space, a Linux copy that failed most likely ran out of room.
const EXPORT_SPACE_FLOOR: u64 = 1 << 30;

/// Why the isolated worker could not copy the Linux disk. `available` is the free space left
/// where it worked, when known; the cause itself is in the log already.
pub(crate) fn export_error(
    error: &InstanceError,
    cancelled: bool,
    available: Option<u64>,
) -> ApiError {
    if cancelled {
        return ApiError::new(ErrorCode::Cancelled, "the account export was cancelled");
    }
    if matches!(error, InstanceError::CopyRestricted) {
        return crate::seat_copies::refused();
    }
    if let InstanceError::CodexWorktreesLeftOut(count) = error {
        return ApiError::new(ErrorCode::CodexWorktreesLeftOut, error.to_string())
            .with_param("count", count);
    }
    if matches!(error, InstanceError::CodexSignInInKeyring) {
        return ApiError::new(ErrorCode::CodexSignInInKeyring, error.to_string());
    }
    // The worker read the file system and found it damaged, whatever space is left.
    if cm_instance::export_found_damaged_disk(error) {
        return ApiError::new(
            ErrorCode::AccountArchiveUnsupported,
            "the Linux file system has errors, so its disk could not be exported",
        )
        .with_param("reason", "linux_disk_damaged");
    }
    // Measured by the export itself: before it began, or before it cleaned up after failing.
    if let InstanceError::NotEnoughHostDisk {
        drive,
        needed,
        available,
    } = error
    {
        let mut error = ApiError::new(
            ErrorCode::NotEnoughDisk,
            "not enough free disk space to copy the Linux disk",
        )
        .with_param("reason", "archive_workspace");
        if let Some(drive) = drive {
            error = error.with_param("drive", drive.to_string());
        }
        if let (Some(needed), Some(available)) = (needed, available) {
            error = error
                .with_param("needed", *needed)
                .with_param("available", *available);
        }
        return error;
    }
    let source = match error {
        InstanceError::Io { source, .. }
        | InstanceError::Disk(cm_vm::disk::DiskError::Io { source, .. }) => Some(source),
        _ => None,
    };
    let out_of_room = source.is_some_and(|source| {
        matches!(
            source.kind(),
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
        )
    }) || available.is_some_and(|available| available < EXPORT_SPACE_FLOOR);
    if out_of_room {
        let error = ApiError::new(
            ErrorCode::NotEnoughDisk,
            "not enough free disk space to copy the Linux disk",
        )
        .with_param("reason", "archive_workspace");
        return match available {
            Some(available) => error.with_param("available", available),
            None => error,
        };
    }
    // ERROR_SHARING_VIOLATION and ERROR_LOCK_VIOLATION: another program holds the disk.
    if cfg!(windows) && source.is_some_and(|source| matches!(source.raw_os_error(), Some(32 | 33)))
    {
        return ApiError::new(ErrorCode::FileInUse, "another program holds the Linux disk")
            .with_param("item", "linux_disk");
    }
    if let InstanceError::Busy(reason) = error {
        return ApiError::new(ErrorCode::Busy, *reason);
    }
    ApiError::new(
        ErrorCode::AccountArchiveUnsupported,
        "the Linux disk could not be exported without conversation history",
    )
}

/// What a failed runtime call means for the user. `account` is the account's name.
pub(crate) fn instance_error(error: InstanceError, account: &str) -> ApiError {
    let text = Chain(&error).to_string();
    let with_account = |code| {
        ApiError::new(code, text.clone())
            .with_param("account", account)
            .with_param("detail", detail(&text))
    };
    match &error {
        InstanceError::StartFailed(found) => failure(found, account),
        InstanceError::DiskLocationMissing { root, source } => {
            Away::told_by(source).error(account, root)
        }
        InstanceError::StoppedWhileStarting | InstanceError::ShutDown => {
            ApiError::new(ErrorCode::Cancelled, text)
        }
        InstanceError::NotRunning => with_account(ErrorCode::InstanceNotRunning),
        InstanceError::Busy(_) => ApiError::new(ErrorCode::Busy, text),
        InstanceError::ProvisioningFailed(_) => with_account(ErrorCode::ClaudeNotInstalled),
        InstanceError::NoClaude => provider::missing(Provider::Claude),
        InstanceError::Codex(problem) => codex_error(problem, account),
        InstanceError::ClaudeNotRemoved { is_linked, reason }
        | InstanceError::CodexNotRemoved { is_linked, reason } => {
            let code = match error {
                InstanceError::ClaudeNotRemoved { .. } => ErrorCode::ClaudeNotRemoved,
                _ => ErrorCode::CodexNotRemoved,
            };
            let error = ApiError::new(code, text)
                .with_param("account", account)
                .with_param("detail", detail(reason));
            if *is_linked {
                error.with_param("reason", "linked")
            } else {
                error
            }
        }
        InstanceError::ClaudeVersionUnreleased(version) => unreleased(*version, account),
        InstanceError::ClaudeVersionSwitchFailed { version, message } => {
            switch_failed(*version, message, account)
        }
        InstanceError::NoBaseImage => {
            ApiError::new(ErrorCode::ComponentMissing, text).with_param("component", "Linux")
        }
        InstanceError::InvalidProject { path, reason } => {
            let error =
                ApiError::new(rejection_code(reason), text).with_param("path", path.display());
            match reason {
                Rejection::CoversLinux(linux) => error.with_param("linux_path", linux),
                _ => error,
            }
        }
        InstanceError::InvalidTimezone(timezone) => {
            ApiError::new(ErrorCode::InvalidTimezone, text).with_param("timezone", timezone)
        }
        InstanceError::InvalidLocale(locale) => {
            ApiError::new(ErrorCode::InvalidLocale, text).with_param("locale", locale)
        }
        InstanceError::Disk(cm_vm::disk::DiskError::Io { source, .. })
            if source.kind() == std::io::ErrorKind::StorageFull =>
        {
            ApiError::new(ErrorCode::NotEnoughDisk, text)
        }
        InstanceError::NotEnoughLinuxDisk { available, needed } => {
            with_account(ErrorCode::NotEnoughDisk)
                .with_param("available", available)
                .with_param("needed", needed)
        }
        InstanceError::Guest(_) | InstanceError::GuestCommand { .. } => {
            with_account(ErrorCode::GuestUnreachable)
        }
        InstanceError::Timeout { .. } => with_account(ErrorCode::GuestUnreachable),
        InstanceError::InstructionsChanged { path } => {
            ApiError::new(ErrorCode::InstructionsChanged, text).with_param("path", path)
        }
        InstanceError::InstructionsUnsupported { path, reason } => {
            ApiError::new(ErrorCode::InstructionsUnsupported, text)
                .with_param("path", path)
                .with_param("reason", reason)
        }
        InstanceError::InstructionsTooLarge { path, limit } => {
            ApiError::new(ErrorCode::InstructionsTooLarge, text)
                .with_param("path", path)
                .with_param("limit", format!("{} KB", limit / 1024))
        }
        InstanceError::InvalidInstructions(_) => ApiError::invalid_request(text),
        // A receiver plugin refused on this computer; it fails alone.
        InstanceError::InvalidPlugin(_) => ApiError::invalid_request(text),
        InstanceError::LocalSshKeys(problem) => match problem {
            // Claude Manager makes these keys itself; a bad one is its own mistake.
            LocalSshKeysError::TooManyKeys { .. } | LocalSshKeysError::InvalidKey { .. } => {
                ApiError::internal(text)
            }
            LocalSshKeysError::InvalidHostKey(_) | LocalSshKeysError::Reverted => {
                with_account(ErrorCode::GuestUnreachable)
            }
            LocalSshKeysError::Unsupported { reason } => {
                with_account(ErrorCode::GuestUnreachable).with_param("reason", reason)
            }
        },
        // Creating Linux runs it once, so the causes the app explains for a start apply.
        InstanceError::Vm(vm) => match vm.reason() {
            Some(reason) => with_account(ErrorCode::VmStartFailed).with_param("reason", reason),
            None => with_account(ErrorCode::VmStartFailed),
        },
        _ => with_account(ErrorCode::VmStartFailed),
    }
}

/// Why a shared folder was refused, as the user needs it: a folder that moved or was replaced
/// has to be chosen again, a disk that doesn't answer is told apart, and a folder the rules
/// forbid can't be shared at all.
fn rejection_code(reason: &Rejection) -> ErrorCode {
    match reason {
        Rejection::Changed | Rejection::Replaced => ErrorCode::FolderChanged,
        Rejection::Unresponsive => ErrorCode::FolderUnresponsive,
        Rejection::Unavailable(error) => match error.kind() {
            io::ErrorKind::NotFound => ErrorCode::FolderMissing,
            io::ErrorKind::NotADirectory => ErrorCode::NotADirectory,
            _ => ErrorCode::FolderAccessDenied,
        },
        Rejection::CoversLinux(_) => ErrorCode::FolderReplacesLinux,
        Rejection::NotUtf8
        | Rejection::ControlCharacter
        | Rejection::Relative
        | Rejection::NoLinuxPath
        | Rejection::Protected
        | Rejection::NeedsRestart
        | Rejection::Overlaps(_) => ErrorCode::FolderForbidden,
    }
}

/// A guest's exit status in the protocol's terms: signals both systems number alike keep
/// their name, others become 128 plus their Linux number, and a lost channel is 255.
pub(crate) fn exit_status(status: &GuestExit) -> ExitStatus {
    match status {
        GuestExit::Code(code) => ExitStatus::Code(i32::try_from(*code).unwrap_or(i32::MAX)),
        GuestExit::Signal { name, .. } => match linux_signal_number(name) {
            Some(number) => Signal::from_number(number)
                .map_or(ExitStatus::Code(128 + number), ExitStatus::Signal),
            None => ExitStatus::Code(255),
        },
        GuestExit::Lost => ExitStatus::Code(255),
    }
}

/// Linux (arm64) signal numbers by name.
fn linux_signal_number(name: &str) -> Option<i32> {
    Some(match name {
        "HUP" => 1,
        "INT" => 2,
        "QUIT" => 3,
        "ILL" => 4,
        "TRAP" => 5,
        "ABRT" => 6,
        "BUS" => 7,
        "FPE" => 8,
        "KILL" => 9,
        "USR1" => 10,
        "SEGV" => 11,
        "USR2" => 12,
        "PIPE" => 13,
        "ALRM" => 14,
        "TERM" => 15,
        "STKFLT" => 16,
        "CHLD" => 17,
        "CONT" => 18,
        "STOP" => 19,
        "TSTP" => 20,
        "TTIN" => 21,
        "TTOU" => 22,
        "URG" => 23,
        "XCPU" => 24,
        "XFSZ" => 25,
        "VTALRM" => 26,
        "PROF" => 27,
        "WINCH" => 28,
        "IO" => 29,
        "PWR" => 30,
        "SYS" => 31,
        _ => return None,
    })
}

/// One line, at most a few hundred characters.
pub(crate) fn detail(text: &str) -> String {
    let line: String = text
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect();
    let count = line.chars().count();
    if count <= MAX_DETAIL_CHARS {
        line
    } else {
        line.chars().skip(count - MAX_DETAIL_CHARS).collect()
    }
}

#[cfg(test)]
mod tests {
    use cm_instance::{ProxyHealth as Health, StopCause};

    use super::*;

    #[test]
    fn linux_states_map_to_the_boot_phases_in_order() {
        let states = [
            InstanceState::Starting,
            InstanceState::Booting(cm_instance::BootPhase::WaitingForSsh),
            InstanceState::Booting(cm_instance::BootPhase::CloudInit),
            InstanceState::Booting(cm_instance::BootPhase::Preparing),
            InstanceState::Ready {
                provisioning: Provisioning::Pending,
            },
        ];
        let phases: Vec<_> = states.iter().filter_map(boot_phase).collect();
        assert_eq!(
            phases,
            [
                BootPhase::StartingLinux,
                BootPhase::WaitingForLinux,
                BootPhase::FirstTimeSetup,
                BootPhase::ConnectingFolders,
                BootPhase::Ready,
            ]
        );
        assert_eq!(
            boot_phase(&InstanceState::Booting(
                cm_instance::BootPhase::TidyingFirmware
            )),
            Some(BootPhase::TidyingFirmware)
        );
        assert_eq!(boot_phase(&InstanceState::Stopped(StopCause::Idle)), None);
        assert_eq!(boot_phase(&InstanceState::Stopping), None);
    }

    #[test]
    fn failures_get_their_codes_and_the_account() {
        let cases = [
            (FailureKind::Launch, ErrorCode::VmStartFailed),
            (FailureKind::Crashed, ErrorCode::VmCrashed),
            (FailureKind::BootTimeout, ErrorCode::GuestUnreachable),
            (FailureKind::HostKeyMismatch, ErrorCode::GuestUnreachable),
            (FailureKind::Guest, ErrorCode::GuestUnreachable),
        ];
        for (kind, code) in cases {
            let error = failure(
                &Failure {
                    kind,
                    message: "boom".into(),
                    reason: None,
                },
                "Work",
            );
            assert_eq!(error.code, code);
            assert_eq!(error.param("account"), Some("Work"));
            assert_eq!(error.param("detail"), Some("boom"));
            assert_eq!(error.param("reason"), None);
        }
        let blocked = failure(
            &Failure {
                kind: FailureKind::Launch,
                message: "the VM failed to start: runtime service rejected Linux helper account \
                          sign-in"
                    .into(),
                reason: Some("windows_helper_logon"),
            },
            "Work",
        );
        assert_eq!(blocked.code, ErrorCode::VmStartFailed);
        assert_eq!(blocked.param("reason"), Some("windows_helper_logon"));
        assert_eq!(blocked.param("account"), Some("Work"));
        let error = instance_error(
            InstanceError::ProvisioningFailed("curl: (28) timed out".into()),
            "Work",
        );
        assert_eq!(error.code, ErrorCode::ClaudeNotInstalled);
        assert_eq!(
            instance_error(InstanceError::NoBaseImage, "Work").code,
            ErrorCode::ComponentMissing
        );
        assert_eq!(
            instance_error(InstanceError::StoppedWhileStarting, "Work").code,
            ErrorCode::Cancelled
        );
        assert_eq!(
            instance_error(InstanceError::NotRunning, "Work").code,
            ErrorCode::InstanceNotRunning
        );
    }

    #[test]
    fn creating_linux_keeps_the_cause_the_app_explains() {
        let stopped = instance_error(
            InstanceError::Vm(cm_vm::VmError::RuntimeServiceStopped {
                stage: "starting it failed",
                source: io::Error::from(io::ErrorKind::PermissionDenied),
            }),
            "Work",
        );
        assert_eq!(stopped.code, ErrorCode::VmStartFailed);
        assert_eq!(
            stopped.param("reason"),
            Some("windows_runtime_service_stopped")
        );
        assert_eq!(stopped.param("account"), Some("Work"));
        let closed = instance_error(InstanceError::Vm(cm_vm::VmError::ChannelClosed), "Work");
        assert_eq!(closed.code, ErrorCode::VmStartFailed);
        assert_eq!(closed.param("reason"), None);
    }

    #[test]
    fn a_disk_that_is_away_names_its_folder_and_why() {
        let root = "/Volumes/Disk/Claude Manager Linux";
        for (kind, reason) in [
            (io::ErrorKind::NotFound, "not_connected"),
            (io::ErrorKind::InvalidData, "folder_missing"),
            (io::ErrorKind::PermissionDenied, "no_permission"),
            (io::ErrorKind::TimedOut, "unreadable"),
        ] {
            let away = instance_error(
                InstanceError::DiskLocationMissing {
                    root: root.into(),
                    source: kind.into(),
                },
                "claude1",
            );
            assert_eq!(away.code, ErrorCode::DiskMissing);
            assert_eq!(away.param("account"), Some("claude1"));
            assert_eq!(away.param("path"), Some(root));
            assert_eq!(away.param("reason"), Some(reason));
        }
    }

    #[test]
    fn claude_md_problems_name_the_file_and_the_limit() {
        let path = "/home/george/.claude/CLAUDE.md";
        let changed = instance_error(
            InstanceError::InstructionsChanged { path: path.into() },
            "claude2",
        );
        assert_eq!(changed.code, ErrorCode::InstructionsChanged);
        assert_eq!(changed.param("path"), Some(path));
        let link = instance_error(
            InstanceError::InstructionsUnsupported {
                path: path.into(),
                reason: "link",
            },
            "claude2",
        );
        assert_eq!(link.code, ErrorCode::InstructionsUnsupported);
        assert_eq!(
            (link.param("path"), link.param("reason")),
            (Some(path), Some("link"))
        );
        let large = instance_error(
            InstanceError::InstructionsTooLarge {
                path: path.into(),
                limit: 256 * 1024,
            },
            "claude2",
        );
        assert_eq!(large.code, ErrorCode::InstructionsTooLarge);
        assert_eq!(large.param("limit"), Some("256 KB"));
        assert_eq!(
            instance_error(
                InstanceError::InvalidInstructions("malformed revision"),
                "claude2"
            )
            .code,
            ErrorCode::InvalidRequest
        );
    }

    #[test]
    fn local_ssh_key_problems_blame_linux_or_claude_manager_itself() {
        let from = |problem: LocalSshKeysError| instance_error(problem.into(), "claude2");
        let link = from(LocalSshKeysError::Unsupported { reason: "link" });
        assert_eq!(link.code, ErrorCode::GuestUnreachable);
        assert_eq!(
            (link.param("account"), link.param("reason")),
            (Some("claude2"), Some("link"))
        );
        assert!(link.param("detail").unwrap().contains("authorized_keys"));
        assert_eq!(
            from(LocalSshKeysError::Reverted).code,
            ErrorCode::GuestUnreachable
        );
        let too_many = from(LocalSshKeysError::TooManyKeys { count: 99 });
        assert_eq!(too_many.code, ErrorCode::Internal);
        assert_eq!(too_many.param("account"), None);
    }

    #[test]
    fn setup_and_health_follow_the_runtime() {
        assert_eq!(setup(&Provisioning::Done, None, "Work"), SetupState::Done);
        assert_eq!(
            setup(
                &Provisioning::Running(ProvisionStep::ClaudeCode),
                None,
                "Work"
            ),
            SetupState::Running {
                step: SetupStep::ClaudeCode,
                progress: None
            }
        );
        let SetupState::Failed { error } =
            setup(&Provisioning::Failed("no network".into()), None, "Work")
        else {
            panic!("expected a failure");
        };
        assert_eq!(error.code, ErrorCode::ClaudeNotInstalled);
        assert_eq!(error.param("detail"), Some("no network"));
        assert_eq!(proxy_health(Health::AuthFailed), ProxyHealth::AuthFailed);
    }

    #[test]
    fn a_release_that_does_not_exist_is_named_wherever_it_shows() {
        let missing = cm_model::ClaudeVersion::parse("2.1.998").unwrap();
        let SetupState::Failed { error } =
            setup(&Provisioning::Unreleased(missing), None, "claude2")
        else {
            panic!("a failed setup");
        };
        let refused = instance_error(InstanceError::ClaudeVersionUnreleased(missing), "claude2");
        for error in [error, refused] {
            assert_eq!(error.code, ErrorCode::ClaudeVersionUnavailable);
            assert_eq!(error.param("version"), Some("2.1.998"));
            assert_eq!(error.param("account"), Some("claude2"));
        }
    }

    #[test]
    fn a_failed_switch_is_not_a_missing_claude_code() {
        let target = cm_model::ClaudeVersion::parse("2.1.330").unwrap();
        let why = "2.1.330 was installed, but claude --version says 2.1.325 (Claude Code)";
        let SetupState::Failed { error } = setup(
            &Provisioning::SwitchFailed {
                version: target,
                message: why.into(),
            },
            None,
            "claude2",
        ) else {
            panic!("a failed setup");
        };
        let refused = instance_error(
            InstanceError::ClaudeVersionSwitchFailed {
                version: target,
                message: why.into(),
            },
            "claude2",
        );
        for error in [error, refused] {
            assert_eq!(error.code, ErrorCode::ClaudeVersionSwitchFailed);
            assert_eq!(error.param("version"), Some("2.1.330"));
            assert_eq!(error.param("account"), Some("claude2"));
            assert!(error.param("detail").unwrap().contains("2.1.325"));
        }
    }

    #[test]
    fn what_keeps_codex_from_being_used_has_its_own_code_and_its_words_apart() {
        let words = "config.toml:3:9: invalid value: \"my own words\"";
        for (problem, code, name) in [
            (
                CodexError::NotInstalled(words.into()),
                ErrorCode::CodexNotInstalled,
                "detail",
            ),
            (
                CodexError::Settings(words.into()),
                ErrorCode::CodexSettingsBroken,
                "reason",
            ),
            (
                CodexError::Service(words.into()),
                ErrorCode::CodexServerFailed,
                "detail",
            ),
        ] {
            let error = instance_error(problem.into(), "claude2");
            assert_eq!(error.code, code);
            assert_eq!(error.param(name), Some(words));
            assert_eq!(error.param("account"), Some("claude2"));
            // Logs take the message, and never those words.
            assert!(!error.message.contains("my own words"), "{error:?}");
        }
    }

    #[test]
    fn what_was_not_removed_says_so_and_whether_a_link_is_why() {
        let words = "cannot delete all of ~/.codex: Permission denied";
        for (is_linked, why) in [(true, Some("linked")), (false, None)] {
            let reason = words.to_owned();
            let codex = InstanceError::CodexNotRemoved { is_linked, reason };
            let reason = words.to_owned();
            let claude = InstanceError::ClaudeNotRemoved { is_linked, reason };
            for (problem, code) in [
                (codex, ErrorCode::CodexNotRemoved),
                (claude, ErrorCode::ClaudeNotRemoved),
            ] {
                let error = instance_error(problem, "claude2");
                assert_eq!(error.code, code);
                assert_eq!(error.param("reason"), why);
                assert_eq!(error.param("detail"), Some(words));
                assert_eq!(error.param("account"), Some("claude2"));
            }
        }
    }

    #[test]
    fn what_needs_claude_says_that_the_account_has_none() {
        let error = instance_error(InstanceError::NoClaude, "codex2");
        assert_eq!(error, provider::missing(Provider::Claude));
    }

    #[test]
    fn codex_is_as_far_as_its_installation() {
        let shown = |install| codex_setup(&install, "claude2");
        assert_eq!(shown(CodexInstall::Waiting), CodexSetup::Waiting);
        for percent in [None, Some(40)] {
            assert_eq!(
                shown(CodexInstall::Installing { percent }),
                CodexSetup::Installing { percent }
            );
        }
        let version = "0.180.0".into();
        assert_eq!(shown(CodexInstall::Ready { version }), CodexSetup::Ready);
        let detail = "no network".into();
        let CodexSetup::Failed { error } = shown(CodexInstall::Failed { detail }) else {
            panic!("expected a failure");
        };
        assert_eq!(error.code, ErrorCode::CodexNotInstalled);
        assert_eq!(error.param("detail"), Some("no network"));
        assert_eq!(error.param("account"), Some("claude2"));
    }

    #[test]
    fn the_spec_carries_the_pinned_release() {
        let mut instance = cm_model::Instance {
            id: cm_model::InstanceId::generate(),
            slot: cm_model::Slot::FIRST,
            name: cm_model::InstanceName::parse("Work").unwrap(),
            color: cm_model::Color::Blue,
            proxy_id: None,
            environment: cm_model::Environment {
                timezone: cm_model::Timezone::utc(),
                locale: cm_model::Locale::parse("en_US.UTF-8").unwrap(),
            },
            resources: cm_model::Resources::DEFAULT,
            hardware: cm_model::HardwareProfile::default(),
            proxy_location_override: None,
            follow_proxy_region: Some(false),
            is_timezone_settled: true,
            share_sessions: false,
            sync_host_sessions: false,
            lan_access: false,
            claude_options: Vec::new(),
            task_limit: None,
            build_place: Default::default(),
            engine: Default::default(),
            has_claude: true,
            has_codex: false,
            claude_version: None,
            avatar: None,
            disk_location: None,
            sort_order: 0,
            created_at: jiff::Timestamp::UNIX_EPOCH,
            updated_at: jiff::Timestamp::UNIX_EPOCH,
        };
        assert_eq!(spec(&instance, &[]).claude_version, None);
        instance.claude_version = Some(cm_model::ClaudeVersion::MINIMUM);
        assert_eq!(
            spec(&instance, &[]).claude_version,
            Some(cm_model::ClaudeVersion::MINIMUM)
        );

        // And the time zone by the name Linux has, whatever name it was chosen by.
        assert_eq!(spec(&instance, &[]).timezone, "UTC");
        for (listed, today) in crate::region::LISTED_BY_OLD_NAMES {
            instance.environment.timezone = cm_model::Timezone::parse(listed).unwrap();
            assert_eq!(instance.environment.timezone.as_str(), listed);
            assert_eq!(spec(&instance, &[]).timezone, today);
        }
    }

    #[test]
    fn the_spec_says_which_of_the_two_the_account_has() {
        let account = |has_claude: bool, has_codex: bool| -> cm_model::Instance {
            serde_json::from_value(serde_json::json!({
                "id": cm_model::InstanceId::generate(),
                "slot": 1,
                "name": "Work",
                "color": "blue",
                "proxyId": null,
                "environment": { "timezone": "Etc/UTC", "locale": "en_US.UTF-8" },
                "resources": cm_model::Resources::DEFAULT,
                "shareSessions": false,
                "hasClaude": has_claude,
                "hasCodex": has_codex,
                "sortOrder": 0,
                "createdAt": jiff::Timestamp::UNIX_EPOCH,
                "updatedAt": jiff::Timestamp::UNIX_EPOCH,
            }))
            .unwrap()
        };
        for (has_claude, has_codex) in [(true, false), (false, true), (true, true)] {
            let told = spec(&account(has_claude, has_codex), &[]);
            assert_eq!((told.has_claude, told.has_codex), (has_claude, has_codex));
        }
    }

    #[test]
    fn download_progress_joins_the_steps_that_download() {
        let installing = InstallProgress {
            attempt: 2,
            bytes: 42_000_000,
            bytes_per_second: 1_200_000,
            retry_in: None,
            file: Some(cm_instance::FileProgress {
                done: 40_000_000,
                total: 102_117_787,
            }),
        };
        let progress = install_progress(&installing, None);
        assert_eq!(
            progress,
            SetupProgress {
                attempt: 2,
                bytes: 42_000_000,
                bytes_per_second: 1_200_000,
                retry_in_seconds: None,
                done: Some(40_000_000),
                total: Some(102_117_787),
            }
        );
        let running = |step| setup(&Provisioning::Running(step), Some(progress), "Work");
        assert_eq!(
            running(ProvisionStep::ClaudeCode),
            SetupState::Running {
                step: SetupStep::ClaudeCode,
                progress: Some(progress)
            }
        );
        assert_eq!(
            running(ProvisionStep::Packages),
            SetupState::Running {
                step: SetupStep::Packages,
                progress: Some(progress)
            }
        );
        assert_eq!(
            running(ProvisionStep::System),
            SetupState::Running {
                step: SetupStep::System,
                progress: None
            }
        );
        assert_eq!(
            setup(&Provisioning::Done, Some(progress), "Work"),
            SetupState::Done
        );
        let huge = InstallProgress {
            bytes: u64::MAX,
            file: Some(cm_instance::FileProgress {
                done: u64::MAX,
                total: 5_000_000_000,
            }),
            ..installing
        };
        let waiting = install_progress(&huge, Some(Duration::from_millis(9_001)));
        assert_eq!(waiting.bytes, u32::MAX);
        assert_eq!(
            (waiting.done, waiting.total),
            (Some(u32::MAX), Some(u32::MAX))
        );
        assert_eq!(waiting.retry_in_seconds, Some(10));
        let waiting = install_progress(&huge, Some(Duration::ZERO));
        assert_eq!(waiting.retry_in_seconds, Some(0));
    }

    #[test]
    fn refused_folders_and_environments_get_their_own_codes() {
        let refused = |reason| {
            instance_error(
                InstanceError::InvalidProject {
                    path: "/Users/me/app".into(),
                    reason,
                },
                "claude1",
            )
        };
        let cases = [
            (Rejection::Changed, ErrorCode::FolderChanged),
            (Rejection::Replaced, ErrorCode::FolderChanged),
            (Rejection::Unresponsive, ErrorCode::FolderUnresponsive),
            (
                Rejection::Unavailable(io::ErrorKind::NotFound.into()),
                ErrorCode::FolderMissing,
            ),
            (
                Rejection::Unavailable(io::ErrorKind::PermissionDenied.into()),
                ErrorCode::FolderAccessDenied,
            ),
            (Rejection::Protected, ErrorCode::FolderForbidden),
            (Rejection::NoLinuxPath, ErrorCode::FolderForbidden),
            (
                Rejection::CoversLinux("/usr".into()),
                ErrorCode::FolderReplacesLinux,
            ),
        ];
        for (reason, code) in cases {
            let error = refused(reason);
            assert_eq!(error.code, code);
            assert_eq!(error.param("path"), Some("/Users/me/app"));
        }
        let error = refused(Rejection::CoversLinux("/usr".into()));
        assert_eq!(error.param("linux_path"), Some("/usr"));
        let error = instance_error(
            InstanceError::InvalidTimezone("Mars/Base".into()),
            "claude1",
        );
        assert_eq!(error.code, ErrorCode::InvalidTimezone);
        assert_eq!(error.param("timezone"), Some("Mars/Base"));
        let error = instance_error(
            InstanceError::InvalidLocale("xx_YY.UTF-8".into()),
            "claude1",
        );
        assert_eq!(error.code, ErrorCode::InvalidLocale);
        assert_eq!(error.param("locale"), Some("xx_YY.UTF-8"));
    }

    #[test]
    fn exit_statuses_follow_the_shell_convention() {
        assert_eq!(exit_status(&GuestExit::Code(7)), ExitStatus::Code(7));
        let signal = |name: &str| GuestExit::Signal {
            name: name.into(),
            core_dumped: false,
        };
        assert_eq!(exit_status(&signal("INT")), ExitStatus::Signal(Signal::Int));
        assert_eq!(exit_status(&signal("USR1")), ExitStatus::Code(138));
        assert_eq!(exit_status(&signal("WEIRD")), ExitStatus::Code(255));
        assert_eq!(exit_status(&GuestExit::Lost), ExitStatus::Code(255));
    }

    #[test]
    fn settings_become_a_spec_without_a_proxy() {
        let resources = resources(&AccountResources::DEFAULT);
        assert_eq!(resources.cpus, 4);
        assert_eq!(resources.memory_mib, 4096);
        assert_eq!(resources.disk_bytes, 32 * GIB);
        assert_eq!(detail(&"x".repeat(700)).chars().count(), MAX_DETAIL_CHARS);
        assert_eq!(detail("a\nb"), "a b");
    }
}
