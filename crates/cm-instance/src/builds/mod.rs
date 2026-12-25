//! Where the builds of the account's agents run, kept in its Linux (docs/host-builds.md).
//!
//! `install.py` (as root) puts `guard.py` and `claude-shell` in place, the slice that caps what
//! Claude's commands use together, and the account's choice in `/etc/cm/builds.json`. While
//! builds run on this computer, the guard turns heavy commands in shared folders away and tells
//! the agent to use the `host` tools; in Linux, the caps still keep room for the agent itself.
//! Applied at every boot and whenever the choice changes; only what differs is written.
//!
//! What has an agent run the guard:
//!
//! - Each Claude Code session the daemon starts brings the settings itself, once this boot put
//!   the files in place ([`session_settings`], [`SHELL_PREFIX`]): hooks that run the guard, and
//!   every command through `claude-shell`. Never Claude Code's managed settings, which would
//!   seat its own security plugin above the chat's plugin (docs/organizations.md); the drop-in
//!   an earlier version wrote there is taken away.
//! - Codex has the same hooks in its managed settings ([`codex_hooks`]), `codex` in a terminal
//!   too. What its commands may use together is up to its service (`codex/service.rs`).

use std::sync::atomic::Ordering;
use std::time::Duration;

use bytes::Bytes;
use cm_guest::RunOpts;
use cm_model::BuildPlace;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::error::{InstanceError, Result};
use crate::machine::Machine;
use crate::runtime::Inner;

const INSTALL: &str = include_str!("install.py");
const GUARD: &str = include_str!("guard.py");
const SHELL: &str = include_str!("claude-shell");
const TIMEOUT: Duration = Duration::from_secs(60);
const MAX_ANSWER: usize = 16 * 1024;
/// The guard as `install.py` puts it.
const GUARD_COMMAND: &str = "/usr/bin/python3 -IS /usr/local/libexec/cm/build-guard";
const HOOK_TIMEOUT_S: u32 = 10;
/// When an agent runs it, the only tool it is run for, and what it is told.
const HOOKS: [(&str, Option<&str>, &str); 3] = [
    ("PreToolUse", Some("Bash"), "bash"),
    ("SessionStart", None, "session"),
    ("UserPromptSubmit", None, "prompt"),
];

/// `CLAUDE_CODE_SHELL_PREFIX` of a session: every Bash command of Claude's runs in the slice.
pub const SHELL_PREFIX: &str = "/usr/local/libexec/cm/claude-shell";

/// What a Claude Code session the daemon starts adds to its own settings (`--settings`): the
/// guard before each Bash command, as the session starts and as a prompt is sent, and every
/// command through the slice. The same as the managed settings earlier versions wrote.
pub fn session_settings() -> Map<String, Value> {
    let mut settings = Map::new();
    settings.insert(
        "env".to_owned(),
        json!({ "CLAUDE_CODE_SHELL_PREFIX": SHELL_PREFIX }),
    );
    let hooks = hooks(|event| format!("{GUARD_COMMAND} {event}"));
    settings.insert("hooks".to_owned(), hooks.into());
    settings
}

/// The same hooks for Codex. Where the guard is not in place, Python ends with 2: Codex takes
/// that for a refusal, also of what the person writes.
pub(crate) fn codex_hooks() -> Map<String, Value> {
    hooks(|event| format!("{GUARD_COMMAND} {event} codex || true"))
}

/// The hooks as both agents spell them.
fn hooks(command: impl Fn(&str) -> String) -> Map<String, Value> {
    let hook = |(event, matcher, told): (&str, Option<&str>, &str)| {
        let mut entry = json!({
            "hooks": [{
                "type": "command",
                "command": command(told),
                "timeout": HOOK_TIMEOUT_S,
            }],
        });
        if let Some(matcher) = matcher {
            entry["matcher"] = matcher.into();
        }
        (event.to_owned(), json!([entry]))
    };
    HOOKS.into_iter().map(hook).collect()
}

#[derive(Debug, Serialize)]
struct Request<'a> {
    user: &'a str,
    place: BuildPlace,
    host: &'static str,
    files: Files,
}

#[derive(Debug, Serialize)]
struct Files {
    guard: &'static str,
    shell: &'static str,
    table: &'static str,
}

#[derive(Debug, Deserialize)]
struct Answer {
    changed: Vec<String>,
}

/// The operating system of this computer, as the guard names it to Claude.
const fn host_name() -> &'static str {
    if cfg!(windows) { "windows" } else { "macos" }
}

/// Puts the guard, the slice and the current choice in place unless Linux already has them.
/// One at a time, reading the choice under the lock, so the newest always ends up applied.
/// From the first time this goes through in a boot, that boot's sessions get the guard
/// (`InstanceRuntime::has_build_guard`); a later failure leaves in place what was there.
pub(crate) async fn apply_current(inner: &Inner, machine: &Machine) -> Result<()> {
    let _applying = inner.builds_lock.lock().await;
    install(inner, machine).await?;
    inner
        .builds_generation
        .fetch_max(machine.generation, Ordering::AcqRel);
    Ok(())
}

async fn install(inner: &Inner, machine: &Machine) -> Result<()> {
    let place = inner.settings.lock().build_place;
    let request = Request {
        user: &machine.user.name,
        place,
        host: host_name(),
        files: Files {
            guard: GUARD,
            shell: SHELL,
            table: cm_model::heavy_command::TABLE_JSON,
        },
    };
    let input = serde_json::to_vec(&request).map_err(|error| InstanceError::GuestCommand {
        action: "preparing the build guard",
        detail: error.to_string(),
    })?;
    let client = machine.connected_client().await?;
    let options = RunOpts {
        sudo: true,
        timeout: TIMEOUT,
        max_output: MAX_ANSWER,
        ..RunOpts::default()
    };
    let output = client
        .run_with_input(&command(), Bytes::from(input), options)
        .await?;
    if !output.status.is_success() || output.truncated {
        return Err(InstanceError::GuestCommand {
            action: "putting the build guard in place",
            detail: cm_guest::excerpt(&output.stderr_text()),
        });
    }
    let changed = serde_json::from_str::<Answer>(output.stdout_text().trim())
        .map(|answer| answer.changed)
        .unwrap_or_default();
    tracing::info!(instance = %inner.spec.id, %place, changed = changed.len(), "build guard in place");
    Ok(())
}

/// The marker line says what ran in a log of guest commands.
fn command() -> String {
    format!(
        "# cm-builds: install\npython3 -I -c {}",
        cm_guest::quote(INSTALL)
    )
}

#[cfg(test)]
mod tests;
