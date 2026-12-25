//! The daemon's side of [`crate::chat::engines::Engines`].

use std::sync::{Arc, OnceLock, Weak};

use async_trait::async_trait;
use cm_model::{ClaudeEngineSetting, InstanceId};
use cm_proto::chat::ClaudeEngine;
use cm_proto::{ApiError, InstanceState};

use super::choice::refusal;
use crate::chat::engines::Engines;
use crate::daemon::Daemon;
use crate::store_handle::StoreHandle;

pub(crate) struct DaemonEngines {
    store: StoreHandle,
    daemon: OnceLock<Weak<Daemon>>,
}

impl DaemonEngines {
    pub(crate) fn new(store: StoreHandle) -> Arc<Self> {
        Arc::new(Self {
            store,
            daemon: OnceLock::new(),
        })
    }

    pub(crate) fn bind(&self, daemon: Weak<Daemon>) {
        let _ = self.daemon.set(daemon);
    }
}

#[async_trait]
impl Engines for DaemonEngines {
    async fn recall(&self, instance: InstanceId, session: &str) -> Option<ClaudeEngine> {
        let session = session.to_owned();
        let kept = self
            .store
            .call(move |store| store.conversation_engine(instance, &session))
            .await;
        match kept {
            Ok(kept) => kept.as_deref().and_then(ClaudeEngine::from_word),
            Err(error) => {
                tracing::warn!(code = %error.code, "a conversation's engine could not be read");
                None
            }
        }
    }

    fn remember(&self, instance: InstanceId, session: &str, engine: Option<ClaudeEngine>) {
        let (store, session) = (self.store.clone(), session.to_owned());
        tokio::spawn(async move {
            let engine = engine.map(ClaudeEngine::as_str);
            let saved = store
                .call(move |store| store.save_conversation_engine(instance, &session, engine))
                .await;
            if let Err(error) = saved {
                tracing::warn!(code = %error.code, "a conversation's engine could not be kept");
            }
        });
    }

    async fn last(&self, instance: InstanceId, session: &str) -> Option<ClaudeEngine> {
        let wanted = session.to_owned();
        let kept = self
            .store
            .call(move |store| {
                let last = store.last_conversation_engine(instance, &wanted)?;
                Ok((last, store.instance(instance)?.map(|found| found.engine)))
            })
            .await;
        match kept {
            Ok((Some(last), _)) => ClaudeEngine::from_word(&last),
            // From before this was kept: Claude Code's own was all there was. An account set to
            // one engine says which by itself.
            Ok((None, Some(ClaudeEngineSetting::Auto))) => Some(ClaudeEngine::Cli),
            Ok((None, _)) => None,
            Err(error) => {
                tracing::warn!(code = %error.code, "what a conversation last ran with could not be read");
                Some(ClaudeEngine::Cli)
            }
        }
    }

    fn ran(&self, instance: InstanceId, session: &str, engine: ClaudeEngine) {
        let (store, session) = (self.store.clone(), session.to_owned());
        tokio::spawn(async move {
            let saved = store
                .call(move |store| {
                    store.save_last_conversation_engine(instance, &session, engine.as_str())
                })
                .await;
            if let Err(error) = saved {
                tracing::warn!(code = %error.code, "what a conversation ran with could not be kept");
            }
        });
    }

    async fn check(
        &self,
        instance: InstanceId,
        engine: Option<ClaudeEngine>,
    ) -> Result<(), ApiError> {
        let daemon = self
            .daemon
            .get()
            .and_then(Weak::upgrade)
            .ok_or_else(|| ApiError::internal("the daemon is stopping"))?;
        let (record, handle) = crate::resolve::handle(&daemon, &instance.to_string()).await?;
        let is_running =
            handle.with_status(|status| matches!(status.state, InstanceState::Running));
        let seen = match handle.account() {
            Some(account) if is_running => account.read_engines().await.ok(),
            _ => handle.with_status(|status| status.engines.as_deref().cloned()),
        };
        let Some(seen) = seen else {
            return Ok(());
        };
        let engine = seen.resolve(engine, record.engine);
        match refusal(&seen, engine, &record.command()) {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}
