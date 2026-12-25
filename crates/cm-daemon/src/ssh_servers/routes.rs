//! The way to a server as `cm_ssh` takes it: every jump server with its own sign-in and
//! trusted host key, nearest the computer first, then the server; and the SOCKS5 proxy in
//! front of the first one. Built only when the pool opens a connection, since keychain reads
//! are slow.

use std::sync::Arc;
use std::time::Duration;

use cm_model::ProxyId;
use cm_proto::ApiError;
use cm_store::{SshRouteRecord, SshServerRecord};
use secrecy::SecretString;

use super::SshServers;
use super::keychain::Secret;
use super::validate;

/// How long a proxy's credentials may take to come out of the keychain.
const PROXY_READ_LIMIT: Duration = Duration::from_secs(8);

/// Why there is no way to a server, for clients and for Claude.
#[derive(Debug)]
pub(crate) struct Refusal {
    pub(crate) api: ApiError,
    pub(crate) text: String,
}

impl Refusal {
    fn new(api: ApiError, text: impl Into<String>) -> Self {
        Self {
            api,
            text: text.into(),
        }
    }

    pub(crate) fn from_api(api: ApiError) -> Self {
        let text = api.message.clone();
        Self { api, text }
    }
}

/// The last hop: how to sign in there and which host key to expect.
pub(crate) struct Last {
    pub(crate) credentials: cm_ssh::Credentials,
    pub(crate) host_key: cm_ssh::HostKeyCheck,
}

impl SshServers {
    /// The route to `server` (which may be a draft), with `last` for the server itself and the
    /// stored sign-in for every jump server in front of it.
    pub(crate) async fn route_to(
        &self,
        server: &SshServerRecord,
        servers: &[SshServerRecord],
        last: Last,
    ) -> Result<cm_ssh::Route, Refusal> {
        let chain = validate::jumps(server, servers).map_err(Refusal::from_api)?;
        let mut hops = Vec::with_capacity(chain.len() + 1);
        for jump in chain.iter().rev() {
            let key = trusted_key(jump)?;
            let credentials = self.stored_credentials(jump).await?;
            hops.push(cm_ssh::Hop {
                host: jump.host.clone(),
                port: jump.port,
                user: jump.user.clone(),
                credentials,
                host_key: cm_ssh::HostKeyCheck::Expect(key),
            });
        }
        hops.push(cm_ssh::Hop {
            host: server.host.clone(),
            port: server.port,
            user: server.user.clone(),
            credentials: last.credentials,
            host_key: last.host_key,
        });
        let first = chain.last().copied().unwrap_or(server);
        let transport = match first.route {
            SshRouteRecord::Proxy(proxy) => self.proxy(proxy).await?,
            SshRouteRecord::Direct | SshRouteRecord::Jump(_) => cm_ssh::Transport::Direct,
        };
        Ok(cm_ssh::Route { transport, hops })
    }

    /// The route a saved server signs in with on its own: its stored secret and its trusted
    /// host key.
    pub(crate) async fn saved_route(
        &self,
        server: &SshServerRecord,
        servers: &[SshServerRecord],
    ) -> Result<cm_ssh::Route, Refusal> {
        let last = Last {
            host_key: cm_ssh::HostKeyCheck::Expect(trusted_key(server)?),
            credentials: self.stored_credentials(server).await?,
        };
        self.route_to(server, servers, last).await
    }

    pub(crate) async fn stored_credentials(
        &self,
        server: &SshServerRecord,
    ) -> Result<cm_ssh::Credentials, Refusal> {
        let secret = self.keychain.read(server.id).await.map_err(|detail| {
            Refusal::new(
                ApiError::new(
                    cm_proto::ErrorCode::KeychainFailed,
                    "the server's secret could not be read",
                )
                .with_param("name", &server.name),
                format!("{}: {detail}", server.name),
            )
        })?;
        credentials(secret).map_err(|detail| {
            Refusal::new(
                ApiError::new(
                    cm_proto::ErrorCode::SshKeyInvalid,
                    "the stored key cannot be used",
                )
                .with_param("detail", &detail),
                format!("{}: {detail}", server.name),
            )
        })
    }

    /// SOCKS5 to the proxy itself, or to the local inbound of its engine, which every
    /// connection opened through it keeps running.
    async fn proxy(&self, id: ProxyId) -> Result<cm_ssh::Transport, Refusal> {
        let missing = || Refusal::from_api(ApiError::not_found("proxy", id));
        let unreadable = || {
            Refusal::new(
                ApiError::new(
                    cm_proto::ErrorCode::KeychainFailed,
                    "the proxy's credentials could not be read",
                ),
                "the credentials of the proxy could not be read from the keychain",
            )
        };
        let loading = crate::proxy_upstream::load(&self.store, self.keychain.store(), id);
        let (proxy, upstream) = match tokio::time::timeout(PROXY_READ_LIMIT, loading).await {
            Ok(Ok(loaded)) => loaded,
            Ok(Err(error)) if error.code == cm_proto::ErrorCode::NotFound => return Err(missing()),
            // With a reason it says what to do; without one the keychain did not answer.
            Ok(Err(error))
                if error.code == cm_proto::ErrorCode::KeychainFailed
                    && error.param("reason").is_none() =>
            {
                return Err(unreadable());
            }
            Ok(Err(error)) => return Err(Refusal::from_api(error)),
            Err(_) => return Err(unreadable()),
        };
        // Servers only ever go through proxies the user can see.
        if crate::hidden_proxy::is_row(&proxy) {
            return Err(missing());
        }
        let endpoint = match self.proxy_cores.get() {
            Some(cores) => cores.proxy_endpoint(id, upstream).await,
            None => {
                crate::proxy_core::ProxyCores::unavailable()
                    .proxy_endpoint(id, upstream)
                    .await
            }
        }
        .map_err(|error| {
            let text = format!(
                "the proxy {} could not be used: {}",
                proxy.name, error.message
            );
            Refusal::new(error.with_param("proxy", proxy.name.as_str()), text)
        })?;
        let credentials = endpoint.config.auth.as_ref().map(|auth| {
            (
                auth.username.clone(),
                SecretString::from(auth.password.as_str()),
            )
        });
        Ok(cm_ssh::Transport::Socks5 {
            host: endpoint.config.host.clone(),
            port: endpoint.config.port,
            credentials,
            hold: endpoint
                .lease
                .map(|lease| Arc::new(lease) as Arc<dyn std::any::Any + Send + Sync>),
        })
    }
}

/// The key the user trusted for `server`; nothing signs in without one.
pub(crate) fn trusted_key(server: &SshServerRecord) -> Result<cm_ssh::HostKey, Refusal> {
    server
        .host_key
        .as_deref()
        .and_then(|line| cm_ssh::HostKey::parse_openssh(line).ok())
        .ok_or_else(|| {
            Refusal::new(
                ApiError::new(
                    cm_proto::ErrorCode::SshHostKeyUnknown,
                    "the server has no trusted host key",
                )
                .with_param("name", &server.name)
                .with_param("host", &server.host),
                format!(
                    "{}'s host key is not trusted yet; ask the user to test {} in Claude Manager and trust its key",
                    server.name, server.name
                ),
            )
        })
}

/// How a stored secret signs in.
pub(crate) fn credentials(secret: Secret) -> Result<cm_ssh::Credentials, String> {
    match secret {
        Secret::Password(password) => Ok(cm_ssh::Credentials::Password(password)),
        Secret::PrivateKey(text) => cm_ssh::decode_private_key(&text, None)
            .map(|key| cm_ssh::Credentials::Key(Arc::new(key)))
            .map_err(|_| "its stored private key cannot be used".to_owned()),
    }
}
