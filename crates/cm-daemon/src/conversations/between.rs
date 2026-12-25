//! What waits to go into a conversation, and how it stands with its sub-sessions
//! (`chat::sub_sessions`), goes with it once it is deleted.

use std::collections::HashSet;

use cm_model::InstanceId;

use crate::daemon::Daemon;

/// `sessions` are gone from account `id` for good. What is kept of a conversation is kept by its
/// session alone, so that of one another account has a copy of stays: it may be the copy's.
pub(crate) async fn forget(daemon: &Daemon, id: InstanceId, sessions: HashSet<String>) {
    let copied = daemon
        .store
        .call(move |store| {
            let mut linked = HashSet::new();
            for other in store.list_instances()? {
                if other.id != id {
                    for link in store.conversation_links(other.id)? {
                        linked.extend([link.session, link.parent]);
                    }
                }
            }
            Ok(linked)
        })
        .await;
    match copied {
        Ok(copied) => {
            let gone = sessions.difference(&copied).cloned().collect();
            daemon.chat.sub_sessions.deleted(&gone);
        }
        Err(error) => {
            tracing::warn!(instance = %id, code = %error.code, "what waited for deleted conversations stays");
        }
    }
}
