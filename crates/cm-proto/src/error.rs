use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

macro_rules! error_codes {
    ($($(#[$meta:meta])* $variant:ident = $code:literal,)+) => {
        /// Why a request failed. Codes are part of the protocol and are never renamed;
        /// user-facing text for each lives in the error catalogs.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
        pub enum ErrorCode {
            $($(#[$meta])* #[serde(rename = $code)] $variant,)+
        }

        impl ErrorCode {
            pub const ALL: &[ErrorCode] = &[$(Self::$variant,)+];

            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $code,)+
                }
            }
        }
    };
}

error_codes! {
    InvalidRequest = "invalid_request",
    NotFound = "not_found",
    Busy = "busy",
    Internal = "internal",
    Cancelled = "cancelled",
    /// Produced by clients when the daemon connection is lost.
    Disconnected = "disconnected",
    IncompatibleVersion = "incompatible_version",
    InvalidName = "invalid_name",
    NameTaken = "name_taken",
    InvalidHost = "invalid_host",
    InvalidPort = "invalid_port",
    InvalidResources = "invalid_resources",
    InvalidTimezone = "invalid_timezone",
    InvalidLocale = "invalid_locale",
    /// Not a Claude Code version number (`version`); one looks like `2.1.325`.
    InvalidClaudeVersion = "invalid_claude_version",
    /// A Claude Code version (`version`) older than the oldest Claude Manager supports
    /// (`minimum`).
    ClaudeVersionTooOld = "claude_version_too_old",
    ConfirmationMismatch = "confirmation_mismatch",
    ProxyUnreachable = "proxy_unreachable",
    ProxyAuthFailed = "proxy_auth_failed",
    ProxyRejected = "proxy_rejected",
    ProxyTimeout = "proxy_timeout",
    ProxyInUse = "proxy_in_use",
    ProxyNotSet = "proxy_not_set",
    /// The account's proxy came with an imported account copy and is managed by the company:
    /// it cannot be changed, removed, or used for anything else.
    ProxyManaged = "proxy_managed",
    /// A share link or Xray outbound that cannot be read or asks for something unsupported.
    ProxyLinkInvalid = "proxy_link_invalid",
    /// The bundled Xray-core is missing or could not start for this proxy.
    ProxyCoreFailed = "proxy_core_failed",
    /// A proxy (`proxy`) goes through another one first, which can't be reached: `front`, or,
    /// without a `front`, a front node pasted together with the proxy.
    ProxyFrontUnreachable = "proxy_front_unreachable",
    /// The proxies in front of `proxy` work (`front` is the nearest one, when it has a name),
    /// but it does not answer through them.
    ProxyExitUnreachable = "proxy_exit_unreachable",
    /// The proxy (`proxy`) accepted the sign-in through its front proxies, but reaches nothing.
    ProxyExitNoInternet = "proxy_exit_no_internet",
    /// A proxy can't go through the chosen one first (`reason`: `loop`, `too_many`, `servers`,
    /// `udp`), or the two don't fit into an exported account (`export_size`).
    ProxyFrontInvalid = "proxy_front_invalid",
    /// The account's proxy (`proxy`) works, but nothing says where it exits, so the account's
    /// time zone is unknown and it did not start.
    ProxyLocationUnknown = "proxy_location_unknown",
    VirtualizationUnavailable = "virtualization_unavailable",
    VmStartFailed = "vm_start_failed",
    VmCrashed = "vm_crashed",
    GuestUnreachable = "guest_unreachable",
    /// The Linux of `account` did not take its time zone, so the account was stopped again
    /// instead of going on with an earlier one.
    TimezoneNotSet = "timezone_not_set",
    NotEnoughDisk = "not_enough_disk",
    /// The place of the account's Linux disk (`path`) can't be reached (`reason`: a
    /// `DiskMissingCause` in snake case, such as `not_connected`), so `account` can't start.
    DiskMissing = "disk_missing",
    /// Accounts' Linux disks can't go in a folder (`path`; `reason`, and what goes with some of
    /// them, are in `docs/protocol.md`).
    DiskLocationUnusable = "disk_location_unusable",
    /// Moving the Linux disk of `account` to `path` stopped, and it is still where it was
    /// (`reason`: `mismatch` when the copy differs from the original, `target_lost` when the disk
    /// it goes to went away, `target_full` when that filled up, `copy` when reading or writing
    /// failed otherwise, with `detail`).
    DiskMoveFailed = "disk_move_failed",
    /// The Linux disk of `account` is on its way to another place, or waits for its turn; what
    /// needs the disk to stay waits until that is done.
    DiskMoveInProgress = "disk_move_in_progress",
    InstanceNotRunning = "instance_not_running",
    ClaudeNotInstalled = "claude_not_installed",
    /// The account is held to a Claude Code version (`version`) that has not been released, so
    /// it could not be installed in `account`.
    ClaudeVersionUnavailable = "claude_version_unavailable",
    /// Switching the Claude Code already installed in `account` to the release it is held to
    /// (`version`) failed; the version installed before is still there (`detail`: why).
    ClaudeVersionSwitchFailed = "claude_version_switch_failed",
    ComponentMissing = "component_missing",
    DownloadFailed = "download_failed",
    ChecksumMismatch = "checksum_mismatch",
    FolderNotShared = "folder_not_shared",
    FolderMissing = "folder_missing",
    FolderChanged = "folder_changed",
    FolderForbidden = "folder_forbidden",
    /// On the Mac a shared folder appears in Linux at its own path, and this one would cover
    /// one of Linux's own folders (`linux_path`).
    FolderReplacesLinux = "folder_replaces_linux",
    FolderAccessDenied = "folder_access_denied",
    NotADirectory = "not_a_directory",
    TooManyFolders = "too_many_folders",
    /// The folder lies inside a shared folder that some of the accounts can't see.
    FolderInsideShared = "folder_inside_shared",
    /// The folder contains shared folders; sharing it needs consent to replace them.
    FolderContainsShared = "folder_contains_shared",
    /// An account's own folder would lie inside, or contain, shared folders (`folder`), so it
    /// can't be shared with that account alone. Nothing was changed.
    WorkspaceOverlapsShared = "workspace_overlaps_shared",
    ShortcutConflict = "shortcut_conflict",
    ShortcutDirNotOnPath = "shortcut_dir_not_on_path",
    ShortcutDirNotWritable = "shortcut_dir_not_writable",
    ShellConfigNotWritable = "shell_config_not_writable",
    KeychainDenied = "keychain_denied",
    KeychainFailed = "keychain_failed",
    LoginExpired = "login_expired",
    /// The engine's account (`engine`, `email`) needs the person to authorize Claude Code once
    /// (`engine.authorize`); nothing was started.
    EngineNotAuthorized = "engine_not_authorized",
    /// Nobody is signed in to the engine (`engine`).
    EngineSignedOut = "engine_signed_out",
    /// The engine's sign-in (`engine`, `email`) ended.
    EngineSignInEnded = "engine_sign_in_ended",
    LoginCallbackFailed = "login_callback_failed",
    GuiUnavailable = "gui_unavailable",
    BackupWrongPassword = "backup_wrong_password",
    BackupCorrupt = "backup_corrupt",
    BackupUnsupportedVersion = "backup_unsupported_version",
    BackupPasswordTooShort = "backup_password_too_short",
    /// The backup file exists and replacing it was not requested.
    BackupFileExists = "backup_file_exists",
    AccountArchiveConflict = "account_archive_conflict",
    AccountArchiveUnsupported = "account_archive_unsupported",
    /// The account's files changed while a copy of it was being made.
    AccountArchiveSourceChanged = "account_archive_source_changed",
    /// The account is signed in to Claude with a company-managed seat (a listed mailbox), and
    /// this user may not export, import or run a copy of it (`docs/monitoring.md`, 「帳號副本」).
    AccountCopyRestricted = "account_copy_restricted",
    /// A copy of the account leaves `count` folders of `codex --worktree` behind, whose changes
    /// may be nowhere else, and going on without them was not requested. Nothing was copied.
    CodexWorktreesLeftOut = "codex_worktrees_left_out",
    /// Codex keeps its sign-in in the keyring of the account's Linux, among what else is there: no
    /// copy could leave it out, so none is made while somebody is signed in to Codex that way.
    CodexSignInInKeyring = "codex_sign_in_in_keyring",
    /// Another program holds a file Claude Manager needs (`item`: `linux_disk`,
    /// `account_files`, `archive_file`, `workspace`), such as an antivirus scan, a backup tool or
    /// a Linux that is still closing.
    FileInUse = "file_in_use",
    /// The file name or its folder's path is too long, or uses characters the disk does not
    /// accept.
    FileNameInvalid = "file_name_invalid",
    /// The disk cannot hold a single file this large, such as a FAT32 drive and its 4 GB.
    FileTooLarge = "file_too_large",
    /// Versions up to 0.1.62 sent it when their browser files were missing or failed their
    /// check; no longer sent.
    BrowserCoreDamaged = "browser_core_damaged",
    /// Nobody is signed in to Claude Manager.
    AuthRequired = "auth_required",
    /// The Claude Manager server did not answer.
    ServerUnreachable = "server_unreachable",
    EmailTaken = "email_taken",
    EmailNotRegistered = "email_not_registered",
    EmailCodeInvalid = "email_code_invalid",
    EmailCodeExpired = "email_code_expired",
    /// Too many attempts; `retryAfter` seconds to wait.
    RateLimited = "rate_limited",
    TurnstileFailed = "turnstile_failed",
    UserBanned = "user_banned",
    AvatarInvalid = "avatar_invalid",
    /// This version is below the minimum the server accepts (`minimumVersion`).
    UpdateRequired = "update_required",
    /// A downloaded update did not match its signed release (signature, size or digest).
    UpdateInvalid = "update_invalid",
    /// Checking, downloading or installing an update failed (`detail`).
    UpdateFailed = "update_failed",
    /// The app runs from a place it can't change (macOS: a translocated copy, a disk image,
    /// a read-only or locked folder), so it can't replace itself (`path`: the app on disk;
    /// `applications`: where moving it would put it, only when moving it there can work).
    UpdateLocationReadOnly = "update_location_read_only",
    /// Moving the app into the Applications folder failed (`detail`).
    AppMoveFailed = "app_move_failed",
    /// The proxy works, but no service told its exit address through it.
    ExitIpUnavailable = "exit_ip_unavailable",
    /// The disk holding a shared folder did not answer in time.
    FolderUnresponsive = "folder_unresponsive",
    /// The git guard's file changed after it was reverted; restoring would overwrite that.
    GuardFileChanged = "guard_file_changed",
    /// The git guard item was already put back, or its saved copy is gone.
    GuardNotRestorable = "guard_not_restorable",
    /// `~/.claude/CLAUDE.md` changed after it was read; saving would overwrite that.
    InstructionsChanged = "instructions_changed",
    /// `~/.claude/CLAUDE.md` is a link, not a regular file, not UTF-8 text, or its folder is
    /// not the user's own; Claude Manager neither follows nor replaces it.
    InstructionsUnsupported = "instructions_unsupported",
    /// `~/.claude/CLAUDE.md` is, or would become, larger than `limit`.
    InstructionsTooLarge = "instructions_too_large",
    /// SSH access is not turned on for the account, so nothing may connect that way.
    SshAccessDisabled = "ssh_access_disabled",
    /// The user's SSH settings (`file`) can't be changed safely, so nothing was changed.
    SshConfigNotWritable = "ssh_config_not_writable",
    /// The user's own SSH settings already define a host named `alias`.
    SshAliasConflict = "ssh_alias_conflict",
    /// This computer has no `ssh` program to connect with.
    SshClientMissing = "ssh_client_missing",
    /// The server showed a host key (`fingerprint`) nobody trusted yet.
    SshHostKeyUnknown = "ssh_host_key_unknown",
    /// The server's host key (`fingerprint`) is not the trusted one (`expected`).
    SshHostKeyChanged = "ssh_host_key_changed",
    /// The server refused to let `user` sign in.
    SshAuthFailed = "ssh_auth_failed",
    /// No SSH connection to `host` (`detail` says why: refused, timed out, name not found…).
    SshConnectFailed = "ssh_connect_failed",
    /// The private key could not be used (`detail`).
    SshKeyInvalid = "ssh_key_invalid",
    /// The private key is protected by a passphrase that was not given or is wrong.
    SshKeyPassphraseRequired = "ssh_key_passphrase_required",
    /// The key could not be added to the server's `authorized_keys` (`detail`).
    SshKeyInstallFailed = "ssh_key_install_failed",
    /// Another server (`name`) connects through this one.
    SshServerInUse = "ssh_server_in_use",
    /// An SSH server's `name` is not 1–64 letters, digits, dots, underscores or hyphens.
    SshServerNameInvalid = "ssh_server_name_invalid",
    /// A bug report and its attachments come to `size` bytes, more than the server takes
    /// (`limit`).
    FeedbackTooLarge = "feedback_too_large",
    /// The conversation is open, so it can't be deleted: `place` is `thisComputer` (this
    /// computer's own Claude Code), `account` (another account, named `name`) or `linux` (this
    /// account's Linux, which the person did not agree to stop or which did not stop).
    ConversationInUse = "conversation_in_use",
    /// The change was made against a version that is no longer the latest: another window
    /// saved first (`chatHost.update`'s `revision`, now `revision`).
    Conflict = "conflict",
    /// This computer already has as many paired phones as it may (`limit`).
    PhoneLimitReached = "phone_limit_reached",
    /// The person closed the system's verification dialog; nothing changed.
    PresenceCancelled = "presence_cancelled",
    /// The system did not verify the person (`reason`: `failed` when what they gave was not
    /// right or the method is locked, `notShown` when no dialog could be shown, `system` when
    /// the system's verification failed to run); nothing changed.
    PresenceFailed = "presence_failed",
    /// Nobody answered the system's verification dialog within `seconds`; nothing changed.
    PresenceTimedOut = "presence_timed_out",
    /// The Claude Manager server has phone remote control switched off for everyone for now
    /// (`retryAfter` seconds until it is worth asking again).
    PhoneRemoteOff = "phone_remote_off",
    /// Claude Desktop could not be installed in `account`'s Linux; `reason` is `signing_key`
    /// when the repository's key was not the pinned one, `download` when downloading failed.
    DesktopInstallFailed = "desktop_install_failed",
    /// Anthropic builds no Claude Desktop for the `architecture` of `account`'s Linux.
    DesktopUnsupported = "desktop_unsupported",
    /// The password of Claude Desktop's keyring could not be read from this computer's
    /// keychain or saved there.
    DesktopKeyringFailed = "desktop_keyring_failed",
    /// Not in this version of the app yet: a method still to come, or installing from the
    /// store in a build that does not carry the store's key.
    Unavailable = "unavailable",
    /// The plugin store is not open to the signed-in person.
    StoreClosed = "store_closed",
    /// The store's staff stopped the signed-in person commenting, rating and reporting until
    /// `until`, when there is one.
    Muted = "muted",
    /// The store's staff suspended the signed-in person: no commenting, rating, reporting or
    /// applying to be a developer until `until`, when there is one.
    StoreSuspended = "store_suspended",
    /// The plugin was taken off the store (`reason`: `delisted`, `disabled` or `deleted`).
    PluginUnavailable = "plugin_unavailable",
    /// Its publisher is working on the plugin: only people who have it installed get it now.
    PluginMaintenance = "plugin_maintenance",
    /// Only people who installed a plugin once may rate it.
    PluginNotInstalled = "plugin_not_installed",
    /// A plugin's package failed its checks (`reason`), so nothing was installed.
    PluginPackageInvalid = "plugin_package_invalid",
    /// The store's blocklist stops this plugin or version.
    PluginBlocked = "plugin_blocked",
    /// The plugin needs a newer version of the app (`minimum`).
    PluginNeedsNewerApp = "plugin_needs_newer_app",
    /// The plugin has no program for this kind of computer.
    PluginUnsupported = "plugin_unsupported",
    /// The plugin did not start once installed, updated, restored or turned on; what was
    /// there before is back (`reason` for the log).
    PluginStartFailed = "plugin_start_failed",
    /// Developer mode is only for developers at the store (`reason`: `signedOut`, `checking`,
    /// `unknown` when the store could not be asked, `notDeveloper`, `suspended`).
    NotDeveloper = "not_developer",
    /// Developer mode is off on this computer.
    DeveloperModeOff = "developer_mode_off",
    /// This computer has nothing the system can verify the person with (no login password on
    /// macOS, Windows Hello not set up), so what needs it stays off.
    PresenceUnavailable = "presence_unavailable",
    /// A plugin's conversation stopped at Claude Code's question whether to trust its folder,
    /// which only the person answers: it ended. Opening the folder once in an ordinary
    /// conversation and trusting it there lets a plugin's start it.
    FolderNotTrusted = "folder_not_trusted",
    /// An application to be a developer at the store is already waiting for its review.
    ApplicationPending = "application_pending",
    /// The signed-in person is a developer at the store already.
    AlreadyDeveloper = "already_developer",
    /// The store suspended the signed-in person as a developer: they can read what is theirs
    /// but not change it.
    DeveloperSuspended = "developer_suspended",
    /// The developer has as many developer keys in use as the store allows (`limit`).
    TooManyKeys = "too_many_keys",
    /// Voice input lacks a setting or key (`part`: `asr` or `llm`; `field`: `key`, `model` or
    /// `address`).
    VoiceNotConfigured = "voice_not_configured",
    /// The speech recognition or language model service refused the key (`part`).
    VoiceAuthFailed = "voice_auth_failed",
    /// The service's quota, balance or rate limit is used up (`part`).
    VoiceQuotaExceeded = "voice_quota_exceeded",
    /// The service could not be reached (`part`, `host`; `detail` says why: name lookup,
    /// connect, TLS, the proxy).
    VoiceUnreachable = "voice_unreachable",
    /// The service stopped answering in time (`part`).
    VoiceTimeout = "voice_timeout",
    /// Nothing was recognized in the recording.
    VoiceNoSpeech = "voice_no_speech",
    /// The service failed in another way (`part`; `code`: its own error code or the HTTP
    /// status; `detail`).
    VoiceServiceFailed = "voice_service_failed",
    /// The recording reached the ten-minute limit.
    VoiceTooLong = "voice_too_long",
    /// The language model service lists no models at that address (HTTP 404, 405 or 501, or
    /// an answer that is no model list); the model is typed in instead.
    VoiceModelsUnsupported = "voice_models_unsupported",
    /// The speech recognition key is valid but the resource (`resource`) is not enabled for it
    /// (not granted or not activated in the console).
    VoiceResourceNotGranted = "voice_resource_not_granted",
    /// As many of the person's conversations run at once as may (`limit`); ended ones do not
    /// count. Closing the tab of a running one ends it and makes room.
    ChatLimitReached = "chat_limit_reached",
    /// This computer's folder of conversations is not mounted in the account's Linux, whose own
    /// copy of the conversation to go on with may be an old one: nothing was started.
    ConversationsNotMounted = "conversations_not_mounted",
    /// The account does not have what was asked for (`provider`: `Claude` or `Codex`).
    ProviderMissing = "provider_missing",
    /// Codex is not installed in the account's Linux yet, or could not be.
    CodexNotInstalled = "codex_not_installed",
    /// Codex's own service in the account's Linux does not start, or stopped answering.
    CodexServerFailed = "codex_server_failed",
    /// Nobody is signed in to the account's Codex, or that sign-in ended.
    CodexSignedOut = "codex_signed_out",
    /// Codex refuses the person's own `~/.codex/config.toml` (`reason`: its words, with the
    /// line).
    CodexSettingsBroken = "codex_settings_broken",
    /// Nobody finished signing in to Codex in time, and it was given up.
    CodexSignInTimedOut = "codex_sign_in_timed_out",
    /// ChatGPT does not let this person sign in to Codex with a code.
    CodexDeviceCodeOff = "codex_device_code_off",
    /// Taking Codex out of an account failed (`detail`): the account has it still, and removing it
    /// again goes on from there. With `reason: linked` the person's `~/.codex`, which was to go
    /// too, leads to another folder, and nothing was touched.
    CodexNotRemoved = "codex_not_removed",
    /// The same of Claude: with `reason: linked` it is `~/.claude`, or one of Claude Desktop's
    /// folders, that leads elsewhere.
    ClaudeNotRemoved = "claude_not_removed",
    /// Codex has the conversation in its archive: it goes on once it is brought back.
    CodexConversationArchived = "codex_conversation_archived",
    /// Codex does not have the conversation any more. What was kept of it can still be read, and
    /// nobody can go on with it.
    CodexConversationMissing = "codex_conversation_missing",
    /// The git worktree a conversation was to begin in could not be made or opened (`reason`: why,
    /// in one word; `detail`: git's own words, where it had any). The conversation did not begin.
    WorktreeFailed = "worktree_failed",
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An error as sent over the wire.
///
/// `message` is English and meant for logs; people see the catalog text for `code`,
/// filled in from `params`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[error("{code}: {message}")]
pub struct ApiError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
}

impl ApiError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            params: BTreeMap::new(),
        }
    }

    #[must_use]
    pub fn with_param(mut self, key: &str, value: impl fmt::Display) -> Self {
        self.params.insert(key.to_owned(), value.to_string());
        self
    }

    pub fn param(&self, key: &str) -> Option<&str> {
        self.params.get(key).map(String::as_str)
    }

    pub fn invalid_request(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidRequest, message)
    }

    pub fn not_found(what: &str, reference: impl fmt::Display) -> Self {
        Self::new(
            ErrorCode::NotFound,
            format!("{what} {reference} was not found"),
        )
        .with_param("what", what)
        .with_param("reference", reference)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Internal, message)
    }

    pub fn disconnected() -> Self {
        Self::new(
            ErrorCode::Disconnected,
            "the connection to the daemon was lost",
        )
    }

    /// Why `text` can't be the Claude Code release an account is held to, as the daemon and the
    /// command line tool both say it.
    pub fn claude_version(text: &str, problem: cm_model::ClaudeVersionError) -> Self {
        let message = problem.to_string();
        match problem {
            cm_model::ClaudeVersionError::Format => {
                let shown: String = text
                    .trim()
                    .chars()
                    .filter(|character| !character.is_control())
                    .take(MAX_SHOWN_VERSION)
                    .collect();
                Self::new(ErrorCode::InvalidClaudeVersion, message).with_param("version", shown)
            }
            cm_model::ClaudeVersionError::TooOld { version, minimum } => {
                Self::new(ErrorCode::ClaudeVersionTooOld, message)
                    .with_param("version", version)
                    .with_param("minimum", minimum)
            }
        }
    }
}

/// The longest part of an unusable version echoed back to the user.
const MAX_SHOWN_VERSION: usize = 32;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_serialize_as_their_snake_case_names() {
        for code in ErrorCode::ALL {
            let json = serde_json::to_string(code).unwrap();
            assert_eq!(json, format!("\"{}\"", code.as_str()));
            assert_eq!(serde_json::from_str::<ErrorCode>(&json).unwrap(), *code);
        }
    }

    #[test]
    fn unusable_claude_versions_say_why_with_what_was_typed() {
        let problem = |text: &str| {
            let refused = cm_model::ClaudeVersion::parse(text.trim()).unwrap_err();
            ApiError::claude_version(text, refused)
        };
        let format = problem(" 2.1\u{7}x ");
        assert_eq!(format.code, ErrorCode::InvalidClaudeVersion);
        assert_eq!(format.param("version"), Some("2.1x"));
        let long = problem(&"9".repeat(80));
        assert_eq!(long.param("version").map(str::len), Some(MAX_SHOWN_VERSION));
        let old = problem("2.1.300");
        assert_eq!(old.code, ErrorCode::ClaudeVersionTooOld);
        assert_eq!(old.param("version"), Some("2.1.300"));
        assert_eq!(old.param("minimum"), Some("2.1.325"));
    }

    #[test]
    fn errors_omit_empty_params() {
        let error = ApiError::new(ErrorCode::Busy, "accounts are running");
        assert_eq!(
            serde_json::to_string(&error).unwrap(),
            r#"{"code":"busy","message":"accounts are running"}"#
        );
        let error = error.with_param("count", 2);
        assert_eq!(error.param("count"), Some("2"));
    }
}
