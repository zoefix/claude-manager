//! The script that takes Claude Code out of Linux (`remove.sh`), and what became of it.

use std::time::Duration;

use cm_guest::{ExitStatus, RunOpts};

use crate::error::{InstanceError, Result, excerpt};
use crate::machine::Machine;
use crate::store::UserRecord;

/// Far more than programs that do not want to end and a large history can take.
const TIMEOUT: Duration = Duration::from_secs(120);
/// How the script ends when what is to go leads to another folder.
const LINKED: ExitStatus = ExitStatus::Code(3);

pub(super) struct Removal<'a> {
    pub machine: &'a Machine,
    pub deletes_records: bool,
}

impl Removal<'_> {
    /// Ends the programs that run, unless something is in the way of removing them: then
    /// nothing was touched.
    pub(super) async fn end_programs(&self) -> Result<()> {
        self.run(true).await
    }

    pub(super) async fn take_out(&self) -> Result<()> {
        self.run(false).await
    }

    async fn run(&self, only_ends: bool) -> Result<()> {
        let options = RunOpts {
            timeout: TIMEOUT,
            ..RunOpts::sudo()
        };
        let script = script("", &self.machine.user, only_ends, self.deletes_records);
        let client = self.machine.connected_client().await?;
        let output = client.run(&script, options).await?;
        if output.status.is_success() {
            return Ok(());
        }
        Err(not_removed(&output.status, &output.stderr_text()))
    }
}

/// The script's reason is the last it said.
pub(super) fn not_removed(status: &ExitStatus, said: &str) -> InstanceError {
    let reason = said.lines().rfind(|line| !line.trim().is_empty());
    InstanceError::ClaudeNotRemoved {
        is_linked: *status == LINKED,
        reason: excerpt(reason.unwrap_or("the removal was cut off")),
    }
}

pub(super) fn script(
    root: &str,
    user: &UserRecord,
    only_ends: bool,
    deletes_records: bool,
) -> String {
    let yes = |is_so: bool| if is_so { "yes" } else { "" }.to_owned();
    let told = [
        ("root", root.to_owned()),
        ("uid", user.uid.to_string()),
        ("home", user.home.clone()),
        ("only_ends", yes(only_ends)),
        ("deletes_records", yes(deletes_records)),
    ];
    let told: String = told
        .iter()
        .map(|(name, value)| format!("{name}={}\n", cm_guest::quote(value)))
        .collect();
    format!(
        "# cm-claude-code: remove\n{told}{}",
        include_str!("remove.sh")
    )
}
