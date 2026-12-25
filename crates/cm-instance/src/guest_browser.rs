//! Google Chrome as the browser of an account's Linux (`InstanceSpec::guest_browser`): the
//! wiring that makes everything there open web pages in it (`wiring`), and when Chrome itself
//! gets installed (`desktop::chrome`). Without the setting, a boot only removes wiring the disk
//! may have brought along.
//!
//! - Every boot writes the wiring before anything else runs.
//! - Once Linux is set up, after each boot and once first-time setup is done, Chrome is
//!   installed in the background when it is missing, and updated once a day; failures only
//!   warn. Setup itself never waits for it.
//! - `install_desktop` repairs it whenever its window is asked for.

mod wiring;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use cm_guest::{ExitStatus, GuestClient, RunOpts};

use crate::error::{InstanceError, Result, chain, excerpt};
use crate::machine::Machine;
use crate::runtime::Inner;

const LISTENER_TIMEOUT: Duration = Duration::from_secs(10);

/// Writes the wiring when the setting is on and this boot has not yet. Without the setting,
/// wiring that came with the disk is removed.
pub(crate) async fn wire(inner: &Inner, machine: &Machine, client: &GuestClient) {
    let _turn = inner.wiring_lock.lock().await;
    let is_wanted = inner.settings.lock().guest_browser;
    if !is_wanted {
        if let Err(error) = wiring::remove_leftover(client).await {
            inner.warn(format!(
                "cannot remove Google Chrome's wiring from Linux: {}",
                chain(&error)
            ));
        }
        return;
    }
    if machine.is_browser_wired.load(Ordering::Acquire) {
        return;
    }
    match wiring::write(client, true).await {
        Ok(()) => machine.is_browser_wired.store(true, Ordering::Release),
        Err(error) => inner.warn(format!(
            "cannot make Google Chrome the browser of Linux: {}",
            chain(&error)
        )),
    }
}

/// After a boot, and once first-time setup is done: the wiring, should the setting have come on
/// meanwhile, and Chrome when a Linux that is set up has none, or a newer one once a day.
pub(crate) fn spawn(inner: &Arc<Inner>, machine: &Arc<Machine>) {
    if !inner.settings.lock().guest_browser {
        return;
    }
    let inner = Arc::clone(inner);
    let machine = Arc::clone(machine);
    tokio::spawn(async move {
        let tasks = machine.tasks.clone();
        tasks.run_until_cancelled(keep(&inner, &machine)).await;
    });
}

async fn keep(inner: &Arc<Inner>, machine: &Machine) {
    match machine.connected_client().await {
        Ok(client) => wire(inner, machine, &client).await,
        Err(error) => {
            tracing::debug!(instance = %inner.spec.id, error = %chain(&error), "cannot reach Linux for its browser");
            return;
        }
    }
    // A new Linux gets it once its setup is done (`provision`).
    if !machine.is_set_up() {
        return;
    }
    match crate::desktop::keep_chrome_installed(inner).await {
        Ok(()) => {
            let updated = crate::desktop::update_chrome_when_due(inner).await;
            warn_on_failure(inner, "update", updated);
        }
        failed => warn_on_failure(inner, "install", failed),
    }
}

/// A later boot, or opening Chrome, tries again.
fn warn_on_failure(inner: &Inner, action: &str, result: Result<()>) {
    match result {
        // Linux stopping under it is no news.
        Ok(()) | Err(InstanceError::NotRunning | InstanceError::ShutDown) => {}
        Err(error) => inner.warn(format!("cannot {action} Google Chrome: {}", chain(&error))),
    }
}

/// Whether something in Linux listens on `port`, as Claude Code does for its sign-in page to
/// come back to.
pub(crate) async fn is_listening(inner: &Inner, port: u16) -> Result<bool> {
    let client = inner.ready_machine()?.connected_client().await?;
    let command = format!(
        "cat /proc/net/tcp /proc/net/tcp6 2>/dev/null | grep -q '{}'",
        listener_line(port)
    );
    let options = RunOpts {
        timeout: LISTENER_TIMEOUT,
        max_output: 1024,
        ..RunOpts::default()
    };
    let output = client.run(&command, options).await?;
    match &output.status {
        ExitStatus::Code(0) => Ok(true),
        ExitStatus::Code(1) => Ok(false),
        status => Err(InstanceError::GuestCommand {
            action: "looking for a listener",
            detail: format!("{status:?}: {}", excerpt(&output.stderr_text())),
        }),
    }
}

/// What `grep` finds a listener by in `/proc/net/tcp`: its port in hex, nobody at the other end,
/// and the state `0A`.
fn listener_line(port: u16) -> String {
    format!(":{port:04X} [0-9A-F]*:0000 0A ")
}

#[cfg(all(test, unix))]
mod tests {
    use std::io::Write;
    use std::process::{Command, Stdio};

    use super::*;

    const SOCKETS: &str = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:D431 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 21
   1: 0100007F:1F90 0100007F:A2C4 01 00000000:00000000 00:00000000 00000000  1000        0 22
   2: 0100007F:A2C4 0100007F:D432 01 00000000:00000000 00:00000000 00000000  1000        0 23
   0: 00000000000000000000000001000000:0BB8 00000000000000000000000000000000:0000 0A 00000000:0
";

    #[test]
    fn only_a_port_somebody_listens_on_is_found() {
        let is_found = |port: u16| {
            let mut grep = cm_platform::spawn_std_child(
                Command::new("grep")
                    .args(["-q", &listener_line(port)])
                    .stdin(Stdio::piped()),
            )
            .unwrap();
            // It may stop reading at its first find.
            let _ = grep.stdin.take().unwrap().write_all(SOCKETS.as_bytes());
            grep.wait().unwrap().success()
        };
        assert!(is_found(54321));
        assert!(is_found(3000), "on IPv6 alone");
        assert!(!is_found(8080), "a connection is no listener");
        assert!(!is_found(54322), "somebody else's end of one");
        assert!(!is_found(54323));
    }
}
