//! The mode the person's newest conversation tab of each account started in, read back once
//! after the daemon starts from what it kept of its own conversations (`conversation.json`,
//! `persist.rs`), so that a phone's new conversation with the same provider still defaults to it
//! (`account.options`). Only a new conversation a tab of this computer started counts: not one a
//! phone started, nor one taken up, forked or opened from another. A tab that started one since
//! keeps its word; nothing kept leaves the mode unknown, as before.

use std::collections::HashMap;
use std::path::PathBuf;

use cm_model::Provider;
use cm_proto::chat::{InstanceId, PermissionModeId};
use jiff::Timestamp;

use super::persist::{self, SavedConversation};
use super::phone_hosts::is_from_phone;
use super::runner::config::LaunchStart;
use super::service::ChatService;

/// A host's conversation, where it is kept and when the host was made.
struct KeptTab {
    instance: InstanceId,
    created_at: Timestamp,
    folder: PathBuf,
}

impl ChatService {
    /// Reads nothing but the hosts' own files, and removes no host: it runs as the daemon
    /// starts, before its accounts are known.
    pub(crate) async fn recall_desktop_modes(&self) {
        let mut kept: HashMap<Provider, Vec<KeptTab>> = HashMap::new();
        for host in self.surroundings.hosts.every().await {
            let record = &host.lock().record;
            // A 駕駛員's conversation (full access, owner decision of 2026-11-30) is no tab's.
            if is_from_phone(record) || crate::chat_host::team_owned::is_teams(record) {
                continue;
            }
            kept.entry(host.provider).or_default().push(KeptTab {
                instance: InstanceId::from(host.instance.as_uuid()),
                created_at: host.created_at,
                folder: host.folder.clone(),
            });
        }
        for (provider, kept) in kept {
            let Ok(newest) = tokio::task::spawn_blocking(move || newest_modes(kept)).await else {
                return;
            };
            for (instance, mode) in newest {
                self.known.recalled(instance, provider, mode);
            }
        }
    }
}

/// Of each account, the mode of the newest host's conversation a tab started new. Blocking.
fn newest_modes(kept: Vec<KeptTab>) -> HashMap<InstanceId, Option<PermissionModeId>> {
    let mut newest: HashMap<InstanceId, (Timestamp, Option<PermissionModeId>)> = HashMap::new();
    for tab in kept {
        let Some(saved) = persist::load(&tab.folder).filter(is_new_of_its_own) else {
            continue;
        };
        let is_newer = newest
            .get(&tab.instance)
            .is_none_or(|(at, _)| *at < tab.created_at);
        if is_newer {
            newest.insert(tab.instance, (tab.created_at, saved.launch.mode));
        }
    }
    newest
        .into_iter()
        .map(|(instance, (_, mode))| (instance, mode))
        .collect()
}

/// Started new: not taken up, forked, nor opened from another conversation.
fn is_new_of_its_own(saved: &SavedConversation) -> bool {
    matches!(saved.start, LaunchStart::New { .. })
        && saved.parent.is_none()
        && !saved.is_sub_session
}

#[cfg(test)]
#[path = "known_recall_tests.rs"]
mod tests;
