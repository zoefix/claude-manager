//! The proxy an account's gateway forwards through. A start
//! loads it; a change applies at once (connections through the old one are cut and DNS starts
//! over); and when the account no longer has a usable proxy, the gateway has no upstream at
//! all: nothing leaves it, and the account's status says why.
//!
//! A proxy that runs in the proxy engine is reached through its core's local inbound; the
//! account holds a lease on that core while it uses it and follows the core when it starts
//! again on another port.

use std::sync::Arc;

use cm_instance::{ProxyConfig, ProxyKind};
use cm_model::{Instance, Proxy};
use cm_proto::ApiError;

use super::{RealAccount, RuntimeUpdate};
use crate::errors::{Chain, proxy_not_set};
use crate::proxy_core::{CoreLease, Endpoint};

/// Serializes loading and applying proxy settings, so a change saved while a start loads the
/// proxy is applied right after rather than lost.
pub(super) struct Upstream {
    state: Arc<tokio::sync::Mutex<State>>,
}

enum State {
    /// The account has not started since the daemon did; its next start loads the proxy.
    Unset,
    Proxy(Applied),
    /// The account lost its proxy, or its settings could not be read, after it started.
    Missing,
}

/// What the gateway uses now.
struct Applied {
    config: ProxyConfig,
    kind: ProxyKind,
    /// Bumped by every switch, so a follower of an older core never touches the gateway.
    generation: u64,
    lease: Option<CoreLease>,
    follower: Option<tokio::task::AbortHandle>,
}

impl Drop for Applied {
    fn drop(&mut self) {
        if let Some(follower) = &self.follower {
            follower.abort();
        }
    }
}

impl Upstream {
    pub(super) fn new() -> Self {
        Self {
            state: Arc::new(tokio::sync::Mutex::new(State::Unset)),
        }
    }
}

impl RealAccount {
    /// For a start: loads the account's proxy into the runtime, starting its engine when it
    /// needs one, and says how to judge failures through it. Fails with `proxy_not_set`
    /// before anything else when the account has none.
    pub(super) async fn load_proxy(
        &self,
        instance: &Instance,
    ) -> Result<(Proxy, ProxyKind), ApiError> {
        let mut state = self.upstream.state.lock().await;
        let proxy_id = instance
            .proxy_id
            .ok_or_else(|| proxy_not_set(&self.command()))?;
        let (proxy, endpoint) = self.endpoint(proxy_id).await?;
        let kind = endpoint.kind();
        self.apply(&mut state, endpoint).await;
        Ok((proxy, kind))
    }

    /// The account's proxy, or its settings, changed. An account that started since the daemon
    /// did switches at once; one that has not loads the proxy when it starts.
    pub(crate) async fn proxy_changed(&self, instance: &Instance) {
        let mut state = self.upstream.state.lock().await;
        if matches!(*state, State::Unset) {
            return;
        }
        let loaded = match instance.proxy_id {
            Some(proxy_id) => self.endpoint(proxy_id).await.map(|(_, endpoint)| endpoint),
            None => Err(proxy_not_set(&self.command())),
        };
        match loaded {
            Ok(endpoint) => self.apply(&mut state, endpoint).await,
            Err(error) => self.lose(&mut state, error),
        }
    }

    async fn endpoint(&self, id: cm_model::ProxyId) -> Result<(Proxy, Endpoint), ApiError> {
        let (proxy, upstream) =
            crate::proxy_upstream::load(&self.services.store, &self.services.secrets, id).await?;
        let endpoint = self
            .services
            .proxy_cores
            .proxy_endpoint(id, upstream)
            .await
            .map_err(|error| error.with_param("proxy", proxy.name.as_str()))?;
        Ok((proxy, endpoint))
    }

    /// Switches the runtime to `endpoint` unless it uses it already. A new core always
    /// switches, even to an equal-looking endpoint.
    async fn apply(&self, state: &mut State, endpoint: Endpoint) {
        let core = endpoint.lease.as_ref().map(CoreLease::core_id);
        if let State::Proxy(current) = &*state
            && current.config == endpoint.config
            && current.lease.as_ref().map(CoreLease::core_id) == core
        {
            return;
        }
        let was_missing = matches!(state, State::Missing);
        let generation = match &*state {
            State::Proxy(current) => current.generation + 1,
            State::Unset | State::Missing => 0,
        };
        let kind = endpoint.kind();
        if let Err(error) = self
            .runtime
            .set_upstream(endpoint.config.clone(), kind)
            .await
        {
            tracing::warn!(instance = %self.id, error = %Chain(&error), "could not switch proxies");
        }
        let follower = endpoint
            .lease
            .as_ref()
            .map(|lease| self.follow(lease, endpoint.config.clone(), generation));
        *state = State::Proxy(Applied {
            config: endpoint.config,
            kind,
            generation,
            lease: endpoint.lease,
            follower,
        });
        tracing::info!(instance = %self.id, ?kind, "the account's network uses its proxy");
        if was_missing {
            (self.report)(RuntimeUpdate::ProxyRestored);
        }
    }

    /// Moves the gateway to the core's new inbound whenever it starts again elsewhere.
    fn follow(
        &self,
        lease: &CoreLease,
        mut current: ProxyConfig,
        generation: u64,
    ) -> tokio::task::AbortHandle {
        let mut watch = lease.watch();
        let state = Arc::clone(&self.upstream.state);
        let net = Arc::downgrade(&self.net());
        let id = self.id;
        let task = tokio::spawn(async move {
            while let Some(config) = watch.moved(&current).await {
                let mut state = state.lock().await;
                let State::Proxy(applied) = &mut *state else {
                    return;
                };
                if applied.generation != generation {
                    return;
                }
                let Some(net) = net.upgrade() else {
                    return;
                };
                net.set_upstream(config.clone(), applied.kind);
                applied.config = config.clone();
                current = config;
                tracing::info!(instance = %id, "the account's proxy engine started again; the network follows it");
            }
        });
        task.abort_handle()
    }

    /// Fails closed: no proxy means no upstream at all, not the previous one.
    fn lose(&self, state: &mut State, error: ApiError) {
        tracing::warn!(instance = %self.id, code = %error.code, "the account has no usable proxy; its network is cut off");
        self.runtime.clear_proxy();
        *state = State::Missing;
        (self.report)(RuntimeUpdate::ProxyLost(error));
    }
}
