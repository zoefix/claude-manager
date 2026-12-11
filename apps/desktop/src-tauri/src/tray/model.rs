//! What the menu bar extra shows, kept current from daemon events: each account's name and
//! state, phone remote control, and whether the person wants the extra at all.

use cm_model::{InstanceId, LanguagePreference};
use cm_proto::{Event, InstanceState, InstanceView};

use super::remote::Remote;
use super::terminals::PhoneTerminals;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AccountState {
    Stopped,
    Starting,
    Running,
    Stopping,
    Failed,
    Deleting,
}

impl AccountState {
    fn of(state: &InstanceState) -> Self {
        match state {
            InstanceState::Stopped => Self::Stopped,
            InstanceState::Starting { .. } => Self::Starting,
            InstanceState::Running => Self::Running,
            InstanceState::Stopping => Self::Stopping,
            InstanceState::Failed { .. } => Self::Failed,
            InstanceState::Deleting => Self::Deleting,
        }
    }

    pub(crate) fn is_active(self) -> bool {
        matches!(self, Self::Starting | Self::Running | Self::Stopping)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Account {
    pub(crate) id: InstanceId,
    pub(crate) slot: u32,
    pub(crate) name: String,
    pub(crate) state: AccountState,
    sort_order: u32,
}

impl Account {
    fn of(view: &InstanceView) -> Self {
        Self {
            id: view.instance.id,
            slot: view.instance.slot.get(),
            name: view.instance.name.to_string(),
            state: AccountState::of(&view.status.state),
            sort_order: view.instance.sort_order,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TrayModel {
    /// In sidebar order. Empty until the first snapshot.
    pub(crate) accounts: Vec<Account>,
    pub(crate) is_connected: bool,
    /// `None` until the preferences are known, so a hidden extra never flashes at launch.
    pub(crate) is_wanted: Option<bool>,
    pub(crate) language: Option<LanguagePreference>,
    pub(crate) remote: Remote,
    /// Counts snapshots, so `remote.status` is asked for once after each.
    pub(crate) snapshots: u64,
    /// How many tasks need the person in 協作, as the window counts them for the Dock badge.
    pub(crate) unseen: u32,
    /// Phones with a conversation's terminal open; listed again after each snapshot.
    pub(crate) phone_terminals: PhoneTerminals,
}

impl TrayModel {
    pub(crate) const fn new() -> Self {
        Self {
            accounts: Vec::new(),
            is_connected: false,
            is_wanted: None,
            language: None,
            remote: Remote::Unknown,
            snapshots: 0,
            unseen: 0,
            phone_terminals: PhoneTerminals::new(),
        }
    }

    /// Applies an event; returns whether anything shown changed.
    pub(crate) fn apply(&mut self, event: &Event) -> bool {
        let before = self.clone();
        match event {
            Event::Snapshot(snapshot) => {
                self.accounts = snapshot.instances.iter().map(Account::of).collect();
                self.sort();
                self.is_wanted = Some(snapshot.preferences.menu_bar);
                self.language = Some(snapshot.preferences.language);
                // A snapshot leaves phone remote control and the hosts out; both are asked for
                // again.
                self.remote = Remote::Unknown;
                self.phone_terminals = PhoneTerminals::new();
                self.snapshots += 1;
            }
            Event::InstanceChanged(view) => {
                let account = Account::of(view);
                match self
                    .accounts
                    .iter_mut()
                    .find(|known| known.id == account.id)
                {
                    Some(known) => *known = account,
                    None => self.accounts.push(account),
                }
                self.sort();
            }
            Event::InstanceRemoved(removed) => {
                self.accounts.retain(|account| account.id != removed.id);
            }
            Event::InstanceStatus(change) => {
                if let Some(account) = self
                    .accounts
                    .iter_mut()
                    .find(|account| account.id == change.instance)
                {
                    account.state = AccountState::of(&change.status.state);
                }
            }
            Event::PrefsChanged(preferences) => {
                self.is_wanted = Some(preferences.menu_bar);
                self.language = Some(preferences.language);
            }
            Event::RemoteChanged(status) => self.remote = Remote::of(status),
            Event::RemotePairing(pairing) => self.remote.follow_pairing(pairing),
            Event::ChatHostChanged(host) => self.phone_terminals.follow(host),
            Event::ChatHostRemoved(removed) => self.phone_terminals.forget(&removed.id),
            _ => {}
        }
        *self != before
    }

    pub(crate) fn has_active_accounts(&self) -> bool {
        self.accounts
            .iter()
            .any(|account| account.state.is_active())
    }

    fn sort(&mut self) {
        self.accounts
            .sort_by_key(|account| (account.sort_order, account.slot));
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::{Removed, StatusChanged};
    use serde_json::json;

    use super::*;

    fn view(id: &str, slot: u32, name: &str, sort_order: u32) -> InstanceView {
        serde_json::from_value(json!({
            "instance": {
                "id": id, "slot": slot, "name": name, "color": "blue", "proxyId": null,
                "environment": {"timezone": "Asia/Taipei", "locale": "zh_TW.UTF-8"},
                "resources": {"cpus": 4, "memoryMib": 4096, "diskGib": 32},
                "shareSessions": true, "sortOrder": sort_order,
                "createdAt": "2026-10-14T10:00:00Z", "updatedAt": "2026-10-14T10:00:00Z"
            },
            "status": {
                "state": {"kind": "stopped"}, "since": "2026-10-14T10:00:00Z", "sessions": 0,
                "pendingRestart": false, "signedInAs": null, "lastError": null
            }
        }))
        .unwrap()
    }

    const WORK: &str = "01927e8c-0000-7000-8000-000000000001";
    const HOME: &str = "01927e8c-0000-7000-8000-000000000002";

    #[test]
    fn follows_accounts_and_their_states_in_sidebar_order() {
        let mut model = TrayModel::new();
        assert!(model.apply(&Event::InstanceChanged(Box::new(view(WORK, 1, "Work", 1)))));
        assert!(model.apply(&Event::InstanceChanged(Box::new(view(HOME, 2, "Home", 0)))));
        let names: Vec<&str> = model.accounts.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Home", "Work"]);

        let mut running = view(WORK, 1, "Work", 1).status;
        running.state = InstanceState::Running;
        let id = model.accounts[1].id;
        assert!(model.apply(&Event::InstanceStatus(Box::new(StatusChanged {
            instance: id,
            status: running,
        }))));
        assert!(model.has_active_accounts());

        assert!(model.apply(&Event::InstanceRemoved(Removed { id })));
        assert!(!model.has_active_accounts());
        assert!(!model.apply(&Event::DaemonStopping));
    }

    #[test]
    fn follows_phone_remote_control_and_forgets_it_at_each_snapshot() {
        let status: cm_proto::RemoteStatus = serde_json::from_value(json!({
            "isEnabled": true,
            "link": {"state": "connected", "since": "2026-11-21T10:00:00Z"},
            "phones": [],
            "isKeepingAwake": true,
            "phoneLimit": 5,
        }))
        .unwrap();
        let mut model = TrayModel::new();
        assert!(model.apply(&Event::RemoteChanged(Box::new(status.clone()))));
        assert!(
            model
                .remote
                .summary()
                .is_some_and(|remote| remote.is_keeping_awake)
        );
        assert!(!model.apply(&Event::RemoteChanged(Box::new(status))));

        let snapshot = crate::test_fixtures::snapshot(Vec::new());
        assert!(model.apply(&Event::Snapshot(Box::new(snapshot))));
        assert_eq!(model.remote, Remote::Unknown);
        assert_eq!(model.snapshots, 1);
    }

    #[test]
    fn follows_phones_at_terminals_and_forgets_them_at_each_snapshot() {
        let host: cm_proto::ChatHost = serde_json::from_value(json!({
            "id": "h1", "instance": WORK, "cwd": "/Users/me/app", "record": {}, "revision": 1,
            "appVersion": "0.1.60", "state": {"kind": "live"}, "terminal": null, "bridge": null,
            "engine": "daemon", "chat": null,
            "phoneTerminals": [{"phone": "p1", "name": "Zoe 的 iPhone"}],
        }))
        .unwrap();
        let mut model = TrayModel::new();
        assert!(model.apply(&Event::ChatHostChanged(Box::new(host.clone()))));
        assert_eq!(model.phone_terminals.names(), ["Zoe 的 iPhone"]);
        assert!(!model.apply(&Event::ChatHostChanged(Box::new(host))));
        assert!(model.apply(&Event::ChatHostRemoved(Removed { id: "h1".into() })));
        assert!(model.phone_terminals.names().is_empty());
    }

    #[test]
    fn learns_whether_the_extra_is_wanted_from_the_preferences() {
        let mut model = TrayModel::new();
        assert_eq!(model.is_wanted, None);
        let preferences = cm_model::Preferences {
            menu_bar: false,
            ..cm_model::Preferences::default()
        };
        assert!(model.apply(&Event::PrefsChanged(Box::new(preferences))));
        assert_eq!(model.is_wanted, Some(false));
    }
}
