//! A hidden proxy's address and credentials, or its Xray node: the proxy of a company-managed
//! account (set by the company, or copied from the user's own when monitoring began), or one
//! that came hidden with an account copy. They live only in the secret store, as
//! `hidden-proxy:<id>`: never in the database, a log, a view, a backup or a report. Its row
//! keeps a placeholder address, a neutral name and the SOCKS5 protocol.

use std::fmt;
use std::num::NonZeroU16;
use std::sync::Arc;

use cm_model::{Host, Proxy, ProxyCredentials, ProxyId, ProxyName, ProxyProtocol};
use cm_platform::SecretStore;
use cm_proto::{ApiError, ErrorCode};
use cm_proxy_link::{CoreSpec, LinkSecret, ParsedLink};
use jiff::Timestamp;
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use zeroize::{Zeroize, Zeroizing};

pub(crate) use self::node::Node;
use crate::errors::api;
use crate::proxy_upstream::{CoreUpstream, Upstream, not_stored};

mod node;

#[cfg(test)]
mod core_tests;

/// The largest blob kept: one Windows credential holds it.
const MAX_STORED: usize = 2048;
/// The blob's form for an Xray node; SOCKS5 proxies keep the original, unversioned form.
const CORE_VERSION: u32 = 2;

/// Where a hidden proxy really is.
#[derive(Clone)]
pub(crate) struct HiddenProxy {
    /// The server: for an Xray node, its own, kept only to tell where it is.
    pub(crate) host: Host,
    pub(crate) port: NonZeroU16,
    pub(crate) credentials: Option<ProxyCredentials>,
    /// The Xray node; SOCKS5 credentials are then none.
    pub(crate) core: Option<CoreSpec>,
}

impl fmt::Debug for HiddenProxy {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("HiddenProxy { .. }")
    }
}

/// The blob: `{host, port, username?, password?}` for SOCKS5, as older versions wrote it, or
/// `{version: 2, host, port, core: {…}}` for a node, which older versions refuse to read.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored<'a> {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    version: Option<u32>,
    host: String,
    port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    password: Option<String>,
    #[serde(default, borrow, skip_serializing_if = "Option::is_none")]
    core: Option<&'a RawValue>,
}

impl Drop for Stored<'_> {
    fn drop(&mut self) {
        self.host.zeroize();
        self.password.zeroize();
    }
}

impl HiddenProxy {
    /// Checks what came from an archive or the server; the error never repeats a value.
    pub(crate) fn new(
        host: &str,
        port: u16,
        credentials: Option<ProxyCredentials>,
    ) -> Result<Self, ApiError> {
        let host = Host::parse(host).map_err(|_| {
            ApiError::new(ErrorCode::InvalidHost, "the hidden proxy's host is invalid")
        })?;
        let port = NonZeroU16::new(port)
            .ok_or_else(|| ApiError::new(ErrorCode::InvalidPort, "the hidden proxy's port is 0"))?;
        if let Some(credentials) = &credentials {
            credentials.validate().map_err(|_| {
                ApiError::invalid_request("the hidden proxy's credentials are invalid")
            })?;
        }
        Ok(Self {
            host,
            port,
            credentials,
            core: None,
        })
    }

    /// An Xray node, at the server it names itself. A SOCKS5 server is one only behind a front
    /// node. Refused when it is too large to be read back: a copy of a proxy that goes through
    /// others holds them all.
    pub(crate) fn with_core(core: CoreSpec) -> Result<Self, ApiError> {
        let fits = core.fits_storage();
        let summary = core.summary();
        let proxy = Self {
            host: summary.host.clone(),
            port: summary.port,
            credentials: None,
            core: Some(core),
        };
        if !fits || proxy.encode().len() > MAX_STORED {
            return Err(ApiError::invalid_request(
                "the hidden proxy's settings are too large",
            ));
        }
        Ok(proxy)
    }

    /// What a share link from the company describes.
    pub(crate) fn from_link(link: ParsedLink) -> Result<Self, ApiError> {
        match link.secret {
            LinkSecret::Socks(credentials) => {
                Self::new(&link.host.to_string(), link.port.get(), credentials)
            }
            LinkSecret::Core(core) => Self::with_core(core),
        }
    }

    /// A proxy of the user's, as what a company-managed account keeps of it for itself.
    pub(crate) fn from_upstream(upstream: Upstream) -> Result<Self, ApiError> {
        match upstream {
            Upstream::Socks(config) => {
                let credentials = config.auth.as_ref().map(|auth| ProxyCredentials {
                    username: auth.username.clone(),
                    password: SecretString::from(auth.password.to_string()),
                });
                Self::new(&config.host, config.port, credentials)
            }
            Upstream::Core(core) => Self::with_core(core.spec),
        }
    }

    /// SOCKS5, or the protocol of the node; the row never says.
    pub(crate) fn protocol(&self) -> ProxyProtocol {
        self.core
            .as_ref()
            .map_or(ProxyProtocol::Socks5, |core| core.summary().protocol)
    }

    /// What the proxy connects through. `label` names it in errors and must be neutral.
    pub(crate) fn upstream(&self, label: &str) -> Upstream {
        match &self.core {
            Some(spec) => {
                Upstream::Core(CoreUpstream::alone(spec.clone(), label.to_owned(), label))
            }
            None => Upstream::Socks(crate::proxy_check::draft_config(
                &self.host,
                self.port,
                self.credentials.as_ref(),
            )),
        }
    }

    fn encode(&self) -> Zeroizing<Vec<u8>> {
        // Sized up front so the buffer never moves and leaves copies behind.
        let capacity = 128
            + self.core.as_ref().map_or(0, |core| core.as_json().len())
            + self.credentials.as_ref().map_or(0, |credentials| {
                2 * (credentials.username.len() + credentials.password.expose_secret().len())
            });
        let mut bytes = Zeroizing::new(Vec::with_capacity(capacity));
        let core = self
            .core
            .as_ref()
            .and_then(|core| serde_json::from_str::<&RawValue>(core.as_json()).ok());
        let stored = Stored {
            version: core.is_some().then_some(CORE_VERSION),
            host: self.host.to_string(),
            port: self.port.get(),
            username: self
                .credentials
                .as_ref()
                .map(|credentials| credentials.username.clone()),
            password: self
                .credentials
                .as_ref()
                .map(|credentials| credentials.password.expose_secret().to_owned()),
            core,
        };
        serde_json::to_writer(&mut *bytes, &stored).expect("strings and numbers serialize");
        bytes
    }

    fn decode(bytes: &[u8]) -> Result<Self, ApiError> {
        let unreadable =
            || ApiError::new(ErrorCode::KeychainFailed, "a hidden proxy is unreadable");
        let stored: Stored = serde_json::from_slice(bytes).map_err(|_| unreadable())?;
        let credentials = match (&stored.username, &stored.password) {
            (Some(username), Some(password)) => Some(ProxyCredentials {
                username: username.clone(),
                password: SecretString::from(password.clone()),
            }),
            (None, None) => None,
            _ => return Err(unreadable()),
        };
        match (stored.version, stored.core, credentials) {
            (None, None, credentials) => {
                Self::new(&stored.host, stored.port, credentials).map_err(|_| unreadable())
            }
            (Some(CORE_VERSION), Some(core), None) => {
                let core = CoreSpec::from_json(core.get()).map_err(|_| unreadable())?;
                Self::with_core(core).map_err(|_| unreadable())
            }
            _ => Err(unreadable()),
        }
    }
}

/// [`Node::exit_token`] for a SOCKS5 proxy dialed directly.
pub(crate) fn exit_token(config: &cm_instance::ProxyConfig, ip: std::net::IpAddr) -> String {
    Node::socks(config).exit_token(ip)
}

/// The neutral name a hidden proxy's row gets: unique, and saying nothing about the proxy.
pub(crate) fn name(id: ProxyId) -> ProxyName {
    ProxyName::parse(&format!("managed-{}", id.as_uuid().simple()))
        .expect("a 40-character name of letters, digits and a hyphen is valid")
}

/// The row of a hidden proxy: the placeholder address and the neutral name.
pub(crate) fn row(id: ProxyId, has_credentials: bool, now: Timestamp) -> Proxy {
    let (host, port) = cm_store::hidden_proxy_address();
    Proxy {
        id,
        name: name(id),
        host,
        port,
        has_credentials,
        protocol: cm_model::ProxyProtocol::Socks5,
        detail: None,
        front_id: None,
        created_at: now,
        updated_at: now,
    }
}

/// Whether `proxy` is a hidden proxy's row, as [`row`] makes it.
pub(crate) fn is_row(proxy: &Proxy) -> bool {
    (proxy.host.clone(), proxy.port) == cm_store::hidden_proxy_address()
}

/// [`Node::scrub`] for a SOCKS5 proxy dialed directly.
pub(crate) fn scrub(error: ApiError, config: &cm_instance::ProxyConfig) -> ApiError {
    Node::socks(config).scrub(error)
}

/// Blocking: the secret store may wait on a prompt.
pub(crate) fn read(secrets: &dyn SecretStore, id: ProxyId) -> Result<HiddenProxy, ApiError> {
    let bytes = secrets
        .hidden_proxy(id)
        .map_err(api)?
        .ok_or_else(not_stored)?;
    HiddenProxy::decode(&bytes)
}

/// Blocking.
pub(crate) fn write(
    secrets: &dyn SecretStore,
    id: ProxyId,
    proxy: &HiddenProxy,
) -> Result<(), ApiError> {
    let bytes = proxy.encode();
    if bytes.len() > MAX_STORED {
        return Err(ApiError::invalid_request(
            "the hidden proxy's settings are too large",
        ));
    }
    secrets.set_hidden_proxy(id, &bytes).map_err(api)
}

pub(crate) async fn load(
    secrets: &Arc<dyn SecretStore>,
    id: ProxyId,
) -> Result<HiddenProxy, ApiError> {
    let secrets = Arc::clone(secrets);
    tokio::task::spawn_blocking(move || read(secrets.as_ref(), id))
        .await
        .map_err(api)?
}

pub(crate) async fn save(
    secrets: &Arc<dyn SecretStore>,
    id: ProxyId,
    proxy: HiddenProxy,
) -> Result<(), ApiError> {
    let secrets = Arc::clone(secrets);
    tokio::task::spawn_blocking(move || write(secrets.as_ref(), id, &proxy))
        .await
        .map_err(api)?
}

/// Removes a hidden proxy's secret, logging rather than failing: its row is already gone.
pub(crate) async fn forget(secrets: &Arc<dyn SecretStore>, id: ProxyId) {
    let secrets = Arc::clone(secrets);
    let removed = tokio::task::spawn_blocking(move || secrets.delete_hidden_proxy(id)).await;
    match removed {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            tracing::warn!(proxy = %id, code = %api(error).code, "could not remove a hidden proxy");
        }
        Err(_) => tracing::warn!(proxy = %id, "could not remove a hidden proxy"),
    }
}

#[cfg(test)]
mod tests {
    use cm_platform::MemoryStore;

    #[test]
    fn exit_tokens_follow_the_address_without_showing_it() {
        let config = |password: &str| cm_instance::ProxyConfig {
            host: "198.51.100.7".into(),
            port: 1080,
            auth: Some(cm_instance::ProxyAuth {
                username: "user".into(),
                password: Zeroizing::new(password.into()),
            }),
        };
        let ip: std::net::IpAddr = "198.51.100.7".parse().unwrap();
        let other: std::net::IpAddr = "198.51.100.8".parse().unwrap();
        let token = exit_token(&config("secret"), ip);
        assert!(token.starts_with("managed-") && token.len() == "managed-".len() + 16);
        let digest = &token["managed-".len()..];
        assert!(digest.chars().all(|digit| digit.is_ascii_hexdigit()));
        assert_eq!(token, exit_token(&config("secret"), ip));
        assert_ne!(token, exit_token(&config("secret"), other));
        assert_ne!(token, exit_token(&config("another"), ip));
    }

    use super::*;

    #[test]
    fn round_trips_through_the_secret_store_without_showing_itself() {
        let secrets = MemoryStore::new();
        let id = ProxyId::generate();
        let proxy = HiddenProxy::new(
            "hidden-proxy.example",
            41_234,
            Some(ProxyCredentials {
                username: "hidden-user".into(),
                password: "hidden-pass".into(),
            }),
        )
        .unwrap();
        write(&secrets, id, &proxy).unwrap();
        let read = read(&secrets, id).unwrap();
        assert_eq!(read.host.to_string(), "hidden-proxy.example");
        assert_eq!(read.port.get(), 41_234);
        assert_eq!(read.credentials.unwrap().username, "hidden-user");
        assert_eq!(format!("{proxy:?}"), "HiddenProxy { .. }");
        let row = row(id, true, Timestamp::UNIX_EPOCH);
        assert_eq!(row.host.to_string(), cm_store::HIDDEN_PROXY_HOST);
        assert!(row.name.as_str().starts_with("managed-"));
    }

    #[test]
    fn errors_lose_the_address_and_user_name() {
        let config = cm_instance::ProxyConfig {
            host: "203.0.113.9".into(),
            port: 41_236,
            auth: Some(cm_instance::ProxyAuth {
                username: "hidden-user".into(),
                password: Zeroizing::new("hidden-pass".into()),
            }),
        };
        let error = ApiError::new(
            ErrorCode::ProxyUnreachable,
            "could not reach 203.0.113.9:41236 as hidden-user",
        )
        .with_param("detail", "socks5h://hidden-user@203.0.113.9:41236 refused")
        .with_param("proxy", "managed-0123");
        let scrubbed = scrub(error, &config);
        let shown = format!("{scrubbed:?}");
        for secret in ["203.0.113.9", "41236", "hidden-user"] {
            assert!(!shown.contains(secret), "{shown}");
        }
        assert_eq!(scrubbed.param("proxy"), Some("managed-0123"));
    }

    #[test]
    fn refuses_bad_input_without_repeating_it() {
        let error = HiddenProxy::new("bad host!", 1080, None).unwrap_err();
        assert!(!error.message.contains("bad host") && error.params.is_empty());
        assert!(HiddenProxy::new("proxy.example", 0, None).is_err());
        let secrets = MemoryStore::new();
        let id = ProxyId::generate();
        secrets
            .set_hidden_proxy(id, br#"{"host":"proxy.example","port":"secret-port"}"#)
            .unwrap();
        let error = read(&secrets, id).unwrap_err();
        assert!(!error.message.contains("secret-port"));
        assert_eq!(error.param("reason"), None);
        let missing = read(&secrets, ProxyId::generate()).unwrap_err();
        assert_eq!(missing.param("reason"), Some("not_stored"));
        assert_eq!(missing.params.len(), 1, "it has no name to say");
    }
}
