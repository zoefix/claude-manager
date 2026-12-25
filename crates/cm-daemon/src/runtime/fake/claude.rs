//! Whether a simulated account has Claude, as this runtime was told: when the daemon met it, and
//! since ([`FakeAccount::want_claude`], [`FakeAccount::remove_claude`]).

use cm_instance::InstanceError;
use cm_proto::{ApiError, DesktopApp, SetupState, SetupStep};
use tokio::sync::watch;

use super::{FakeAccount, lock, programs};
use crate::runtime::real::mapping;

impl FakeAccount {
    /// As in a real account, a running Linux sets Claude Code up at once (`setup`). It never
    /// fails here, so that there is nothing to try again.
    pub(crate) fn want_claude(&self) {
        let is_new = !self.has_claude.send_replace(true);
        let is_running = self.setup.borrow().is_some();
        if is_new && is_running && !self.has_claude_code() {
            self.set_setup(SetupState::Running {
                step: SetupStep::ClaudeCode,
                progress: None,
            });
        }
    }

    pub(crate) async fn remove_claude(&self, deletes_records: bool) -> Result<(), ApiError> {
        if self.setup.borrow().is_none() {
            return Err(self.failed(InstanceError::NotRunning));
        }
        self.has_claude.send_replace(false);
        let desktops = lock(&self.runtime.claude_desktops).remove(&self.id);
        for desktop in desktops.into_iter().flatten() {
            desktop.cancel();
        }
        programs::all_ended(self.runtime.programs.end_claude(self.id)).await;
        tokio::time::sleep(self.runtime.step).await;
        if lock(&self.runtime.claude_kept).contains(&self.id) {
            return Err(self.failed(InstanceError::ClaudeNotRemoved {
                is_linked: false,
                reason: "a test keeps it there".into(),
            }));
        }
        lock(&self.runtime.claude_code).remove(&self.id);
        lock(&self.runtime.desktops).remove(&(self.id, DesktopApp::Claude));
        if deletes_records {
            lock(&self.runtime.sign_ins).remove(&self.id);
        }
        Ok(())
    }

    /// Its Linux holds Claude Code, running or not.
    pub(crate) fn has_claude_code(&self) -> bool {
        lock(&self.runtime.claude_code).contains(&self.id)
    }

    /// From now on Claude cannot be taken out of this account, or can again.
    pub(crate) fn keep_claude(&self, is_kept: bool) {
        let mut kept = lock(&self.runtime.claude_kept);
        if is_kept {
            kept.insert(self.id);
        } else {
            kept.remove(&self.id);
        }
    }

    fn failed(&self, error: InstanceError) -> ApiError {
        mapping::instance_error(error, &self.command())
    }
}

/// Resolves once the account has no Claude.
pub(super) async fn taken_away(mut has_claude: watch::Receiver<bool>) {
    // An account that is gone loses nothing any more.
    if has_claude.wait_for(|has| !has).await.is_err() {
        std::future::pending().await
    }
}
