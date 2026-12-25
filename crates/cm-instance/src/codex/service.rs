//! The account's one Codex server in Linux, which the app's conversations and `codex` in a
//! terminal share: its service, the programs around that, and having it listen.
//!
//! - `codex-serve` is what the service runs as the user, with the environment a login shell has.
//! - `codex-service` starts the service as root, goes back to the release before when a new one
//!   does not start, finds out why none does, and ends the service once nobody uses it.
//! - `codex-launcher` is what `codex` means in a terminal.
//! - `service.sh` has what `codex-service` and `codex-renew` both do.

use std::time::Duration;

use cm_guest::{ExitStatus, GuestClient, Output, RunOpts};

use super::files::{GuestFile, NOTE};
use super::{CodexError, VERSION};
use crate::error::{InstanceError, Result, excerpt};
use crate::store::UserRecord;

/// More than `codex-service start` gives itself, for a new release and the one before it.
const START_TIMEOUT: Duration = Duration::from_secs(90);
/// The question what goes on in it takes 10 seconds at most, its end 8.
const REST_TIMEOUT: Duration = Duration::from_secs(30);
/// Its exit codes, but for the one that says it listens.
const EXIT_SETTINGS: u32 = 3;
const EXIT_FAILED: u32 = 4;
const EXIT_NOT_INSTALLED: u32 = 5;
/// Percent of Linux's memory and processors that Codex and its commands may use together, as
/// much as Claude's commands (`builds/install.py`).
const SHARE: u32 = 75;

pub(super) fn files(user: &UserRecord, cpus: u32) -> Vec<GuestFile> {
    let [serve, service, launcher] = programs("", user);
    let program = |path, content| GuestFile {
        path,
        mode: 0o755,
        content,
    };
    vec![
        program("/usr/local/libexec/cm/codex-serve", serve),
        program("/usr/local/libexec/cm/codex-service", service),
        program("/usr/local/bin/codex", launcher),
        GuestFile {
            path: "/etc/systemd/system/cm-codex.service",
            mode: 0o644,
            content: unit(user.uid, cpus),
        },
    ]
}

/// `codex-serve`, `codex-service` and `codex-launcher`, for a Linux below `root`.
fn programs(root: &str, user: &UserRecord) -> [String; 3] {
    let uid = user.uid.to_string();
    let told = super::assignments(&[("root", root), ("uid", &uid), ("home", &user.home)]);
    [
        format!("#!/bin/sh\n{NOTE}{told}{}", include_str!("codex-serve")),
        with_functions(root, user, include_str!("codex-service")),
        format!("#!/bin/sh\n{NOTE}{told}{}", include_str!("codex-launcher")),
    ]
}

/// A program that has the functions of `service.sh`.
pub(super) fn with_functions(root: &str, user: &UserRecord, text: &str) -> String {
    let uid = user.uid.to_string();
    let told = super::assignments(&[
        ("root", root),
        ("uid", &uid),
        ("home", &user.home),
        ("version", VERSION),
    ]);
    let functions = include_str!("service.sh");
    format!("#!/bin/sh\n{NOTE}{told}{functions}{text}")
}

/// Nothing starts it at boot. A start is over once it listens, or cannot; it takes no longer
/// than 8 seconds to end, since Linux has 15 to power off.
///
/// - Its umask is the one Linux gives a login of this user.
/// - A command that takes all the memory ends alone (`OOMPolicy`), and at once: a `MemoryHigh`
///   would only slow it down, for many minutes, and the server along with it.
/// - Never add `RestrictNamespaces`, `ProtectKernelTunables`, `ProtectKernelLogs`,
///   `ProcSubset=pid` or a `SystemCallFilter`: Codex's sandbox does not start under them. Nor
///   `PrivateTmp`: its socket is in `/tmp`, where clients look for it.
fn unit(uid: u32, cpus: u32) -> String {
    let quota = cpus.saturating_mul(SHARE).max(50);
    format!(
        "{NOTE}\
[Unit]
Description=Codex for the app and for terminals (Claude Manager)
After=network.target
StartLimitIntervalSec=120
StartLimitBurst=4

[Service]
Type=exec
User={uid}
WorkingDirectory=~
EnvironmentFile=-/etc/environment
UMask=0002
ExecStart=/usr/local/libexec/cm/codex-serve --listen unix://
ExecStartPost=!/usr/local/libexec/cm/codex-service await $MAINPID
ExecStop=/usr/local/libexec/cm/codex-service finish $MAINPID
TimeoutStartSec=20
TimeoutStartFailureMode=kill
TimeoutStopSec=8
KillMode=mixed
Restart=on-failure
RestartSec=1
OOMPolicy=continue
MemoryMax={SHARE}%
CPUQuota={quota}%
CPUWeight=50
"
    )
}

/// Has the service listening, unless somebody already does. `folder`: where in Linux a
/// conversation is about to open, when one is. The answer is the release in use, when that is
/// another one than the app goes with: it does as well, or the new one did not start here.
pub(super) async fn start(client: &GuestClient, folder: Option<&str>) -> Result<Option<String>> {
    let options = RunOpts {
        timeout: START_TIMEOUT,
        max_output: 16 * 1024,
        ..RunOpts::sudo()
    };
    started(&client.run(&start_script(folder), options).await?)
}

fn start_script(folder: Option<&str>) -> String {
    let told = [("folder", folder.unwrap_or_default())];
    let body = "exec /usr/local/libexec/cm/codex-service start \"$folder\"\n";
    super::script("start", &told, body)
}

fn started(output: &Output) -> Result<Option<String>> {
    let said = excerpt(&output.stdout_text());
    let error = match output.status {
        ExitStatus::Code(0) => return Ok(Some(said).filter(|release| !release.is_empty())),
        ExitStatus::Code(EXIT_SETTINGS) => CodexError::Settings(said),
        ExitStatus::Code(EXIT_FAILED) => CodexError::Service(said),
        ExitStatus::Code(EXIT_NOT_INSTALLED) => {
            CodexError::NotInstalled("its program is not there".into())
        }
        _ => {
            return Err(InstanceError::GuestCommand {
                action: "starting Codex's service",
                detail: format!("{:?}: {}", output.status, excerpt(&output.stderr_text())),
            });
        }
    };
    Err(error.into())
}

/// Ends the service unless somebody uses it. Whether nothing of it runs any more.
pub(super) async fn rest(client: &GuestClient) -> Result<bool> {
    let options = RunOpts {
        timeout: REST_TIMEOUT,
        max_output: 4 * 1024,
        ..RunOpts::sudo()
    };
    rested(&client.run(&rest_script(), options).await?)
}

fn rest_script() -> String {
    let body = "exec /usr/local/libexec/cm/codex-service rest\n";
    super::script("rest", &[], body)
}

fn rested(output: &Output) -> Result<bool> {
    match (output.status.is_success(), output.stdout_text().trim()) {
        (true, "resting") => Ok(true),
        (true, "in use") => Ok(false),
        _ => Err(InstanceError::GuestCommand {
            action: "ending Codex's service",
            detail: format!("{:?}: {}", output.status, excerpt(&output.stderr_text())),
        }),
    }
}

#[cfg(all(test, unix))]
mod tests;
