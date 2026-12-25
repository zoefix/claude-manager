//! What each account's Claude Code offers to choose from (`docs/engines.md`〈模型與思考強度〉): its
//! models, the efforts each takes and whether it has fast mode, as Claude Code itself says. One
//! list for each place the account keeps a sign-in in, kept over the daemon's restarts. Whatever
//! offers or names a model takes it from here: conversations, the members' cards, the phones.

mod follow;
mod list;
mod own_runs;
mod read;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cm_instance::EnginePlace;
use cm_model::{InstanceId, Provider};
use cm_proto::{ApiError, ClaudeEngine, ClaudeModels, ClaudeModelsQuery, Event, provider};
use jiff::Timestamp;
use tokio::sync::watch;

use self::follow::Readers;
pub(crate) use self::follow::{follow, runs};
use self::list::{Kept, Reading};
pub(crate) use self::own_runs::OwnRuns;
use crate::daemon::Daemon;
use crate::errors::Chain;
use crate::store_handle::StoreHandle;

type Key = (InstanceId, EnginePlace);

/// The lists the daemon has, and who reads them.
#[derive(Debug, Default)]
pub(crate) struct ClaudeLists {
    kept: Mutex<HashMap<Key, Kept>>,
    /// Goes up with every list that changed, for the conversations that run.
    changes: watch::Sender<u64>,
    readers: Readers,
    pub(crate) own_runs: OwnRuns,
}

/// What a reading said that was not known.
#[derive(Debug, Clone, Copy)]
struct Changed {
    offer: bool,
    default: bool,
}

/// How the store names a place: by the engine that works there and nowhere else.
fn place_word(place: EnginePlace) -> &'static str {
    match place {
        EnginePlace::Own => ClaudeEngine::Cli.as_str(),
        EnginePlace::Second => ClaudeEngine::Desktop.as_str(),
    }
}

fn place_named(word: &str) -> Option<EnginePlace> {
    [EnginePlace::Own, EnginePlace::Second]
        .into_iter()
        .find(|place| place_word(*place) == word)
}

impl ClaudeLists {
    fn kept(&self) -> MutexGuard<'_, HashMap<Key, Kept>> {
        // Plain values; whole after any panic.
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes up what an earlier daemon kept.
    pub(crate) async fn load(&self, store: &StoreHandle) {
        let saved = match store.call(|store| store.claude_models()).await {
            Ok(saved) => saved,
            Err(error) => {
                tracing::warn!(code = %error.code, "what the accounts' Claude Code offers could not be read back");
                return;
            }
        };
        let mut kept = self.kept();
        for (instance, place, seen) in saved {
            if let (Some(place), Ok(seen)) = (place_named(&place), serde_json::from_str(&seen)) {
                kept.insert((instance, place), seen);
            }
        }
    }

    /// Goes up whenever a list changed.
    pub(crate) fn changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    fn view(&self, instance: InstanceId, engine: ClaudeEngine, place: EnginePlace) -> ClaudeModels {
        let kept = self.kept();
        let kept = kept.get(&(instance, place));
        ClaudeModels {
            instance,
            engine,
            models: list::offered(kept),
            default_model: kept.and_then(|kept| kept.default_model.clone()),
            read_at: kept.map(|kept| kept.read_at),
        }
    }

    /// Takes over what Claude Code `version` of the account just said: what to save of it, and
    /// what it changed.
    fn heard(&self, key: Key, reading: Reading, version: Option<String>) -> (Kept, Changed) {
        let mut all = self.kept();
        let before = all.get(&key);
        let now = Kept::after(before, reading, version, Timestamp::now());
        let changed = Changed {
            offer: list::offered(before) != list::offered(Some(&now)),
            default: before.is_none_or(|before| before.default_model != now.default_model),
        };
        all.insert(key, now.clone());
        (now, changed)
    }

    fn forget(&self, instance: InstanceId) {
        self.kept().retain(|(id, _), _| *id != instance);
        self.readers.forget(instance);
    }

    /// For [`crate::testing::age_claude_models`].
    #[cfg(all(feature = "fake", unix))]
    pub(crate) fn age(&self, instance: InstanceId) {
        for ((id, _), kept) in self.kept().iter_mut() {
            if *id == instance {
                kept.read_at = Timestamp::UNIX_EPOCH;
            }
        }
        self.readers.forget_tries(instance);
    }
}

/// Where a conversation of the account that takes `engine` works, and the engine that is: the
/// account's own choice for `None`.
fn standing(
    daemon: &Daemon,
    instance: InstanceId,
    engine: Option<ClaudeEngine>,
) -> (ClaudeEngine, EnginePlace) {
    match daemon.instances.get(instance) {
        Some(handle) => {
            let standing = handle.engine_standing(engine);
            let place = if standing.is_second {
                EnginePlace::Second
            } else {
                EnginePlace::Own
            };
            (standing.engine, place)
        }
        None => (engine.unwrap_or(ClaudeEngine::Cli), EnginePlace::Own),
    }
}

/// What `instance` offers a conversation that takes `engine`, the account's own choice for
/// `None`.
pub(crate) fn of(
    daemon: &Daemon,
    instance: InstanceId,
    engine: Option<ClaudeEngine>,
) -> ClaudeModels {
    let (engine, place) = standing(daemon, instance, engine);
    daemon.claude_models.view(instance, engine, place)
}

/// `claude.models`: at once, and read again behind the answer when that is old.
pub(crate) async fn get(
    daemon: &Arc<Daemon>,
    query: ClaudeModelsQuery,
) -> Result<ClaudeModels, ApiError> {
    let instance = crate::resolve::instance(daemon, &query.instance).await?;
    provider::require(&instance, Provider::Claude)?;
    follow::looked_at(daemon, instance.id);
    Ok(of(daemon, instance.id, query.engine))
}

/// Keeps what a reading said, and tells everyone what changed.
async fn keep(daemon: &Daemon, key: Key, reading: Reading, version: Option<String>) {
    let (instance, place) = key;
    let lists = &daemon.claude_models;
    let models = reading.len();
    let (kept, changed) = lists.heard(key, reading, version);
    tracing::info!(%instance, engine = place_word(place), models, ?changed, version = kept.version, "read what an account's Claude Code offers");
    let seen = match serde_json::to_string(&kept) {
        Ok(seen) => seen,
        Err(error) => {
            tracing::warn!(%instance, error = %Chain(&error), "what an account offers could not be written");
            return;
        }
    };
    let saved = daemon
        .store
        .call(move |store| store.save_claude_models(instance, place_word(place), &seen))
        .await;
    if let Err(error) = saved {
        tracing::warn!(%instance, code = %error.code, "what an account offers could not be kept");
    }
    if changed.default && place == EnginePlace::Own {
        let account = cm_proto::chat::InstanceId::from(instance.as_uuid());
        daemon.chat.known.default_changed(account);
    }
    if !changed.offer && !changed.default {
        return;
    }
    lists.changes.send_modify(|changes| *changes += 1);
    for engine in ClaudeEngine::ALL {
        if standing(daemon, instance, Some(engine)).1 == place {
            let now = lists.view(instance, engine, place);
            daemon
                .events
                .publish(Event::ClaudeModelsChanged(Box::new(now)));
        }
    }
}
