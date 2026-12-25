//! Clearing the temporary files of conversations nobody goes on with: Claude Code gives each a
//! folder under `/tmp`, which is memory in this Linux, and never clears it (`docs/instance.md`
//! 〈Linux 釋放的記憶體〉).
//!
//! A Python helper does it over the account's SSH connection. It is root only to see what every
//! program uses; it touches files as the account's own user, and leaves alone whatever may
//! still be wanted.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_guest::RunOpts;
use serde::Deserialize;

use crate::error::{InstanceError, Result};
use crate::runtime::Inner;

const SCRIPT: &str = include_str!("clear.py");
/// Longer than the helper gives itself (`SECONDS`): nothing goes after this.
const TIMEOUT: Duration = Duration::from_secs(60);
const ACTION: &str = "clearing temporary files";

/// What clearing came to, by conversation; one without temporary files is in neither.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct ClearedScratch {
    /// The bytes that went.
    pub cleared: BTreeMap<String, u64>,
    /// Why the others stay, in a word, such as `recent` or `used`.
    pub kept: BTreeMap<String, String>,
}

pub(crate) async fn clear(
    inner: &Arc<Inner>,
    sessions: &[String],
    quiet: Duration,
) -> Result<ClearedScratch> {
    if !inner.has_claude() {
        return Ok(ClearedScratch::default());
    }
    let machine = inner.ready_machine()?;
    let request = serde_json::json!({
        "user": machine.user.name,
        "quiet": quiet.as_secs(),
        "sessions": sessions,
    });
    let options = RunOpts {
        timeout: TIMEOUT,
        ..RunOpts::sudo()
    };
    let output = machine
        .connected_client()
        .await?
        .run_with_input(&command(), Bytes::from(request.to_string()), options)
        .await?;
    if !output.status.is_success() || output.truncated {
        return Err(failed(cm_guest::excerpt(&output.stderr_text())));
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|_| failed("unexpected answer from Linux".to_owned()))
}

fn command() -> String {
    format!("exec python3 -I -c {}", cm_guest::quote(SCRIPT))
}

fn failed(detail: String) -> InstanceError {
    InstanceError::GuestCommand {
        action: ACTION,
        detail,
    }
}
