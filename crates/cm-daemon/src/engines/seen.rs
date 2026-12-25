//! What was last read of each account's sign-ins, kept for while its Linux is stopped, over the
//! daemon's restarts too.

use std::collections::HashMap;
use std::sync::Arc;

use cm_model::InstanceId;
use cm_proto::{ClaudeEngines, Event};
use tokio::sync::broadcast::error::RecvError;

use crate::daemon::Daemon;
use crate::store_handle::StoreHandle;

pub(crate) async fn load(store: &StoreHandle) -> HashMap<InstanceId, ClaudeEngines> {
    match store.call(|store| store.engine_sign_ins()).await {
        Ok(saved) => saved
            .into_iter()
            .filter_map(|(id, seen)| Some((id, serde_json::from_str(&seen).ok()?)))
            .collect(),
        Err(error) => {
            tracing::warn!(code = %error.code, "the accounts' last sign-ins could not be read");
            HashMap::new()
        }
    }
}

/// Keeps every account's sign-ins as they change.
pub(crate) fn follow(daemon: &Arc<Daemon>) {
    let mut events = daemon.events.subscribe();
    let daemon = Arc::downgrade(daemon);
    tokio::spawn(async move {
        let mut kept: HashMap<InstanceId, ClaudeEngines> = HashMap::new();
        loop {
            let changed = match events.recv().await {
                Ok(Event::InstanceStatus(changed)) => *changed,
                Ok(Event::InstanceRemoved(removed)) => {
                    kept.remove(&removed.id);
                    continue;
                }
                Ok(_) | Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => return,
            };
            let Some(engines) = changed.status.engines else {
                // Its Claude went, maybe with its records: what is read once it is back is new.
                kept.remove(&changed.instance);
                continue;
            };
            if kept.get(&changed.instance) == Some(&*engines) {
                continue;
            }
            let Some(daemon) = daemon.upgrade() else {
                return;
            };
            let Ok(seen) = serde_json::to_string(&*engines) else {
                continue;
            };
            let instance = changed.instance;
            let saved = daemon
                .store
                .call(move |store| store.save_engine_sign_ins(instance, &seen))
                .await;
            match saved {
                Ok(()) => {
                    kept.insert(instance, *engines);
                }
                Err(error) => {
                    tracing::warn!(%instance, code = %error.code, "an account's sign-ins could not be kept");
                }
            }
        }
    });
}
