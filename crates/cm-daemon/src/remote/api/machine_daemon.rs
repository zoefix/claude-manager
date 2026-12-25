//! [`Machine`] over the daemon: accounts from `instance.list`, kept up to date from its events,
//! folders from `folder.list`, what new conversations start with from the chat service, and
//! pictures from the accounts' folders.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError, Weak};

use async_trait::async_trait;
use cm_chat_proto::{InstanceId, PermissionModeId};
use cm_model::Provider;
use cm_proto::{
    ApiError, ClaudeModels, CodexModels, Event, FolderState, InstanceState, InstanceView,
    StartInstance,
};
use cm_remote::api::{Account, AccountOptions, AccountState, ComputerEvent};
use tokio::sync::broadcast;

use super::super::model_names::{shown, taken_by};
use super::super::options::modes_of;
use super::{Machine, OfferedFolder};
use crate::avatar::phone::Small;
use crate::chat::known_controls::AccountSeen;
use crate::codex::CodexAccounts;
use crate::daemon::Daemon;
use crate::remote::accounts::codex_standing;

/// The launch option that starts the account's conversations in full access when they name no
/// mode (`claude_launch/catalog.rs`).
const SKIP_PERMISSIONS: &str = "skip-permissions";

pub(crate) struct DaemonMachine {
    name: String,
    daemon: OnceLock<Weak<Daemon>>,
    known: Mutex<Option<Vec<Account>>>,
    /// Accounts whose conversations start in full access when they name no mode.
    skip_permissions: Mutex<HashSet<InstanceId>>,
    /// The newest picture made small for each account.
    avatars: Mutex<HashMap<InstanceId, Small>>,
    changes: broadcast::Sender<ComputerEvent>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Plain values; whole after any panic.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl DaemonMachine {
    pub(crate) fn new(name: String) -> Self {
        Self {
            name,
            daemon: OnceLock::new(),
            known: Mutex::new(None),
            skip_permissions: Mutex::default(),
            avatars: Mutex::default(),
            changes: broadcast::channel(64).0,
        }
    }

    /// Called once the daemon exists; reads its accounts, for what is pushed before any phone
    /// asks for them, and follows them and its conversation lists.
    pub(crate) fn bind(self: &std::sync::Arc<Self>, daemon: &std::sync::Arc<Daemon>) {
        let _ = self.daemon.set(std::sync::Arc::downgrade(daemon));
        let mut events = daemon.events.subscribe();
        let this = std::sync::Arc::downgrade(self);
        let shutdown = daemon.shutdown.clone();
        tokio::spawn(async move {
            if let Some(this) = this.upgrade()
                && let Err(error) = this.accounts().await
            {
                tracing::warn!(code = %error.code, "could not read the accounts for the phones");
            }
            loop {
                let event = tokio::select! {
                    () = shutdown.cancelled() => return,
                    event = events.recv() => event,
                };
                let Some(this) = this.upgrade() else {
                    return;
                };
                match event {
                    Ok(Event::InstanceStatus(change)) => this.status_changed(&change),
                    Ok(Event::InstanceChanged(view)) => this.instance_changed(&view),
                    Ok(Event::InstanceRemoved(removed)) => this.removed(removed.id),
                    Ok(Event::ConversationIndexChanged(_)) => {
                        let _ = this.changes.send(ComputerEvent::RecentChanged);
                    }
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
        });
    }

    pub(crate) fn daemon(&self) -> Result<std::sync::Arc<Daemon>, ApiError> {
        self.daemon
            .get()
            .and_then(Weak::upgrade)
            .ok_or_else(|| ApiError::internal("the daemon is stopping"))
    }

    /// Applies `change` to the account it is about, if it was read, and tells the phones.
    fn change(&self, id: InstanceId, change: impl FnOnce(&mut Account)) {
        let account = {
            let mut known = locked(&self.known);
            let Some(account) = known
                .as_mut()
                .and_then(|accounts| accounts.iter_mut().find(|account| account.id == id))
            else {
                return;
            };
            let before = account.clone();
            change(account);
            if *account == before {
                return;
            }
            account.clone()
        };
        let _ = self.changes.send(ComputerEvent::AccountChanged { account });
    }

    fn status_changed(&self, change: &cm_proto::StatusChanged) {
        let id = InstanceId::from(change.instance.as_uuid());
        self.change(id, |account| {
            account.state = state_of(&change.status.state);
            account.codex = change.status.codex.as_ref().map(codex_standing);
        });
    }

    /// Renamed, recoloured, a new picture, or a new account.
    fn instance_changed(&self, view: &InstanceView) {
        let Ok(daemon) = self.daemon() else {
            return;
        };
        let now = account_of(&daemon, view);
        self.note_launch(view);
        let is_new = {
            let mut known = locked(&self.known);
            match known.as_mut() {
                None => return,
                Some(accounts) if accounts.iter().any(|account| account.id == now.id) => false,
                Some(accounts) => {
                    accounts.push(now.clone());
                    true
                }
            }
        };
        if is_new {
            let _ = self
                .changes
                .send(ComputerEvent::AccountChanged { account: now });
        } else {
            self.change(now.id, |account| *account = now.clone());
        }
    }

    fn removed(&self, id: cm_model::InstanceId) {
        let id = InstanceId::from(id.as_uuid());
        let was_known = locked(&self.known).as_mut().is_some_and(|accounts| {
            let before = accounts.len();
            accounts.retain(|account| account.id != id);
            accounts.len() != before
        });
        locked(&self.avatars).remove(&id);
        if was_known {
            let _ = self
                .changes
                .send(ComputerEvent::AccountRemoved { account: id });
        }
    }

    fn note_launch(&self, view: &InstanceView) {
        let id = InstanceId::from(view.instance.id.as_uuid());
        let skips = view
            .instance
            .claude_options
            .iter()
            .any(|option| option == SKIP_PERMISSIONS);
        let mut skipping = locked(&self.skip_permissions);
        if skips {
            skipping.insert(id);
        } else {
            skipping.remove(&id);
        }
    }
}

fn state_of(state: &InstanceState) -> AccountState {
    match state {
        InstanceState::Running => AccountState::Running,
        InstanceState::Stopping | InstanceState::Deleting => AccountState::Stopping,
        // Starting it says that it moves.
        InstanceState::Stopped | InstanceState::Moving { .. } => AccountState::Stopped,
        InstanceState::Starting { .. } => AccountState::Starting { percent: None },
        InstanceState::Failed { .. } => AccountState::Failed {
            code: "startFailed".to_owned(),
        },
    }
}

fn account_of(daemon: &Daemon, view: &InstanceView) -> Account {
    Account {
        id: InstanceId::from(view.instance.id.as_uuid()),
        name: cm_remote::fit_text(view.instance.name.as_str(), cm_remote::MAX_NAME_LEN),
        color_index: cm_model::Color::ALL
            .iter()
            .position(|color| *color == view.instance.color)
            .and_then(|index| u8::try_from(index).ok())
            .unwrap_or(0),
        state: state_of(&view.status.state),
        is_startable: daemon.auth.permit(&view.instance).is_ok(),
        avatar: view.instance.avatar.clone(),
        chat_start_blocked: None,
        has_claude: view.instance.has_claude,
        codex: view.status.codex.as_ref().map(codex_standing),
    }
}

/// What a new conversation with the account's Claude starts with, from what its Claude Code offers
/// and what its conversations reported. The default mode is the one the person's newest
/// conversation tab started in; otherwise full access where the account starts its conversations
/// so, otherwise not known.
fn options_from(
    offered: ClaudeModels,
    seen: AccountSeen,
    skips_permissions: bool,
) -> AccountOptions {
    let mut options = modes_of(Provider::Claude);
    // What a conversation ran on when it named none also follows the account's own settings.
    let default = seen.default_model.or(offered.default_model);
    (options.models, options.model) = shown(offered.models, default);
    options.mode = seen
        .desktop_mode
        .or(skips_permissions.then_some(PermissionModeId::Bypass));
    options
}

/// The same with its Codex, which says itself what it picks. Without a tab's mode, the account's
/// own settings of Codex decide.
fn codex_options_from(offered: CodexModels, seen: &AccountSeen) -> AccountOptions {
    let mut options = modes_of(Provider::Codex);
    (options.models, options.model) = shown(offered.models, offered.default_model);
    options.mode = seen.codex_mode;
    options
}

#[async_trait]
impl Machine for DaemonMachine {
    fn name(&self) -> String {
        self.name.clone()
    }

    async fn accounts(&self) -> Result<Vec<Account>, ApiError> {
        let daemon = self.daemon()?;
        let views = crate::views::instance_views(&daemon).await?;
        for view in &views {
            self.note_launch(view);
        }
        let accounts: Vec<Account> = views.iter().map(|view| account_of(&daemon, view)).collect();
        *locked(&self.known) = Some(accounts.clone());
        Ok(accounts)
    }

    fn known(&self) -> Option<Vec<Account>> {
        locked(&self.known).clone()
    }

    async fn start_account(&self, account: InstanceId) -> Result<Account, ApiError> {
        let daemon = self.daemon()?;
        crate::handlers::instances::start(
            &daemon,
            StartInstance {
                instance: account.to_string(),
                wait: false,
            },
        )
        .await?;
        let accounts = self.accounts().await?;
        accounts
            .into_iter()
            .find(|known| known.id == account)
            .ok_or_else(|| ApiError::not_found("account", "?"))
    }

    async fn folders(&self, account: InstanceId) -> Result<Vec<OfferedFolder>, ApiError> {
        let daemon = self.daemon()?;
        let model = cm_model::InstanceId::from(account.as_uuid());
        let mut views = crate::handlers::folders::list(&daemon).await?;
        views.retain(|view| view.state == FolderState::Ok && view.instances.contains(&model));
        views.sort_by(|a, b| {
            (b.workspace_of == Some(model))
                .cmp(&(a.workspace_of == Some(model)))
                .then(b.created_at.cmp(&a.created_at))
        });
        let home = daemon.mcp.home().to_owned();
        Ok(views
            .into_iter()
            .map(|view| OfferedFolder {
                id: format!("f{}", view.id.as_uuid().simple()),
                name: super::folder_name(&view.path),
                location: super::shown_location(&view.path, &home),
                is_read_only: view.read_only.contains(&model),
                is_account_folder: view.workspace_of == Some(model),
                path: view.path,
            })
            .collect())
    }

    fn options(&self, account: InstanceId, provider: Provider) -> AccountOptions {
        let Ok(daemon) = self.daemon() else {
            return modes_of(provider);
        };
        let instance = cm_model::InstanceId::from(account.as_uuid());
        let seen = daemon.chat.known.of(account);
        match provider {
            Provider::Claude => {
                let skips = locked(&self.skip_permissions).contains(&account);
                let offered = crate::claude_models::of(&daemon, instance, None);
                options_from(offered, seen, skips)
            }
            Provider::Codex => {
                let offered = CodexAccounts::models(daemon.codex.as_ref(), instance);
                codex_options_from(offered, &seen)
            }
        }
    }

    fn models_taken(&self, account: InstanceId, provider: Provider) -> Vec<String> {
        let mut models = self.options(account, provider).models;
        if let Ok(daemon) = self.daemon() {
            let instance = cm_model::InstanceId::from(account.as_uuid());
            models.extend(match provider {
                Provider::Claude => crate::claude_models::of(&daemon, instance, None).models,
                Provider::Codex => CodexAccounts::models(daemon.codex.as_ref(), instance).models,
            });
        }
        taken_by(models)
    }

    async fn avatar(&self, account: InstanceId) -> Result<Option<Small>, ApiError> {
        let daemon = self.daemon()?;
        let id = cm_model::InstanceId::from(account.as_uuid());
        let instance = daemon
            .store
            .call(move |store| store.instance(id))
            .await?
            .ok_or_else(|| ApiError::not_found("account", "?"))?;
        let Some(version) = instance.avatar else {
            locked(&self.avatars).remove(&account);
            return Ok(None);
        };
        if let Some(made) = locked(&self.avatars)
            .get(&account)
            .filter(|made| made.version == version)
        {
            return Ok(Some(made.clone()));
        }
        let folder = daemon.paths.instance_dir(id);
        let read = tokio::task::spawn_blocking(move || crate::avatar::file::read(&folder))
            .await
            .map_err(|_| ApiError::internal("reading the picture did not finish"))?;
        let png = match read {
            Ok(Some(png)) => png,
            Ok(None) => return Ok(None),
            Err(error) => {
                tracing::warn!(instance = %id, error = %crate::errors::Chain(&error), "could not read an account's picture for a phone");
                return Ok(None);
            }
        };
        let made = match crate::avatar::phone::small(png).await {
            Ok(made) => made,
            Err(error) => {
                tracing::warn!(instance = %id, code = %error.code, "could not make an account's picture small for a phone");
                return Ok(None);
            }
        };
        locked(&self.avatars).insert(account, made.clone());
        Ok(Some(made))
    }

    fn changes(&self) -> broadcast::Receiver<ComputerEvent> {
        self.changes.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::ModelChoice;

    use super::*;

    fn offered(models: Vec<ModelChoice>, default_model: Option<&str>) -> ClaudeModels {
        ClaudeModels {
            instance: cm_model::InstanceId::generate(),
            engine: cm_proto::ClaudeEngine::Cli,
            models,
            default_model: default_model.map(str::to_owned),
            read_at: None,
        }
    }

    fn choice(id: &str, label: &str) -> ModelChoice {
        ModelChoice {
            id: id.to_owned(),
            label: label.to_owned(),
            model: Some(format!("claude-{id}-6")),
            ..ModelChoice::default()
        }
    }

    #[test]
    fn offers_what_the_accounts_claude_code_does() {
        let listed = || {
            let models = vec![choice("opus", "Opus 6"), choice("sonnet", "Sonnet 6")];
            offered(models, Some("claude-opus-6"))
        };
        let options = options_from(listed(), AccountSeen::default(), false);
        let models: Vec<(&str, &str)> = options
            .models
            .iter()
            .map(|choice| (choice.id.as_str(), choice.label.as_str()))
            .collect();
        assert_eq!(models, vec![("opus", "Opus 6"), ("sonnet", "Sonnet 6")]);
        assert_eq!(options.model.as_deref(), Some("opus"));
        assert_eq!((options.mode, options.modes.len()), (None, 5));
        // Its settings may name another model for conversations that name none.
        let seen = AccountSeen {
            default_model: Some("claude-sonnet-6".to_owned()),
            desktop_mode: Some(PermissionModeId::Auto),
            ..AccountSeen::default()
        };
        let options = options_from(listed(), seen, false);
        assert_eq!(options.model.as_deref(), Some("sonnet"));
        assert_eq!(options.mode, Some(PermissionModeId::Auto));
    }

    #[test]
    fn a_tabs_mode_comes_before_the_accounts_own_launch_option() {
        let options =
            |seen: AccountSeen, skips: bool| options_from(offered(Vec::new(), None), seen, skips);
        let unseen = AccountSeen::default();
        assert_eq!(options(unseen.clone(), false), modes_of(Provider::Claude));
        assert_eq!(options(unseen, true).mode, Some(PermissionModeId::Bypass));
        let tab = AccountSeen {
            desktop_mode: Some(PermissionModeId::Plan),
            ..AccountSeen::default()
        };
        assert_eq!(
            options(tab, true).mode,
            Some(PermissionModeId::Plan),
            "a tab that named its mode was not started in full access"
        );
    }

    #[test]
    fn a_conversation_with_codex_is_offered_what_codex_lists() {
        let listed = |id: &str, label: &str| ModelChoice {
            id: id.to_owned(),
            label: label.to_owned(),
            ..ModelChoice::default()
        };
        let offered = CodexModels {
            instance: cm_model::InstanceId::generate(),
            models: vec![
                listed("gpt-5.2-codex", "GPT-5.2-Codex"),
                listed("gpt-5.2-codex-mini", ""),
            ],
            default_model: Some("gpt-5.2-codex".to_owned()),
            read_at: None,
        };
        // What was seen of Claude in the same account is nothing to it.
        let seen = AccountSeen {
            default_model: Some("claude-sonnet-6".to_owned()),
            desktop_mode: Some(PermissionModeId::Auto),
            ..AccountSeen::default()
        };
        let options = codex_options_from(offered.clone(), &seen);
        let models: Vec<(&str, &str)> = options
            .models
            .iter()
            .map(|choice| (choice.id.as_str(), choice.label.as_str()))
            .collect();
        assert_eq!(
            models,
            vec![
                ("gpt-5.2-codex", "GPT-5.2-Codex"),
                ("gpt-5.2-codex-mini", "gpt-5.2-codex-mini"),
            ]
        );
        assert_eq!(options.model.as_deref(), Some("gpt-5.2-codex"));
        assert_eq!((options.mode, options.modes.len()), (None, 4));
        let seen = AccountSeen {
            codex_mode: Some(PermissionModeId::AcceptEdits),
            ..seen
        };
        let options = codex_options_from(offered, &seen);
        assert_eq!(options.mode, Some(PermissionModeId::AcceptEdits));
    }
}
