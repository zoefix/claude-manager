//! What this daemon learned of each account's new conversations from its own: the model the CLI
//! picked when a conversation named none, and the mode the person's newest conversation tab
//! started in. Only what conversations reported or the desktop asked for: nothing of the CLI's
//! settings is read, and which models there are is `crate::claude_models`'s. In memory; a restart
//! learns the model again, and reads the mode back from the conversations it kept
//! (`known_recall.rs`).

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

use cm_model::Provider;
use cm_proto::chat::{ChatControls, InstanceId, PermissionModeId};

/// What new conversations of one account start with, as far as this daemon saw.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct AccountSeen {
    /// The model the CLI ran a conversation on that named none.
    pub(crate) default_model: Option<String>,
    /// The mode the person's newest conversation tab with Claude started in; `None` when it named
    /// none, or none started since the daemon did.
    pub(crate) desktop_mode: Option<PermissionModeId>,
    /// The same of their newest tab with Codex.
    pub(crate) codex_mode: Option<PermissionModeId>,
}

impl AccountSeen {
    fn mode_with(&mut self, provider: Provider) -> &mut Option<PermissionModeId> {
        match provider {
            Provider::Claude => &mut self.desktop_mode,
            Provider::Codex => &mut self.codex_mode,
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct KnownControls {
    book: Mutex<Book>,
}

#[derive(Debug, Default)]
struct Book {
    accounts: HashMap<InstanceId, AccountSeen>,
    /// Accounts a tab started a new conversation of since the daemon started, and with whom: what
    /// a restart read back gives way to them.
    started: HashSet<(InstanceId, Provider)>,
    /// How often the default of each account's Claude Code changed.
    eras: HashMap<InstanceId, u64>,
}

impl KnownControls {
    fn book(&self) -> MutexGuard<'_, Book> {
        // Plain values; whole after any panic.
        self.book.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The default the account's Claude Code has now, by number: what a conversation says of it
    /// counts for as long as the number is the one it started with.
    pub(crate) fn era(&self, instance: InstanceId) -> u64 {
        self.book().eras.get(&instance).copied().unwrap_or_default()
    }

    /// A conversation of `instance` that started in `era` reported its controls. `is_own_pick`:
    /// it started new, without a model, so the one it runs on is the CLI's own choice unless a
    /// viewer picked one since. One taken up again goes on with the model it had, whatever new
    /// ones start with now.
    pub(crate) fn saw(
        &self,
        instance: InstanceId,
        era: u64,
        controls: &ChatControls,
        is_own_pick: bool,
    ) {
        let mut book = self.book();
        if is_own_pick
            && era == book.eras.get(&instance).copied().unwrap_or_default()
            && controls.picked_model.is_none()
            && let Some(model) = controls.model.as_ref().filter(|model| !model.is_empty())
        {
            book.accounts.entry(instance).or_default().default_model = Some(model.clone());
        }
    }

    /// The account's Claude Code has another default now: what a conversation of before runs on
    /// says nothing any more.
    pub(crate) fn default_changed(&self, instance: InstanceId) {
        let mut book = self.book();
        *book.eras.entry(instance).or_default() += 1;
        if let Some(seen) = book.accounts.get_mut(&instance) {
            seen.default_model = None;
        }
    }

    /// The person started a new conversation tab of `instance` with `provider` in `mode`.
    pub(crate) fn desktop_started(
        &self,
        instance: InstanceId,
        provider: Provider,
        mode: Option<PermissionModeId>,
    ) {
        let mut book = self.book();
        book.started.insert((instance, provider));
        let seen = book.accounts.entry(instance).or_default();
        *seen.mode_with(provider) = mode;
    }

    /// The mode the newest conversation tab of `instance` with `provider` an earlier daemon kept
    /// started in, unless a tab started one since.
    pub(crate) fn recalled(
        &self,
        instance: InstanceId,
        provider: Provider,
        mode: Option<PermissionModeId>,
    ) {
        let mut book = self.book();
        if !book.started.contains(&(instance, provider)) {
            let seen = book.accounts.entry(instance).or_default();
            *seen.mode_with(provider) = mode;
        }
    }

    pub(crate) fn of(&self, instance: InstanceId) -> AccountSeen {
        self.book()
            .accounts
            .get(&instance)
            .cloned()
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_clis_own_pick_per_account() {
        let known = KnownControls::default();
        let work: InstanceId = "0194e3a0-0000-7000-8000-000000000001".parse().unwrap();
        let home: InstanceId = "0194e3a0-0000-7000-8000-000000000002".parse().unwrap();
        let runs_on = |model: &str| ChatControls {
            model: Some(model.to_owned()),
            ..ChatControls::default()
        };
        known.saw(work, 0, &runs_on("claude-opus-5-5"), true);
        assert_eq!(
            known.of(work).default_model.as_deref(),
            Some("claude-opus-5-5")
        );
        assert_eq!(known.of(home), AccountSeen::default());

        known.saw(work, 0, &runs_on("claude-sonnet-4-5"), false);
        let picked = ChatControls {
            picked_model: Some("sonnet".to_owned()),
            ..runs_on("claude-sonnet-4-5")
        };
        known.saw(work, 0, &picked, true);
        assert_eq!(
            known.of(work).default_model.as_deref(),
            Some("claude-opus-5-5"),
            "a model someone named is not the account's default"
        );

        known.desktop_started(work, Provider::Claude, Some(PermissionModeId::Auto));
        assert_eq!(known.of(work).desktop_mode, Some(PermissionModeId::Auto));
        known.default_changed(work);
        assert_eq!(known.of(work).default_model, None);
        assert_eq!(known.of(work).desktop_mode, Some(PermissionModeId::Auto));
        known.desktop_started(work, Provider::Claude, None);
        assert_eq!(known.of(work).desktop_mode, None);
    }

    #[test]
    fn a_conversation_of_before_says_nothing_of_the_new_default() {
        let known = KnownControls::default();
        let work: InstanceId = "0194e3a0-0000-7000-8000-000000000001".parse().unwrap();
        let runs_on = |model: &str| ChatControls {
            model: Some(model.to_owned()),
            ..ChatControls::default()
        };
        let before = known.era(work);
        known.saw(work, before, &runs_on("claude-opus-5-5"), true);
        known.default_changed(work);
        // It goes on, and says its controls again at every switch.
        known.saw(work, before, &runs_on("claude-opus-5-5"), true);
        assert_eq!(known.of(work).default_model, None);

        known.saw(work, known.era(work), &runs_on("claude-opus-6"), true);
        assert_eq!(
            known.of(work).default_model.as_deref(),
            Some("claude-opus-6")
        );
    }

    #[test]
    fn what_a_restart_reads_back_gives_way_to_a_tab_started_since() {
        let known = KnownControls::default();
        let work: InstanceId = "0194e3a0-0000-7000-8000-000000000001".parse().unwrap();
        let home: InstanceId = "0194e3a0-0000-7000-8000-000000000002".parse().unwrap();
        known.recalled(work, Provider::Claude, Some(PermissionModeId::AcceptEdits));
        assert_eq!(
            known.of(work).desktop_mode,
            Some(PermissionModeId::AcceptEdits)
        );
        known.desktop_started(home, Provider::Claude, Some(PermissionModeId::Plan));
        known.recalled(home, Provider::Claude, Some(PermissionModeId::Auto));
        assert_eq!(
            known.of(home).desktop_mode,
            Some(PermissionModeId::Plan),
            "the tab's word is newer"
        );
        known.desktop_started(work, Provider::Claude, None);
        known.recalled(work, Provider::Claude, Some(PermissionModeId::Auto));
        assert_eq!(known.of(work).desktop_mode, None);
    }

    #[test]
    fn a_tab_with_one_provider_says_nothing_of_the_other() {
        let known = KnownControls::default();
        let work: InstanceId = "0194e3a0-0000-7000-8000-000000000001".parse().unwrap();
        let modes = || {
            let seen = known.of(work);
            (seen.desktop_mode, seen.codex_mode)
        };
        known.desktop_started(work, Provider::Codex, Some(PermissionModeId::AcceptEdits));
        assert_eq!(modes(), (None, Some(PermissionModeId::AcceptEdits)));
        for provider in Provider::ALL {
            known.recalled(work, provider, Some(PermissionModeId::Plan));
        }
        assert_eq!(
            modes(),
            (
                Some(PermissionModeId::Plan),
                Some(PermissionModeId::AcceptEdits)
            )
        );
    }
}
