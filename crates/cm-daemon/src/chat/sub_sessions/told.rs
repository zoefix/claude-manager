//! Whom a sub-session can be with, told to the plugin of each conversation with Claude, whose
//! tools say it (`agents.rs`): as the conversation starts, and again once that changed. The tools
//! of a conversation with Codex are the daemon's own and need none of this.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use cm_chat::wire::BridgeCommand;
use cm_model::{InstanceId, Provider};
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

use super::SubSessions;
use super::agents::{Agents, no_choice};
use crate::chat::service::ChatService;
use crate::chat_host::Host;

/// Changes that come this close together are told as one: an install says how far it is.
const SETTLE: Duration = Duration::from_millis(500);

/// What one conversation's plugin was told last.
struct Said {
    account: InstanceId,
    /// None where its account had one agent alone, of which nothing is said.
    about: Option<String>,
}

#[derive(Default)]
pub(super) struct Told {
    /// By host.
    said: HashMap<String, Said>,
    /// Goes up with each change of the accounts' agents: what was put together before may be old.
    changes: u64,
}

impl Told {
    pub(super) fn forget(&mut self, host: &str) {
        self.said.remove(host);
    }
}

/// What the plugin of the conversation starting in `host` is told; nothing where its account has
/// one agent alone.
pub(super) async fn greeting(rules: &SubSessions, host: &Host) -> Option<BridgeCommand> {
    let service = rules.service()?;
    follow(&service);
    let archive = &*service.surroundings.archive;
    loop {
        let changes = rules.lock().told.changes;
        let agents = Agents::of(archive, host.instance, host.provider).await;
        let mut state = rules.lock();
        if state.told.changes != changes {
            continue;
        }
        let said = Said {
            account: host.instance,
            about: agents.about(),
        };
        state.told.said.insert(host.id.clone(), said);
        return agents.command();
    }
}

/// Tells of every change from now on, until the service is gone.
fn follow(service: &Arc<ChatService>) {
    if service
        .sub_sessions
        .is_following_agents
        .swap(true, Ordering::SeqCst)
    {
        return;
    }
    let Some(mut changes) = service.surroundings.archive.agent_changes() else {
        return;
    };
    let service = Arc::downgrade(service);
    tokio::spawn(async move {
        while let Some(accounts) = next(&mut changes).await {
            let Some(service) = service.upgrade() else {
                return;
            };
            tell(&service, accounts.as_ref()).await;
        }
    });
}

/// The accounts whose agents changed, once they settled; none inside where some may have been
/// missed, and nothing once no change comes any more.
async fn next(changes: &mut Receiver<InstanceId>) -> Option<Option<HashSet<InstanceId>>> {
    let mut accounts = match changes.recv().await {
        Ok(account) => Some(HashSet::from([account])),
        Err(RecvError::Lagged(_)) => None,
        Err(RecvError::Closed) => return None,
    };
    tokio::time::sleep(SETTLE).await;
    loop {
        match changes.try_recv() {
            Ok(account) => {
                if let Some(accounts) = &mut accounts {
                    accounts.insert(account);
                }
            }
            Err(TryRecvError::Lagged(_)) => accounts = None,
            Err(TryRecvError::Empty | TryRecvError::Closed) => return Some(accounts),
        }
    }
}

/// Tells each plugin of `accounts` what it was not told yet; of every account for none.
async fn tell(service: &ChatService, accounts: Option<&HashSet<InstanceId>>) {
    let rules = &service.sub_sessions;
    let hosts: Vec<(String, InstanceId)> = {
        let mut state = rules.lock();
        state.told.changes += 1;
        let of = |said: &Said| accounts.is_none_or(|accounts| accounts.contains(&said.account));
        let said = state.told.said.iter().filter(|(_, said)| of(said));
        said.map(|(host, said)| (host.clone(), said.account))
            .collect()
    };
    let archive = &*service.surroundings.archive;
    let mut known: HashMap<InstanceId, Agents> = HashMap::new();
    for (host, account) in hosts {
        let agents = match known.get(&account) {
            Some(agents) => agents.clone(),
            None => {
                let agents = Agents::of(archive, account, Provider::Claude).await;
                known.insert(account, agents.clone());
                agents
            }
        };
        let is_news = {
            let mut state = rules.lock();
            let about = agents.about();
            match state.told.said.get_mut(&host) {
                Some(said) if said.about != about => {
                    said.about = about;
                    true
                }
                _ => false,
            }
        };
        let live = service
            .lives()
            .into_iter()
            .find(|live| live.host.id == host);
        if let Some(live) = live.filter(|_| is_news) {
            let command = agents.command().unwrap_or_else(no_choice);
            // One whose bridge is gone hears of it as the next one opens.
            let _ = live.runner.ask(Box::new(move |_| command)).await;
        }
    }
}
