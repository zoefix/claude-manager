//! First-time setup over SSH: packages (from the app's own copies when possible, see
//! `packages`), then Claude Code through its official native installer (which keeps it
//! updated through the proxy afterwards; see `install` for how a slow or stalled download
//! is handled). Where Linux's browser is its own, Google Chrome comes once setup is done, in
//! the background as after a later boot (`guest_browser`); so do the desktop apps' updates.
//!
//! Every step is idempotent and `/var/lib/cm/provisioned` records success. A Linux set up
//! before runs only the Claude Code step again, when the release it is held to is not the one
//! installed (`claude_code`).
//! After a failure, provisioning retries when the proxy turns healthy again
//! or when a `claude` session asks for it. Shell sessions work meanwhile.
//!
//! An account without Claude gets everything but Claude Code, which has a record of its own:
//! `/var/lib/cm/provisioned` always means that Claude Code is there. When the account gets
//! Claude while Linux runs, the Claude Code step follows at once.

use std::sync::Arc;

use cm_guest::{GuestClient, RunOpts};
use cm_netstack::ProxyHealth;
use tokio::sync::watch;

use crate::claude_code;
use crate::error::{InstanceError, Result, chain, excerpt};
use crate::install;
use crate::machine::{Machine, SetUp};
use crate::packages;
use crate::runtime::Inner;
use crate::state::{InstanceState, ProvisionStep, Provisioning};
use crate::store::UserRecord;

const VERIFY_SCRIPT: &str = "\"$HOME/.local/bin/claude\" --version\n";
pub(crate) const MARKER_CHECK: &str = "test -f /var/lib/cm/provisioned\n";
const MARKER_SCRIPT: &str = "install -d -m 0755 /var/lib/cm
date -u +%Y-%m-%dT%H:%M:%SZ > /var/lib/cm/provisioned
";
pub(crate) const MARKER_CHECK_WITHOUT_CLAUDE: &str =
    "test -f /var/lib/cm/provisioned-without-claude\n";
const MARKER_SCRIPT_WITHOUT_CLAUDE: &str = "install -d -m 0755 /var/lib/cm
date -u +%Y-%m-%dT%H:%M:%SZ > /var/lib/cm/provisioned-without-claude
";

/// Whether Linux is recorded to be set up as far as `wanted`, which this boot then goes by.
pub(crate) async fn is_recorded(
    client: &GuestClient,
    machine: &Machine,
    wanted: SetUp,
) -> Result<bool> {
    let check = match wanted {
        SetUp::Whole => MARKER_CHECK,
        SetUp::WithoutClaude | SetUp::Not => MARKER_CHECK_WITHOUT_CLAUDE,
    };
    let marker = client.run(check, RunOpts::default()).await?;
    let is_recorded = marker.status.is_success();
    if is_recorded {
        machine.note_set_up(wanted);
    }
    Ok(is_recorded)
}

/// Sees to it for as long as Linux runs: at once when it `is_needed`, and again whenever the
/// account gets Claude.
pub(crate) fn spawn(inner: &Arc<Inner>, machine: &Arc<Machine>, is_needed: bool) {
    let inner = Arc::clone(inner);
    let machine = Arc::clone(machine);
    tokio::spawn(async move {
        let tasks = machine.tasks.clone();
        tasks
            .run_until_cancelled(keep(&inner, &machine, is_needed))
            .await;
    });
}

async fn keep(inner: &Arc<Inner>, machine: &Arc<Machine>, is_needed: bool) {
    if is_needed {
        provision_until_done(inner, machine).await;
    }
    let mut has_claude = inner.has_claude.subscribe();
    // Its lock is held in here: not to be asked for again.
    let is_new = |has: &bool| *has && inner.claude_code.borrow().is_none();
    while has_claude.wait_for(is_new).await.is_ok() {
        provision_until_done(inner, machine).await;
    }
}

async fn provision_until_done(inner: &Arc<Inner>, machine: &Arc<Machine>) {
    let mut health = inner.net.health();
    let mut has_claude = inner.has_claude.subscribe();
    loop {
        // A recovery that happens while this attempt runs still triggers the next one, and so
        // does an account that gets Claude or loses it.
        health.borrow_and_update();
        has_claude.borrow_and_update();
        match provision(inner, machine).await {
            // It got Claude when everything else was in place.
            Ok(_) if claude_code::is_missing(inner) => continue,
            Ok(version) => {
                let version = version.as_deref().unwrap_or("none");
                tracing::info!(instance = %inner.spec.id, %version, "provisioning finished");
                set_provisioning(inner, Provisioning::Done);
                crate::guest_browser::spawn(inner, machine);
                crate::desktop::spawn_update(inner, machine);
                return;
            }
            Err(InstanceError::ClaudeVersionUnreleased(version)) => {
                tracing::warn!(instance = %inner.spec.id, %version, "the pinned Claude Code release does not exist");
                settle_failed(inner, Provisioning::Unreleased(version));
                if has_claude.changed().await.is_err() {
                    return;
                }
                continue;
            }
            Err(error) => {
                let message = chain(&error);
                tracing::warn!(instance = %inner.spec.id, %message, "provisioning failed");
                let failed = match claude_code::switching_to(inner) {
                    Some(version) => Provisioning::SwitchFailed { version, message },
                    None => Provisioning::Failed(message),
                };
                settle_failed(inner, failed);
            }
        }
        tokio::select! {
            () = turned_healthy(&mut health) => {}
            () = machine.retry_provisioning.notified() => {}
            _ = has_claude.changed() => {}
        }
    }
}

/// Resolves on the first change *to* `Healthy` since the receiver was last marked seen.
pub(crate) async fn turned_healthy(health: &mut watch::Receiver<ProxyHealth>) {
    loop {
        if health.changed().await.is_err() {
            return std::future::pending().await;
        }
        if *health.borrow_and_update() == ProxyHealth::Healthy {
            return;
        }
    }
}

/// Returns the installed Claude Code version, `None` for an account without Claude.
async fn provision(inner: &Arc<Inner>, machine: &Machine) -> Result<Option<String>> {
    let is_set_up = machine.is_set_up();
    if is_set_up && !inner.has_claude() {
        return Ok(None);
    }
    // Before any guest call: a visible change, even when the attempt fails as the last one did.
    set_provisioning(
        inner,
        Provisioning::Running(if is_set_up {
            ProvisionStep::ClaudeCode
        } else {
            ProvisionStep::System
        }),
    );
    let client = machine.connected_client().await?;
    if !is_set_up {
        let system = client
            .run(&system_script(&machine.user), RunOpts::sudo())
            .await?;
        if !system.status.is_success() {
            // Best effort: these only repair an interrupted first boot.
            inner.warn(format!(
                "some first-boot settings could not be re-applied: {}",
                excerpt(&system.stderr_text())
            ));
        }

        set_provisioning(inner, Provisioning::Running(ProvisionStep::Packages));
        packages::step::install(inner, machine).await?;
        // This boot's earlier round found no git to set up.
        crate::shared_git::keep(inner, machine).await;
    }

    // To the end of it: whoever takes Claude Code out finds neither an installer nor a record
    // that is only written afterwards.
    let _turn = inner.claude_turn.lock().await;
    let version = match set_up_claude_code(inner, machine).await {
        Ok(version) => Some(version),
        // Never had it, or lost it meanwhile.
        Err(InstanceError::NoClaude) => None,
        Err(error) => return Err(error),
    };
    let reached = match version {
        Some(_) => SetUp::Whole,
        None => SetUp::WithoutClaude,
    };
    record(machine, reached).await?;
    Ok(version)
}

/// Installs Claude Code, or switches it to the release the account is held to, and returns its
/// version.
async fn set_up_claude_code(inner: &Arc<Inner>, machine: &Machine) -> Result<String> {
    inner.require_claude()?;
    set_provisioning(inner, Provisioning::Running(ProvisionStep::ClaudeCode));
    let client = machine.connected_client().await?;
    let pinned = claude_code::pinned(inner);
    // Before installing: Claude Code must not update itself past the release it is held to.
    claude_code::apply_pin(&client, pinned).await?;
    install::install(inner, machine, pinned).await?;
    let client = machine.connected_client().await?;
    let verified = client.run(VERIFY_SCRIPT, RunOpts::default()).await?;
    let version = excerpt(verified.stdout_text().lines().next().unwrap_or(""));
    if !verified.status.is_success() || version.is_empty() {
        return Err(InstanceError::GuestCommand {
            action: "running claude --version",
            detail: excerpt(&verified.stderr_text()),
        });
    }
    let installed = cm_model::ClaudeVersion::from_cli_output(&version);
    claude_code::publish_version(inner, installed.map(|installed| installed.to_string()));
    if let Some(pinned) = pinned
        && installed != Some(pinned)
    {
        return Err(InstanceError::GuestCommand {
            action: "installing the Claude Code release the account is held to",
            detail: format!("{pinned} was installed, but claude --version says {version}"),
        });
    }
    Ok(version)
}

/// Unless Linux has it recorded already.
async fn record(machine: &Machine, reached: SetUp) -> Result<()> {
    if machine.set_up() >= reached {
        return Ok(());
    }
    let script = match reached {
        SetUp::Whole => MARKER_SCRIPT,
        SetUp::WithoutClaude | SetUp::Not => MARKER_SCRIPT_WITHOUT_CLAUDE,
    };
    let client = machine.connected_client().await?;
    let marker = client.run(script, RunOpts::sudo()).await?;
    if !marker.status.is_success() {
        return Err(InstanceError::GuestCommand {
            action: "recording provisioning",
            detail: excerpt(&marker.stderr_text()),
        });
    }
    machine.note_set_up(reached);
    Ok(())
}

/// Re-checks what cloud-init's `runcmd` does: it never re-runs once a first
/// boot was interrupted (see docs/vm.md).
fn system_script(user: &UserRecord) -> String {
    format!(
        r#"user={user}
group=$(getent group {gid} | cut -d: -f1)
if [ -n "$group" ] && ! id -nG "$user" | tr ' ' '\n' | grep -qx "$group"; then
    usermod -aG "$group" "$user"
fi
if [ -x /usr/local/libexec/cm-guest-bridge ]; then
    systemctl enable --now cm-sshd-management.service cm-guest-bridge.service
elif ! systemctl is-active --quiet sshd-vsock.socket && ! systemctl is-active --quiet cm-sshd-vsock.socket; then
    systemctl enable --now cm-sshd-vsock.socket
fi
# systemd removes /run/sshd whenever the image's own SSH server stops, and the management
# server needs it for every new connection: without it, it greets a client and hangs up.
install -d -m 0755 /etc/systemd/system/ssh.service.d
printf '%s\n' '[Service]' 'RuntimeDirectoryPreserve=yes' > /etc/systemd/system/ssh.service.d/50-cm.conf
systemctl daemon-reload
if systemctl is-enabled --quiet ssh.service 2>/dev/null || systemctl is-active --quiet ssh.service; then
    systemctl disable --now ssh.service
fi
install -d -m 0755 /run/sshd
if [ "$(cat /proc/sys/net/ipv6/conf/all/disable_ipv6 2>/dev/null)" != 1 ]; then
    sysctl --system >/dev/null
fi
systemctl restart systemd-timesyncd.service systemd-resolved.service
if ! grep -q 'console=hvc0' /boot/grub/grub.cfg 2>/dev/null; then
    update-grub
fi
"#,
        user = cm_guest::quote(&user.name),
        gid = user.gid,
    )
}

/// Records how an attempt ended. Always tells the watchers, even when it ended as the last one
/// did: a `claude` session waiting for its retry has to hear of it.
fn settle_failed(inner: &Inner, next: Provisioning) {
    if settle(&inner.state, &next) {
        tracing::info!(instance = %inner.spec.id, provisioning = ?next, "provisioning");
    }
}

/// Puts `next` in place while Linux is ready, telling the watchers whether it changed or not.
fn settle(state: &watch::Sender<InstanceState>, next: &Provisioning) -> bool {
    state.send_if_modified(|state| match state {
        InstanceState::Ready { provisioning } => {
            *provisioning = next.clone();
            true
        }
        _ => false,
    })
}

fn set_provisioning(inner: &Inner, next: Provisioning) {
    let is_changed = inner.state.send_if_modified(|state| match state {
        InstanceState::Ready { provisioning } if *provisioning != next => {
            *provisioning = next.clone();
            true
        }
        _ => false,
    });
    if is_changed {
        tracing::info!(instance = %inner.spec.id, provisioning = ?next, "provisioning");
    }
}

/// Waits until Claude Code is installed, asking for one retry after a failure.
pub(crate) async fn wait_done(inner: &Inner) -> Result<()> {
    let mut state = inner.state.subscribe();
    let mut has_claude = inner.has_claude.subscribe();
    let mut has_retried = false;
    loop {
        if !*has_claude.borrow_and_update() {
            return Err(InstanceError::NoClaude);
        }
        let current = state.borrow_and_update().clone();
        match current {
            // Without Claude Code it was done before the account got Claude.
            InstanceState::Ready {
                provisioning: Provisioning::Done,
            } if !claude_code::is_missing(inner) => return Ok(()),
            InstanceState::Ready {
                provisioning: Provisioning::Unreleased(version),
            } => return Err(InstanceError::ClaudeVersionUnreleased(version)),
            InstanceState::Ready {
                provisioning: failed @ (Provisioning::Failed(_) | Provisioning::SwitchFailed { .. }),
            } => {
                if has_retried {
                    return Err(match failed {
                        Provisioning::SwitchFailed { version, message } => {
                            InstanceError::ClaudeVersionSwitchFailed { version, message }
                        }
                        Provisioning::Failed(message) => InstanceError::ProvisioningFailed(message),
                        _ => unreachable!("matched above"),
                    });
                }
                if let Some(machine) = inner.machine() {
                    machine.retry_provisioning.notify_one();
                }
                has_retried = true;
            }
            InstanceState::Ready { .. } => {}
            _ => return Err(InstanceError::NotRunning),
        }
        tokio::select! {
            () = inner.shutdown.cancelled() => return Err(InstanceError::ShutDown),
            changed = state.changed() => changed.map_err(|_| InstanceError::ShutDown)?,
            changed = has_claude.changed() => changed.map_err(|_| InstanceError::ShutDown)?,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_attempt_that_fails_as_the_last_one_did_still_wakes_the_waiters() {
        let failed = Provisioning::Failed("installing Claude Code: the download stalled".into());
        let (state, mut waiter) = watch::channel(InstanceState::Ready {
            provisioning: failed.clone(),
        });
        waiter.borrow_and_update();
        assert!(settle(&state, &failed));
        assert!(waiter.has_changed().unwrap(), "the waiter hears of it");
        // Nothing to settle once Linux is no longer ready.
        state.send_replace(InstanceState::Stopping);
        waiter.borrow_and_update();
        assert!(!settle(&state, &failed));
        assert!(!waiter.has_changed().unwrap());
    }

    #[test]
    fn system_script_quotes_the_user_name() {
        let user = UserRecord {
            name: "zoe".into(),
            uid: 501,
            gid: 20,
            home: "/Users/me".into(),
        };
        let script = system_script(&user);
        assert!(script.starts_with("user='zoe'\n"));
        assert!(script.contains("getent group 20 "));
        assert!(script.contains("if [ -x /usr/local/libexec/cm-guest-bridge ]; then"));
        assert!(
            script
                .contains("enable --now cm-sshd-management.service cm-guest-bridge.service\nelif")
        );
    }

    /// cloud-init stops the image's SSH server on the first boot, taking `/run/sshd` with it;
    /// the folder must be back, and kept from then on, once this script has run.
    #[test]
    fn system_script_keeps_the_folder_every_ssh_connection_needs() {
        let user = UserRecord {
            name: "zoe".into(),
            uid: 501,
            gid: 20,
            home: "/Users/me".into(),
        };
        let script = system_script(&user);
        let position = |text: &str| {
            script
                .find(text)
                .unwrap_or_else(|| panic!("missing {text}: {script}"))
        };
        let keeps = position(
            "printf '%s\\n' '[Service]' 'RuntimeDirectoryPreserve=yes' > /etc/systemd/system/ssh.service.d/50-cm.conf\nsystemctl daemon-reload\n",
        );
        let stops = position("systemctl disable --now ssh.service\n");
        let restores = position("\ninstall -d -m 0755 /run/sshd\n");
        assert!(keeps < stops && stops < restores);
    }
}
