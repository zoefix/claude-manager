//! Which account Claude Desktop is signed in with (docs/monitoring.md〈桌面版〉). Claude Desktop
//! tells each Claude Code it starts; a hook in the Code tab's plugin keeps the address in a file
//! of the user's, which `crate::account` reads with Claude Code's own sign-in. While Claude
//! Desktop is open, one small watcher in Linux says when that may have changed, over a channel
//! of the account's SSH connection, so a change counts within seconds and nothing asks Linux
//! meanwhile.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_guest::{OutputStream, RunOpts};
use tokio::sync::mpsc;

use crate::error::{InstanceError, Result};
use crate::runtime::Inner;

/// The SessionStart hook that records the account, for `/usr/bin/python3 -IS`.
pub const DESKTOP_ACCOUNT_HOOK: &str = concat!(
    include_str!("session_account.py"),
    include_str!("account_hook.py")
);
const WATCH: &str = include_str!("account_watch.py");
/// The watcher ends itself before this; a longer run is cut off.
const WATCH_LIMIT: Duration = Duration::from_secs(55 * 60);
const MAX_OUTPUT: usize = 4 * 1024;

/// Tells `changed` at first and after every change, until the watcher ends (after most of an
/// hour), Linux goes away, or `changed` is closed; changes nobody took yet count once. Dropped or
/// ended by `changed`, the watcher in Linux is killed too.
pub(crate) async fn watch(inner: &Arc<Inner>, changed: mpsc::Sender<()>) -> Result<()> {
    let client = inner.claude_machine()?.connected_client().await?;
    let closed = changed.clone();
    let options = RunOpts {
        timeout: WATCH_LIMIT,
        max_output: MAX_OUTPUT,
        on_line: Some(Box::new(move |stream, text| {
            if stream == OutputStream::Stdout && text == "C" {
                let _ = changed.try_send(());
            }
        })),
        ..RunOpts::default()
    };
    let command = command();
    let run = client.run_with_input_ended_on_drop(&command, Bytes::new(), options);
    tokio::select! {
        output = run => {
            let output = output?;
            if output.status.is_success() {
                Ok(())
            } else {
                Err(InstanceError::GuestCommand {
                    action: "watching Claude Desktop's account",
                    detail: cm_guest::excerpt(&output.stderr_text()),
                })
            }
        }
        () = closed.closed() => Ok(()),
    }
}

/// The marker line names it in a log of guest commands.
fn command() -> String {
    format!(
        "# cm-desktop-account: watch\nexec python3 -I -c {}",
        cm_guest::quote(WATCH)
    )
}

#[cfg(test)]
#[path = "account_tests.rs"]
mod tests;
