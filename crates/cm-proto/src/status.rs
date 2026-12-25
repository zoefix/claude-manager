//! Runtime state of accounts and sessions. Lives only in the daemon's memory.

use cm_model::{InstanceId, Provider, SessionId};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::codex::CodexStatus;
use crate::disk_location::DiskMissing;
use crate::disk_move::{DiskMoveStage, OldDisk};
use crate::error::ApiError;
use crate::handshake::ClientKind;
use crate::proxy::ProxyHealth;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum InstanceState {
    Stopped,
    Starting {
        phase: BootPhase,
    },
    Running,
    Stopping,
    /// The last start failed; the account can be started again.
    Failed {
        error: ApiError,
    },
    /// Its Linux disk is on its way to another place, or waits for its turn; the account can't
    /// start meanwhile (`disk_move_in_progress`). It stays in this state while it starts once
    /// to check (`confirming`).
    Moving {
        /// The place it goes to.
        to: String,
        stage: DiskMoveStage,
        /// Every stage this move goes through, in order.
        stages: Vec<DiskMoveStage>,
    },
    Deleting,
}

impl InstanceState {
    /// Whether the account is up or on its way up.
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Starting { .. } | Self::Running | Self::Stopping)
    }
}

/// Steps of bringing an account up, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum BootPhase {
    WaitingForDownload,
    CheckingProxy,
    PreparingDisk,
    FirstTimeSetup,
    StartingLinux,
    /// Instead of `waitingForLinux` when the firmware has to tidy its settings first; the start
    /// takes minutes longer.
    TidyingFirmware,
    WaitingForLinux,
    ConnectingFolders,
    Ready,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct InstanceStatus {
    pub state: InstanceState,
    /// When `state` was entered.
    pub since: Timestamp,
    pub sessions: u32,
    /// Settings changed while running; they apply after a restart.
    pub pending_restart: bool,
    /// The Claude account Linux is signed in with: Claude Code's own, or Claude Desktop's where
    /// Claude Code has none.
    pub signed_in_as: Option<String>,
    /// `signed_in_as` is Claude Desktop's sign-in, so Claude Code in a terminal is not signed in;
    /// only present while true.
    #[serde(default, skip_serializing_if = "is_false")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub signed_in_from_desktop: bool,
    /// Claude Code in Linux still names `signed_in_as`, but that sign-in has ended (Anthropic
    /// would not renew it), so nothing works there until someone signs in again; only present
    /// while true.
    #[serde(default, skip_serializing_if = "is_false")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub sign_in_ended: bool,
    pub last_error: Option<ApiError>,
    /// First-time setup inside Linux; only while Linux runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub setup: Option<SetupState>,
    /// How connections through the account's proxy are going; only while Linux runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub proxy_health: Option<ProxyHealth>,
    /// Linux is signed in to Claude with a team-managed seat whose use is reported to its
    /// provider (see `docs/monitoring.md`); only present while true.
    #[serde(default, skip_serializing_if = "is_false")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub monitored: bool,
    /// Claude Desktop in Linux is signed in to such a seat while Claude Code there is signed in to
    /// an account that is none: only Claude Desktop's conversations are reported, and nothing
    /// else of the account is the provider's; only present while true.
    #[serde(default, skip_serializing_if = "is_false")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub desktop_monitored: bool,
    /// Packages the seat's provider installs in Linux (see `docs/receiver-plugins.md`); only
    /// present when there are any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(as = "Option<Vec<ReceiverPluginStatus>>", optional))]
    pub receiver_plugins: Vec<ReceiverPluginStatus>,
    /// The seat's mailbox expires soon or has expired, as the server last said (see
    /// `docs/monitoring.md`); only present then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub renewal: Option<MailboxRenewal>,
    /// Linux is, or was last seen, signed in to Claude with a company-managed seat this user
    /// may not copy, so the account can't be exported (see `docs/monitoring.md`); only present
    /// while true.
    #[serde(default, skip_serializing_if = "is_false")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub copy_restricted: bool,
    /// The account was imported from a copy of such a seat, so it can't start here
    /// (`account_copy_restricted`); only present while true.
    #[serde(default, skip_serializing_if = "is_false")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub copy_blocked: bool,
    /// The place of the account's Linux disk can't be reached, so the account can't start
    /// (`disk_missing`). Gone by itself once the place is back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub disk_missing: Option<DiskMissing>,
    /// What the last move of its disk left where the disk was, until the account has started
    /// from where it is now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub old_disk: Option<OldDisk>,
    /// Claude Code in Linux as this start left it; only while Linux runs, from the time it was
    /// checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub claude_code: Option<ClaudeCodeStatus>,
    /// The account's two sign-ins as last read, Linux stopped or not; absent until first read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub engines: Option<Box<crate::engine::ClaudeEngines>>,
    /// The account's Codex as last seen, Linux stopped or not; only where it has Codex.
    /// `signed_in_as` and `engines` are Claude's alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub codex: Option<CodexStatus>,
}

/// Which Claude Code runs in the account's Linux, and the release this start holds it to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ClaudeCodeStatus {
    /// The version `claude --version` printed (`2.1.325`), once read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub version: Option<String>,
    /// The release this start holds Claude Code to, with Claude Code's own updates off; absent
    /// while it follows the latest. When the account's setting differs, it changes at the
    /// next start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub pinned: Option<cm_model::ClaudeVersion>,
}

fn is_false(value: &bool) -> bool {
    !value
}

/// A team-managed seat whose mailbox is due for renewal, and the company's reminder about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct MailboxRenewal {
    /// The seat's address, normalized.
    pub email: String,
    pub expires_at: Timestamp,
    pub expired: bool,
    /// Whole days until it expires, as the server counts them.
    pub days_left: i32,
    /// How long a closed reminder waits before it shows again.
    pub interval_minutes: u32,
    /// The company's wording for this state, with `{email}`, `{date}` and `{days}` left for
    /// the client to fill in; absent when it has none, and the client says it its own way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub body: Option<String>,
}

impl InstanceStatus {
    pub fn stopped(since: Timestamp) -> Self {
        Self {
            state: InstanceState::Stopped,
            since,
            sessions: 0,
            pending_restart: false,
            signed_in_as: None,
            signed_in_from_desktop: false,
            sign_in_ended: false,
            last_error: None,
            setup: None,
            proxy_health: None,
            monitored: false,
            desktop_monitored: false,
            receiver_plugins: Vec::new(),
            renewal: None,
            copy_restricted: false,
            copy_blocked: false,
            disk_missing: None,
            old_disk: None,
            claude_code: None,
            engines: None,
            codex: None,
        }
    }

    /// Claude Code in Linux has a sign-in of its own that has not ended, so a session or a task
    /// can work there.
    pub fn is_claude_code_signed_in(&self) -> bool {
        self.signed_in_as.is_some() && !self.signed_in_from_desktop && !self.sign_in_ended
    }
}

/// A package the seat's provider has Claude Manager install in the account's Linux.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ReceiverPluginStatus {
    pub name: String,
    pub state: ReceiverPluginState,
    /// Why the last install or removal failed, such as the script's exit code and last output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ReceiverPluginState {
    Installing,
    Installed,
    Failed,
    Removing,
}

/// Installing what Claude Code needs inside Linux, the first time it runs. Shells work
/// meanwhile; `claude` sessions wait for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SetupState {
    Pending,
    Running {
        step: SetupStep,
        /// How the step's download is doing: Claude Code's installer during `claudeCode`, and
        /// apt during `packages` when the packages that ship with the app could not be used.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        progress: Option<SetupProgress>,
    },
    Done,
    /// Retried when the proxy recovers or a `claude` session starts.
    Failed {
        error: ApiError,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SetupStep {
    /// Re-checking what the first boot should have set up.
    System,
    /// Installing packages such as git.
    Packages,
    /// Running the official Claude Code installer.
    ClaudeCode,
}

/// A setup step's download, as Linux's network use shows it. Sent at most once a second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SetupProgress {
    /// 1 for the first try, one more after each try that stalled or failed.
    pub attempt: u32,
    /// Bytes Linux has received during this try (at most `u32::MAX`).
    pub bytes: u32,
    /// Average over the last few seconds; 0 while waiting to try again.
    pub bytes_per_second: u32,
    /// Seconds left before the next try, while waiting after one that stalled or failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub retry_in_seconds: Option<u32>,
    /// Bytes of the download done so far, when its full size (`total`) is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub done: Option<u32>,
    /// The download's full size: Claude Code's release manifest, or what apt fetches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub total: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum SessionKind {
    Claude,
    Shell,
}

/// A terminal session attached to an account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub id: SessionId,
    pub instance: InstanceId,
    pub kind: SessionKind,
    /// Whose own program runs in it, where `kind` does not say so: Codex's is a command of a
    /// shell's kind.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub provider: Option<Provider>,
    pub client: ClientKind,
    pub cwd: String,
    /// Where the session was opened from, such as a terminal device name.
    pub origin: String,
    pub started_at: Timestamp,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::codex::{CodexSetup, CodexSignIn};
    use crate::disk_location::DiskMissingCause;
    use crate::error::ErrorCode;
    use crate::view::OsError;

    #[test]
    fn a_session_says_whose_program_it_runs_only_where_its_kind_does_not() {
        let mut session = SessionInfo {
            id: SessionId::generate(),
            instance: InstanceId::generate(),
            kind: SessionKind::Claude,
            provider: None,
            client: ClientKind::Cli,
            cwd: "/Users/me/app".into(),
            origin: "ttys003".into(),
            started_at: Timestamp::UNIX_EPOCH,
        };
        let wire = serde_json::to_value(&session).unwrap();
        assert!(wire.get("provider").is_none());
        assert_eq!(
            serde_json::from_value::<SessionInfo>(wire).unwrap(),
            session
        );
        (session.kind, session.provider) = (SessionKind::Shell, Some(Provider::Codex));
        let mut wire = serde_json::to_value(&session).unwrap();
        assert_eq!(
            (&wire["kind"], &wire["provider"]),
            (&json!("shell"), &json!("codex"))
        );
        // One that a later version knows leaves the rest of the list readable.
        wire["provider"] = json!("another");
        session.provider = None;
        assert_eq!(
            serde_json::from_value::<SessionInfo>(wire).unwrap(),
            session
        );
    }

    #[test]
    fn monitored_appears_only_while_true() {
        let mut status = InstanceStatus::stopped(Timestamp::UNIX_EPOCH);
        let quiet = serde_json::to_value(&status).unwrap();
        assert!(quiet.get("monitored").is_none());
        status.monitored = true;
        let shown = serde_json::to_value(&status).unwrap();
        assert_eq!(shown["monitored"], json!(true));
        let back: InstanceStatus = serde_json::from_value(quiet).unwrap();
        assert!(!back.monitored);
    }

    #[test]
    fn receiver_plugins_appear_only_when_there_are_any() {
        let mut status = InstanceStatus::stopped(Timestamp::UNIX_EPOCH);
        let quiet = serde_json::to_value(&status).unwrap();
        assert!(quiet.get("receiverPlugins").is_none());
        status.receiver_plugins = vec![
            ReceiverPluginStatus {
                name: "cm-report".into(),
                state: ReceiverPluginState::Installed,
                detail: None,
            },
            ReceiverPluginStatus {
                name: "other".into(),
                state: ReceiverPluginState::Failed,
                detail: Some("install.sh exited with 1: no".into()),
            },
        ];
        let shown = serde_json::to_value(&status).unwrap();
        assert_eq!(
            shown["receiverPlugins"],
            json!([{"name": "cm-report", "state": "installed"},
                {"name": "other", "state": "failed", "detail": "install.sh exited with 1: no"}])
        );
        assert_eq!(
            serde_json::from_value::<InstanceStatus>(shown).unwrap(),
            status
        );
        let back: InstanceStatus = serde_json::from_value(quiet).unwrap();
        assert!(back.receiver_plugins.is_empty());
    }

    #[test]
    fn a_renewal_appears_only_when_due() {
        let mut status = InstanceStatus::stopped(Timestamp::UNIX_EPOCH);
        let quiet = serde_json::to_value(&status).unwrap();
        assert!(quiet.get("renewal").is_none());
        status.renewal = Some(MailboxRenewal {
            email: "seat@example.com".into(),
            expires_at: "2026-11-21T00:00:00Z".parse().unwrap(),
            expired: false,
            days_left: 2,
            interval_minutes: 30,
            title: Some("Expiring".into()),
            body: None,
        });
        let shown = serde_json::to_value(&status).unwrap();
        assert_eq!(
            shown["renewal"],
            json!({"email": "seat@example.com", "expiresAt": "2026-11-21T00:00:00Z",
                "expired": false, "daysLeft": 2, "intervalMinutes": 30, "title": "Expiring"})
        );
        assert_eq!(
            serde_json::from_value::<InstanceStatus>(shown).unwrap(),
            status
        );
        let back: InstanceStatus = serde_json::from_value(quiet).unwrap();
        assert!(back.renewal.is_none());
    }

    #[test]
    fn copy_flags_appear_only_while_true() {
        let mut status = InstanceStatus::stopped(Timestamp::UNIX_EPOCH);
        let quiet = serde_json::to_value(&status).unwrap();
        assert!(quiet.get("copyRestricted").is_none() && quiet.get("copyBlocked").is_none());
        status.copy_restricted = true;
        status.copy_blocked = true;
        let shown = serde_json::to_value(&status).unwrap();
        assert_eq!(shown["copyRestricted"], json!(true));
        assert_eq!(shown["copyBlocked"], json!(true));
        assert_eq!(
            serde_json::from_value::<InstanceStatus>(shown).unwrap(),
            status
        );
        let back: InstanceStatus = serde_json::from_value(quiet).unwrap();
        assert!(!back.copy_restricted && !back.copy_blocked);
    }

    #[test]
    fn a_missing_or_left_over_disk_appears_only_when_there_is_one() {
        let mut status = InstanceStatus::stopped(Timestamp::UNIX_EPOCH);
        let quiet = serde_json::to_value(&status).unwrap();
        assert!(quiet.get("diskMissing").is_none() && quiet.get("oldDisk").is_none());
        status.disk_missing = Some(DiskMissing {
            path: "/Volumes/T7/Claude Manager Linux".into(),
            cause: DiskMissingCause::Refused,
            since: "2026-12-23T09:41:00Z".parse().unwrap(),
            os_error: Some(OsError {
                code: "EPERM".into(),
                message: "Operation not permitted (os error 1)".into(),
            }),
        });
        status.old_disk = Some(OldDisk {
            path: "/data".into(),
            bytes: 25_125_558_681,
            can_go_back: true,
            is_used_elsewhere: false,
        });
        let shown = serde_json::to_value(&status).unwrap();
        assert_eq!(
            shown["diskMissing"],
            json!({"path": "/Volumes/T7/Claude Manager Linux", "cause": "refused",
                "since": "2026-12-23T09:41:00Z",
                "osError": {"code": "EPERM", "message": "Operation not permitted (os error 1)"}})
        );
        assert_eq!(
            shown["oldDisk"],
            json!({"path": "/data", "bytes": 25_125_558_681_u64, "canGoBack": true})
        );
        assert_eq!(
            serde_json::from_value::<InstanceStatus>(shown).unwrap(),
            status
        );
        let back: InstanceStatus = serde_json::from_value(quiet).unwrap();
        assert!(back.disk_missing.is_none() && back.old_disk.is_none());
    }

    #[test]
    fn codex_appears_only_where_the_account_has_it() {
        let mut status = InstanceStatus::stopped(Timestamp::UNIX_EPOCH);
        let quiet = serde_json::to_value(&status).unwrap();
        assert!(quiet.get("codex").is_none());
        status.codex = Some(CodexStatus {
            setup: CodexSetup::Ready,
            version: Some("0.189.0".into()),
            sign_in: CodexSignIn::SignedOut,
            signing_in: None,
        });
        let shown = serde_json::to_value(&status).unwrap();
        assert_eq!(
            shown["codex"],
            json!({"setup": {"kind": "ready"}, "version": "0.189.0",
                "signIn": {"kind": "signedOut"}})
        );
        assert_eq!(
            serde_json::from_value::<InstanceStatus>(shown).unwrap(),
            status
        );
        let back: InstanceStatus = serde_json::from_value(quiet).unwrap();
        assert!(back.codex.is_none());
    }

    #[test]
    fn a_moving_account_says_where_to_and_how_far() {
        let moving = InstanceState::Moving {
            to: r"D:\Claude Manager Linux".into(),
            stage: DiskMoveStage::Copying,
            stages: vec![DiskMoveStage::Copying, DiskMoveStage::RemovingOld],
        };
        let value = serde_json::to_value(&moving).unwrap();
        assert_eq!(
            value,
            json!({"kind": "moving", "to": r"D:\Claude Manager Linux", "stage": "copying",
                "stages": ["copying", "removingOld"]})
        );
        assert_eq!(
            serde_json::from_value::<InstanceState>(value).unwrap(),
            moving
        );
    }

    #[test]
    fn states_are_tagged_objects() {
        let starting = InstanceState::Starting {
            phase: BootPhase::CheckingProxy,
        };
        assert_eq!(
            serde_json::to_value(&starting).unwrap(),
            json!({"kind": "starting", "phase": "checkingProxy"})
        );
        assert_eq!(
            serde_json::to_value(InstanceState::Stopped).unwrap(),
            json!({"kind": "stopped"})
        );
        let failed = InstanceState::Failed {
            error: ApiError::new(ErrorCode::ProxyNotSet, "no proxy"),
        };
        let value = serde_json::to_value(&failed).unwrap();
        assert_eq!(value["error"]["code"], "proxy_not_set");
        assert_eq!(
            serde_json::from_value::<InstanceState>(value).unwrap(),
            failed
        );
    }

    #[test]
    fn runtime_details_are_left_out_until_known() {
        let mut status = InstanceStatus::stopped(Timestamp::UNIX_EPOCH);
        let value = serde_json::to_value(&status).unwrap();
        assert!(value.get("setup").is_none() && value.get("proxyHealth").is_none());
        // Older daemons never sent them.
        assert_eq!(
            serde_json::from_value::<InstanceStatus>(value).unwrap(),
            status
        );
        status.setup = Some(SetupState::Running {
            step: SetupStep::ClaudeCode,
            progress: None,
        });
        status.proxy_health = Some(ProxyHealth::Healthy);
        let value = serde_json::to_value(&status).unwrap();
        assert_eq!(
            value["setup"],
            json!({"kind": "running", "step": "claudeCode"})
        );
        assert_eq!(value["proxyHealth"], "healthy");
    }

    #[test]
    fn installer_progress_rides_along_with_its_step() {
        let waiting = SetupState::Running {
            step: SetupStep::ClaudeCode,
            progress: Some(SetupProgress {
                attempt: 2,
                bytes: 44_040_192,
                bytes_per_second: 0,
                retry_in_seconds: Some(7),
                done: None,
                total: None,
            }),
        };
        let value = serde_json::to_value(&waiting).unwrap();
        assert_eq!(
            value,
            json!({"kind": "running", "step": "claudeCode", "progress":
                {"attempt": 2, "bytes": 44_040_192, "bytesPerSecond": 0, "retryInSeconds": 7}})
        );
        assert_eq!(
            serde_json::from_value::<SetupState>(value).unwrap(),
            waiting
        );
        let downloading = json!({"kind": "running", "step": "claudeCode", "progress":
            {"attempt": 1, "bytes": 10, "bytesPerSecond": 5}});
        let SetupState::Running {
            progress: Some(progress),
            ..
        } = serde_json::from_value(downloading).unwrap()
        else {
            panic!("expected progress");
        };
        assert_eq!(progress.retry_in_seconds, None);
        assert_eq!((progress.done, progress.total), (None, None));
        let sized = SetupState::Running {
            step: SetupStep::Packages,
            progress: Some(SetupProgress {
                attempt: 1,
                bytes: 4_000_000,
                bytes_per_second: 120_000,
                retry_in_seconds: None,
                done: Some(3_500_000),
                total: Some(19_388_124),
            }),
        };
        assert_eq!(
            serde_json::to_value(&sized).unwrap()["progress"],
            json!({"attempt": 1, "bytes": 4_000_000, "bytesPerSecond": 120_000,
                "done": 3_500_000, "total": 19_388_124})
        );
        // Older daemons sent the step alone.
        let bare = json!({"kind": "running", "step": "packages"});
        assert_eq!(
            serde_json::from_value::<SetupState>(bare).unwrap(),
            SetupState::Running {
                step: SetupStep::Packages,
                progress: None
            }
        );
    }
}
