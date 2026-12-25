//! Which Claude Code release the account's Linux runs (docs/instance.md〈Claude Code 的版本〉).
//!
//! Without a pinned release Linux follows the latest one, which Claude Code's native install
//! keeps up to date itself. With one, every start checks what `claude --version` says and
//! provisioning installs exactly that release when it differs; root's
//! [`cm_guest::assets::CLAUDE_PIN`] then makes every session and login shell set
//! `DISABLE_AUTOUPDATER=1`, Claude Code's documented switch for its own updates. Removing the pin
//! removes that file, so Claude Code updates itself again. A change of setting applies at the
//! next start: each boot takes the setting once and keeps to it.
//!
//! An account without Claude has none of this. It can get Claude, or lose it, while its Linux
//! runs (`change`).

mod change;
mod removal;
#[cfg(all(test, unix))]
mod removal_tests;
mod scripts;

use std::sync::Arc;
use std::time::Duration;

use cm_guest::{GuestClient, RunOpts};
use cm_model::ClaudeVersion;
use tokio::sync::watch;

use crate::error::{InstanceError, Result, excerpt};
use crate::machine::Machine;
use crate::runtime::Inner;

pub(crate) use change::{remove, want};
pub(crate) use scripts::{UNRELEASED_EXIT, install_script};

const PIN_TIMEOUT: Duration = Duration::from_secs(30);
/// `claude --version` of a cold disk takes a few seconds at most; a hung one is no answer.
const VERSION_TIMEOUT: Duration = Duration::from_secs(40);
const MAX_VERSION_OUTPUT: usize = 4 * 1024;

/// Claude Code in Linux as this boot has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeCodeState {
    /// The first word `claude --version` printed (`2.1.325`), once read.
    pub version: Option<String>,
    /// The release this boot holds Claude Code to; `None` follows the latest.
    pub pinned: Option<ClaudeVersion>,
}

impl ClaudeCodeState {
    /// Whether what runs is the release this boot holds it to (always, when it holds none).
    pub(crate) fn is_as_pinned(&self) -> bool {
        self.pinned.is_none_or(|pinned| {
            self.version
                .as_deref()
                .and_then(ClaudeVersion::from_cli_output)
                .is_some_and(|version| version == pinned)
        })
    }
}

/// Takes this boot's setting and publishes it, with the version still unknown.
pub(crate) fn begin_boot(inner: &Inner) -> Option<ClaudeVersion> {
    let pinned = inner.settings.lock().claude_version;
    inner.claude_code.send_replace(Some(ClaudeCodeState {
        version: None,
        pinned,
    }));
    pinned
}

/// The release this boot holds Claude Code to, as [`begin_boot`] took it: only now for an
/// account that got Claude since.
pub(crate) fn pinned(inner: &Inner) -> Option<ClaudeVersion> {
    let taken = inner.claude_code.borrow().as_ref().map(|it| it.pinned);
    taken.unwrap_or_else(|| begin_boot(inner))
}

/// The account has Claude, and nobody saw to its Claude Code in this boot yet.
pub(crate) fn is_missing(inner: &Inner) -> bool {
    inner.has_claude() && inner.claude_code.borrow().is_none()
}

/// Resolves once the account has no Claude.
pub(crate) async fn taken_away(mut has_claude: watch::Receiver<bool>) {
    // Whoever waits keeps the runtime, and the sender with it.
    let _ = has_claude.wait_for(|has| !has).await;
}

/// The release an attempt that just failed was switching to: the account is held to one and
/// another Claude Code is installed, which stays in place.
pub(crate) fn switching_to(inner: &Inner) -> Option<ClaudeVersion> {
    let state = inner.claude_code.borrow();
    let state = state.as_ref()?;
    let pinned = state.pinned?;
    (state.version.is_some() && !state.is_as_pinned()).then_some(pinned)
}

/// Forgets the last boot's state as a boot starts: it has not taken the setting yet.
pub(crate) fn forget(inner: &Inner) {
    inner.claude_code.send_replace(None);
}

/// Records what `claude --version` said; `None` keeps what is known.
pub(crate) fn publish_version(inner: &Inner, version: Option<String>) {
    let Some(version) = version else {
        return;
    };
    inner.claude_code.send_if_modified(|state| match state {
        Some(state) if state.version.as_ref() != Some(&version) => {
            state.version = Some(version);
            true
        }
        _ => false,
    });
}

/// Writes root's pin record, or removes it, unless Linux already has it so.
pub(crate) async fn apply_pin(client: &GuestClient, pinned: Option<ClaudeVersion>) -> Result<()> {
    let options = RunOpts {
        sudo: true,
        timeout: PIN_TIMEOUT,
        ..RunOpts::default()
    };
    let output = client.run(&scripts::pin_script(pinned), options).await?;
    if output.status.is_success() {
        Ok(())
    } else {
        Err(InstanceError::GuestCommand {
            action: "recording the Claude Code version",
            detail: excerpt(&output.stderr_text()),
        })
    }
}

/// Removes what an install held to a release left in `~/.claude/downloads`, as the user; only
/// worth a log line when it fails.
pub(crate) async fn clear_downloads(client: &GuestClient) {
    match client
        .run(scripts::CLEAR_DOWNLOADS_SCRIPT, RunOpts::default())
        .await
    {
        Ok(output) if output.status.is_success() => {}
        Ok(output) => {
            tracing::debug!(status = ?output.status, "cannot clear Claude Code downloads");
        }
        Err(error) => tracing::debug!(%error, "cannot clear Claude Code downloads"),
    }
}

/// The first word of what `claude --version` prints, as the user; `None` when it does not
/// answer with something short and printable.
pub(crate) async fn installed_version(client: &GuestClient) -> Result<Option<String>> {
    let options = RunOpts {
        timeout: VERSION_TIMEOUT,
        max_output: MAX_VERSION_OUTPUT,
        ..RunOpts::default()
    };
    let output = client.run(scripts::VERSION_SCRIPT, options).await?;
    if !output.status.is_success() {
        return Ok(None);
    }
    Ok(scripts::version_word(&output.stdout_text()))
}

/// Reads the installed version for the app once Linux is ready, when nothing else did.
/// Following the latest, also clears what an install held to a release left behind.
pub(crate) fn spawn_report(inner: &Arc<Inner>, machine: &Arc<Machine>) {
    if !inner.has_claude() {
        return;
    }
    let (is_known, is_pinned) = inner
        .claude_code
        .borrow()
        .as_ref()
        .map_or((false, false), |state| {
            (state.version.is_some(), state.pinned.is_some())
        });
    if is_known && is_pinned {
        return;
    }
    let inner = Arc::clone(inner);
    let machine = Arc::clone(machine);
    tokio::spawn(async move {
        let tasks = machine.tasks.clone();
        tasks
            .run_until_cancelled(async {
                let client = match machine.connected_client().await {
                    Ok(client) => client,
                    Err(error) => {
                        tracing::debug!(instance = %inner.spec.id, %error, "cannot read the Claude Code version");
                        return;
                    }
                };
                if !is_pinned {
                    clear_downloads(&client).await;
                }
                if is_known {
                    return;
                }
                let version = installed_version(&client).await;
                match version {
                    Ok(version) => publish_version(&inner, version),
                    Err(error) => {
                        tracing::debug!(instance = %inner.spec.id, %error, "cannot read the Claude Code version");
                    }
                }
            })
            .await;
    });
}

#[cfg(test)]
mod tests;
