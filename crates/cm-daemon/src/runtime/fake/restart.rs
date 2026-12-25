//! A simulated start takes of the account's settings what a real one does, once: what changes
//! after that waits for the next start.

use cm_model::{ClaudeVersion, HardwareProfile, Instance, Resources};

use super::{FakeAccount, lock};

/// An account as it is now, and as its start took it; `None` until it did.
pub(super) struct Settings {
    now: Instance,
    taken: Option<Instance>,
}

impl Settings {
    pub(super) fn of(account: &Instance) -> Self {
        Self {
            now: account.clone(),
            taken: None,
        }
    }
}

impl FakeAccount {
    fn with_settings<T>(&self, work: impl FnOnce(&mut Settings) -> T) -> Option<T> {
        lock(&self.runtime.settings).get_mut(&self.id).map(work)
    }

    pub(super) fn change_settings(&self, account: &Instance) {
        self.with_settings(|settings| settings.now = account.clone());
    }

    /// A start begins, which has yet to take them.
    pub(super) fn forget_taken_settings(&self) {
        self.with_settings(|settings| settings.taken = None);
    }

    pub(super) fn take_settings(&self) {
        self.with_settings(|settings| settings.taken = Some(settings.now.clone()));
    }

    pub(crate) fn needs_restart(&self) -> bool {
        self.with_settings(|settings| {
            let taken = settings.taken.as_ref();
            taken.is_some_and(|taken| only_at_a_start(taken) != only_at_a_start(&settings.now))
        })
        .unwrap_or_default()
    }
}

fn only_at_a_start(account: &Instance) -> (Resources, &HardwareProfile, Option<ClaudeVersion>) {
    (account.resources, &account.hardware, account.claude_version)
}
