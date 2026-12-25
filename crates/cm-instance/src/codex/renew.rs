//! Changes to a new release of Codex that waits beside the one in use, and has the account's
//! service start again once what it started with is out of date, as after that, or for another
//! language of Linux's. Only when nobody needs what runs.
//!
//! - `codex-renew` looks at the service as root, changes the release and starts it again. A new
//!   release that does not start, or cannot tell of the account's conversations, makes way for
//!   the one before it.
//! - `codex-busy` finds out for it, as the user, whether something goes on in the service.

use std::time::Duration;

use cm_guest::{GuestClient, Output, RunOpts};

use super::files::{GuestFile, NOTE};
use super::service;
use crate::error::{InstanceError, Result, excerpt};
use crate::store::UserRecord;

/// The questions, the end of the old process, the start of the new one and the way back take
/// less.
const TIMEOUT: Duration = Duration::from_secs(120);

/// What came of it, and the release in use since; `None` without one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Renewal {
    pub outcome: Outcome,
    pub version: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outcome {
    /// No other release waits, and what the service started with still holds, if it runs.
    Current,
    Renewed,
    /// The new release does not start here, and the one before it goes on.
    Refused,
    /// Somebody needs what runs, or it could not be asked: it was left alone.
    Busy,
}

pub(super) fn files(user: &UserRecord) -> Vec<GuestFile> {
    let [renew, busy] = programs("", user);
    let program = |path, content| GuestFile {
        path,
        mode: 0o755,
        content,
    };
    vec![
        program("/usr/local/libexec/cm/codex-renew", renew),
        program("/usr/local/libexec/cm/codex-busy", busy),
    ]
}

/// `codex-renew` and `codex-busy`, for a Linux below `root`.
fn programs(root: &str, user: &UserRecord) -> [String; 2] {
    let version = env!("CARGO_PKG_VERSION");
    [
        service::with_functions(root, user, include_str!("codex-renew")),
        format!(
            "#!/usr/bin/python3 -IS\n{NOTE}VERSION = \"{version}\"\n{}",
            include_str!("codex-busy")
        ),
    ]
}

/// Changes to the release that waits, if one does, and starts the service again if what it
/// started with is out of date; neither while somebody needs what runs.
pub(super) async fn renew(client: &GuestClient) -> Result<Renewal> {
    let options = RunOpts {
        sudo: true,
        timeout: TIMEOUT,
        max_output: 4 * 1024,
        ..RunOpts::default()
    };
    renewal(&client.run(&renew_script(), options).await?)
}

fn renew_script() -> String {
    super::script("renew", &[], "exec /usr/local/libexec/cm/codex-renew\n")
}

/// What the program's one line says: a word, and the release.
fn renewal(output: &Output) -> Result<Renewal> {
    let remark = excerpt(&output.stderr_text());
    let text = output.stdout_text();
    let (word, version) = text.trim_end_matches('\n').split_once(' ').unzip();
    let outcome = match (output.status.is_success(), word) {
        (true, Some("current")) => Outcome::Current,
        (true, Some("renewed")) => Outcome::Renewed,
        (true, Some("refused")) => Outcome::Refused,
        (true, Some("busy")) => Outcome::Busy,
        _ => {
            return Err(InstanceError::GuestCommand {
                action: "renewing the Codex service",
                detail: format!("{:?}: {remark}", output.status),
            });
        }
    };
    if !remark.is_empty() {
        tracing::debug!(?outcome, %remark, "looked at the Codex service");
    }
    let version = version.filter(|name| !name.is_empty()).map(str::to_owned);
    Ok(Renewal { outcome, version })
}

#[cfg(all(test, unix))]
mod tests;
