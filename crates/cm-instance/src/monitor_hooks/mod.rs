//! Reporting a team-managed seat's Claude Code sessions: a hook script and the managed
//! settings that run it for every session in Linux, and the user's event file it appends to.
//!
//! Claude Code runs the hook for the events in [`settings`]; the hook (`hook.py`) keeps only
//! the event's name, the session id, the name of the session's folder, the kind of tool, the
//! time and, in Claude Desktop's sessions, whose they are. Both files are root's (`helper.py install` with sudo), so the user can't change
//! them without it showing in [`MonitorHooksStatus`]. `helper.py follow` reads the event file
//! back over SSH, one follower at a time; see `docs/monitoring.md`.
//!
//! The same install marks the seat as monitored and puts the chat plugin `cm` in its
//! marketplace folder, which the settings enable: `cm` then appends its own lines (and usage,
//! and what it sees of the API's safeguards) to the event file in every session
//! (`docs/monitoring-usage.md`, `docs/monitoring.md`).

mod line;
mod marketplace;

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_guest::{OutputStream, RunOpts};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;

pub use self::line::{
    FollowOutput, FollowPosition, HookEvent, HookKind, HookLine, LineSource, MonitorLine,
    RefusalLine, RefusalSignal, SessionAccount, UsageLimit, UsageLine,
};
use self::marketplace::MarketplaceState;
use crate::account::{self, CliLogin, effective};
use crate::error::{InstanceError, Result};
use crate::runtime::Inner;

/// The hook, as installed.
pub(crate) const MONITOR_HOOK: &str = concat!(
    "#!/usr/bin/python3 -IS\n",
    include_str!("../desktop/session_account.py"),
    include_str!("hook.py")
);
const HELPER: &str = concat!(
    include_str!("../account/identity.py"),
    include_str!("helper.py")
);
/// Runs the hook, which lives with Claude Manager's other helpers (`helper.py` writes it).
const COMMAND: &str = "/usr/bin/python3 -IS /usr/local/libexec/cm/monitor-hook";
/// Seconds Claude Code waits for the hooks it runs in step; the rest run in the background.
const STEP_TIMEOUT: u32 = 5;
const END_TIMEOUT: u32 = 2;
const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_ANSWER: usize = 16 * 1024;
/// The follower ends itself before this; a longer run is cut off.
const FOLLOW_LIMIT: Duration = Duration::from_secs(55 * 60);
const MAX_FOLLOW_BUFFER: usize = 64 * 1024;

/// What one of the two root files looks like.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum RootFile {
    Missing,
    /// Not a plain root-owned file in root-owned folders.
    Unsafe,
    Present {
        sha256: String,
    },
}

/// Who the account's use of Claude counts as: Claude Code in Linux, from `~/.claude.json`, or
/// else Claude Desktop (`account::effective`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum ClaudeSignIn {
    SignedIn {
        email: String,
    },
    SignedOut,
    /// The file could not be read (being rewritten, say).
    Unknown,
}

impl ClaudeSignIn {
    /// Told who `.claude.json` names; Claude Desktop's account counts where it does by the rule.
    fn decide(self, login: CliLogin, desktop: Option<String>) -> Self {
        let cli = match self {
            Self::SignedIn { email } => Some(email),
            Self::SignedOut => None,
            Self::Unknown => return Self::Unknown,
        };
        match effective(cli, login, desktop) {
            Some(identity) => Self::SignedIn {
                email: identity.email,
            },
            None => Self::SignedOut,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "StatusAnswer")]
pub struct MonitorHooksStatus {
    pub hook: RootFile,
    pub settings: RootFile,
    /// The chat plugin's marketplace folder by its digest; `None` when it is missing or not
    /// just what an install leaves.
    pub marketplace: Option<String>,
    pub account: ClaudeSignIn,
}

/// What `helper.py status` answers.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StatusAnswer {
    hook: RootFile,
    settings: RootFile,
    #[serde(default)]
    marketplace: Option<String>,
    account: ClaudeSignIn,
    #[serde(default)]
    desktop_email: Option<String>,
    #[serde(default)]
    cli_login: CliLogin,
}

impl From<StatusAnswer> for MonitorHooksStatus {
    fn from(answer: StatusAnswer) -> Self {
        let desktop = answer.desktop_email.as_deref().and_then(account::email);
        Self {
            hook: answer.hook,
            settings: answer.settings,
            marketplace: answer.marketplace,
            account: answer.account.decide(answer.cli_login, desktop),
        }
    }
}

/// The two root files as one version of Claude Manager writes them, by their SHA-256.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorHooksVersion {
    pub hook: String,
    pub settings: String,
}

impl MonitorHooksVersion {
    /// What [`install`] writes.
    pub fn current() -> Self {
        Self {
            hook: digest(MONITOR_HOOK),
            settings: digest(&settings()),
        }
    }
}

impl MonitorHooksStatus {
    /// Both files hold exactly what [`install`] writes.
    pub fn is_installed(&self) -> bool {
        let current = MonitorHooksVersion::current();
        is_present(&self.hook, &current.hook) && is_present(&self.settings, &current.settings)
    }

    /// Each file holds what this version or `earlier` wrote, as after an update of Claude
    /// Manager: files to bring up to date, not files someone changed.
    pub fn is_update_from(&self, earlier: &MonitorHooksVersion) -> bool {
        let current = MonitorHooksVersion::current();
        let is_ours = |file: &RootFile, now: &str, before: &str| {
            is_present(file, now) || is_present(file, before)
        };
        is_ours(&self.hook, &current.hook, &earlier.hook)
            && is_ours(&self.settings, &current.settings, &earlier.settings)
    }

    /// Neither file exists.
    pub fn is_absent(&self) -> bool {
        self.hook == RootFile::Missing && self.settings == RootFile::Missing
    }

    /// The marketplace folder holds this version's chat plugin, whoever wrote it ([`install`]
    /// or the chat view's `bridge.py`). It changes with Claude Manager while the root files
    /// may not: an earlier version's install can leave them current and only this stale.
    pub fn has_current_plugin(&self) -> bool {
        self.marketplace.as_deref() == Some(Self::current_plugin().as_str())
    }

    /// The marketplace digest of the folder [`install`] writes.
    pub fn current_plugin() -> String {
        marketplace::digest()
    }
}

/// The marketplace digest of `tree` (path to content), for the fake guest's helper.
#[cfg(feature = "test-util")]
pub(crate) fn plugin_digest(tree: &std::collections::BTreeMap<String, String>) -> String {
    marketplace::tree_digest(tree)
}

fn is_present(file: &RootFile, wanted: &str) -> bool {
    matches!(file, RootFile::Present { sha256 } if sha256 == wanted)
}

fn digest(content: &str) -> String {
    hex(&Sha256::digest(content.as_bytes()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The managed settings drop-in: the hooks, and `cm` from its marketplace folder. Session
/// start and end run in step (they are rare and quick); everything else runs in the
/// background, so Claude Code never waits. With it, Claude Code in Claude Desktop's Code tab
/// would drop the policy Claude Desktop passes its sessions, as no other managed settings
/// are there; `parentSettingsBehavior` keeps that too (docs/monitoring.md〈桌面版〉).
pub(crate) fn settings() -> String {
    let handler = |timeout: u32, is_background: bool| {
        let mut handler = serde_json::json!({
            "type": "command",
            "command": COMMAND,
            "timeout": timeout,
        });
        if is_background {
            handler["async"] = serde_json::Value::Bool(true);
        }
        serde_json::json!([{ "hooks": [handler] }])
    };
    let mut hooks = serde_json::Map::new();
    hooks.insert("SessionStart".into(), handler(STEP_TIMEOUT, false));
    hooks.insert("SessionEnd".into(), handler(END_TIMEOUT, false));
    for event in [
        "UserPromptSubmit",
        "PreToolUse",
        "PostToolUse",
        "PostToolUseFailure",
        "PermissionRequest",
        "Notification",
        "Stop",
        "StopFailure",
    ] {
        hooks.insert(event.into(), handler(STEP_TIMEOUT, true));
    }
    let settings = serde_json::json!({
        "hooks": hooks,
        "extraKnownMarketplaces": {
            (marketplace::NAME): {
                "source": { "source": "directory", "path": marketplace::PATH },
            },
        },
        "enabledPlugins": { (marketplace::PLUGIN): true },
        "parentSettingsBehavior": "merge",
    });
    let mut text = serde_json::to_string_pretty(&settings).expect("the settings serialize");
    text.push('\n');
    text
}

pub(crate) async fn status(inner: &Arc<Inner>) -> Result<MonitorHooksStatus> {
    inner.require_claude()?;
    let output = run(inner, "status", "", false, Bytes::new()).await?;
    let first = output.lines().next().unwrap_or_default();
    serde_json::from_str(first).map_err(|_| unexpected("checking the monitoring hook"))
}

/// What `helper.py install` reads: the two root files and the marketplace folder's files.
fn install_request() -> serde_json::Value {
    serde_json::json!({
        "hook": MONITOR_HOOK,
        "settings": settings(),
        "marketplace": marketplace::tree(),
    })
}

/// Writes the hook, the settings and the monitored marker, replacing whatever is there, and
/// brings the marketplace folder up to date. A folder that could not be written leaves the
/// hook working: `cm` is only missing from the sessions until a chat tab writes the folder,
/// or a check at the next start of Linux finds it out of date ([`MonitorHooksStatus`]).
pub(crate) async fn install(inner: &Arc<Inner>) -> Result<()> {
    inner.require_claude()?;
    let input = Bytes::from(install_request().to_string());
    let output = run(inner, "install", "", true, input).await?;
    expect_state(&output, "installed", "installing the monitoring hook")?;
    match marketplace_state(&output) {
        Some(MarketplaceState::Installed | MarketplaceState::Current) => {}
        Some(MarketplaceState::Repaired) => {
            tracing::warn!("the plugin's marketplace folder had been changed; installed it again");
        }
        Some(MarketplaceState::Unavailable) | None => {
            tracing::warn!("could not install the plugin's marketplace folder for monitoring");
        }
    }
    Ok(())
}

fn marketplace_state(output: &str) -> Option<MarketplaceState> {
    #[derive(Deserialize)]
    struct Answer {
        marketplace: MarketplaceState,
    }
    let first = output.lines().next().unwrap_or_default();
    serde_json::from_str::<Answer>(first)
        .ok()
        .map(|answer| answer.marketplace)
}

/// Removes the hook, the settings, the monitored marker and the user's event file, stopping
/// a follower still there. The marketplace folder stays: the chat view uses it on
/// organization accounts. Without Claude too: none of it is Claude Code's own.
pub(crate) async fn remove(inner: &Arc<Inner>) -> Result<()> {
    let output = run(inner, "remove", "", true, Bytes::new()).await?;
    expect_state(&output, "removed", "removing the monitoring hook")?;
    let output = run(inner, "clear", "", false, Bytes::new()).await?;
    expect_state(&output, "cleared", "removing the monitoring events")
}

/// Writes `reminder` (a JSON object) as the renewal reminder `cm` shows in Claude Code, the
/// user's `~/.local/state/claude-manager/renewal.json`, or deletes the file for `None`.
pub(crate) async fn set_renewal(
    inner: &Arc<Inner>,
    reminder: Option<&serde_json::Value>,
) -> Result<()> {
    inner.require_claude()?;
    let input = reminder.map_or_else(Bytes::new, |reminder| Bytes::from(reminder.to_string()));
    let output = run(inner, "renewal", "", false, input).await?;
    let wanted = if reminder.is_some() {
        "written"
    } else {
        "removed"
    };
    expect_state(&output, wanted, "writing the renewal reminder")
}

/// Reads the event file from `from` on, sending what it finds to `sink`, until the follower
/// ends (after most of an hour, or when another one takes over), Linux goes away, or `sink`
/// is closed. A full `sink` loses lines rather than holding up the connection. Dropped or
/// ended by `sink`, the follower in Linux is killed too, so it can't empty the file unread.
pub(crate) async fn follow(
    inner: &Arc<Inner>,
    from: FollowPosition,
    sink: mpsc::Sender<FollowOutput>,
) -> Result<()> {
    let client = inner.claude_machine()?.connected_client().await?;
    let arguments = format!("{} {}", from.inode, from.offset);
    let closed = sink.clone();
    let options = RunOpts {
        timeout: FOLLOW_LIMIT,
        max_output: MAX_FOLLOW_BUFFER,
        on_line: Some(Box::new(move |stream, text| {
            if stream == OutputStream::Stdout
                && let Some(output) = line::parse_output(text)
            {
                let _ = sink.try_send(output);
            }
        })),
        ..RunOpts::default()
    };
    let command = command("follow", &arguments);
    let run = client.run_with_input_ended_on_drop(&command, Bytes::new(), options);
    tokio::select! {
        output = run => {
            let output = output?;
            if output.status.is_success() {
                Ok(())
            } else {
                Err(failed("following the monitoring events", &output.stderr_text()))
            }
        }
        () = closed.closed() => Ok(()),
    }
}

async fn run(
    inner: &Arc<Inner>,
    operation: &str,
    arguments: &str,
    sudo: bool,
    input: Bytes,
) -> Result<String> {
    let client = inner.ready_machine()?.connected_client().await?;
    let options = RunOpts {
        sudo,
        timeout: TIMEOUT,
        max_output: MAX_ANSWER,
        ..RunOpts::default()
    };
    let output = client
        .run_with_input(&command(operation, arguments), input, options)
        .await?;
    if !output.status.is_success() || output.truncated {
        return Err(failed(
            "changing the monitoring hook",
            &output.stderr_text(),
        ));
    }
    Ok(output.stdout_text())
}

fn expect_state(output: &str, wanted: &str, action: &'static str) -> Result<()> {
    #[derive(Deserialize)]
    struct Answer {
        state: String,
    }
    let first = output.lines().next().unwrap_or_default();
    match serde_json::from_str::<Answer>(first) {
        Ok(answer) if answer.state == wanted => Ok(()),
        _ => Err(unexpected(action)),
    }
}

/// The marker line names the operation, so a log of guest commands says which one ran.
fn command(operation: &str, arguments: &str) -> String {
    let mut command = format!(
        "# cm-monitor: {operation}\npython3 -I -c {} {operation}",
        cm_guest::quote(HELPER)
    );
    if !arguments.is_empty() {
        command.push(' ');
        command.push_str(arguments);
    }
    command
}

fn failed(action: &'static str, stderr: &str) -> InstanceError {
    InstanceError::GuestCommand {
        action,
        detail: cm_guest::excerpt(stderr),
    }
}

fn unexpected(action: &'static str) -> InstanceError {
    InstanceError::GuestCommand {
        action,
        detail: "unexpected answer from Linux".to_owned(),
    }
}

#[cfg(test)]
mod renewal_tests;
#[cfg(test)]
mod tests;
