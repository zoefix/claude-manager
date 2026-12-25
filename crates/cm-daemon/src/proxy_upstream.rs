//! What a proxy record connects through: SOCKS5 dialed by the network gateway itself, or a
//! node run by the bundled Xray-core, a SOCKS5 server behind a front node included. A proxy that
//! goes through other saved ones first is one node with all of them. Loads secrets from the
//! Keychain (or the hidden-proxy store) and never logs them.

use std::sync::Arc;

use cm_instance::ProxyConfig;
use cm_model::{Proxy, ProxyCredentials, ProxyId, authority};
use cm_platform::SecretStore;
use cm_proto::{ApiError, DraftProxy, ErrorCode};
use cm_proxy_link::CoreSpec;
use sha2::{Digest, Sha256};

use self::part::Part;
use crate::errors::{api, proxy_managed};
use crate::proxy_route;
use crate::store_handle::StoreHandle;

mod part;

#[cfg(test)]
mod route_tests;

/// Where a proxy's traffic goes.
pub(crate) enum Upstream {
    /// The gateway (or the exit check, or cm-ssh) speaks SOCKS5 to this server itself.
    Socks(ProxyConfig),
    /// Xray-core runs this node behind a local SOCKS5 inbound.
    Core(CoreUpstream),
}

#[allow(dead_code, reason = "read by the engine supervisor, still a stub")]
#[derive(Clone)]
pub(crate) struct CoreUpstream {
    pub(crate) spec: CoreSpec,
    /// Names the node in errors. A hidden proxy's label is neutral.
    pub(crate) label: String,
    /// Derived from the node's secrets, stable across restarts: what exit tokens, location
    /// caches and running cores are keyed by.
    pub(crate) key: [u8; 32],
    /// Whose server each one is, the exit first.
    pub(crate) servers: Vec<ServerName>,
}

/// Whose server it is, to say which one of a route does not work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ServerName {
    /// The exit server of this saved proxy (or of the draft, by its label).
    Proxy(String),
    /// A front node pasted together with a proxy; it has no name of its own.
    Pasted,
}

impl Upstream {
    pub(crate) fn is_core(&self) -> bool {
        matches!(self, Self::Core(_))
    }
}

impl CoreUpstream {
    /// The node of one proxy, `name`, which goes through no other.
    pub(crate) fn alone(spec: CoreSpec, label: String, name: &str) -> Self {
        Self {
            key: key_of(&spec),
            servers: ServerName::of(name, Some(&spec)),
            spec,
            label,
        }
    }
}

impl ServerName {
    /// Those of one proxy: its exit, then the front nodes pasted with it.
    fn of(name: &str, core: Option<&CoreSpec>) -> Vec<Self> {
        let mut servers = vec![Self::Proxy(name.to_owned())];
        servers.resize(core.map_or(1, CoreSpec::server_count), Self::Pasted);
        servers
    }
}

/// A saved proxy (hidden ones included) and what it connects through. A hidden proxy's
/// address and node come from its own secret; its label is its neutral name. One that goes
/// through others fails when any of them can't be used, and is never dialed without them.
pub(crate) async fn load(
    store: &StoreHandle,
    secrets: &Arc<dyn SecretStore>,
    id: ProxyId,
) -> Result<(Proxy, Upstream), ApiError> {
    loop {
        let read = Records::read(store, id).await?;
        if read.is_hidden {
            let hidden = crate::hidden_proxy::load(secrets, id).await?;
            let upstream = hidden.upstream(read.proxy.name.as_str());
            return Ok((read.proxy, upstream));
        }
        let (secrets, records) = (Arc::clone(secrets), read.clone());
        let upstream =
            blocking(move || stored_upstream(secrets.as_ref(), &records.proxy, &records.all)).await;
        // Records and secrets are saved one after the other. While a change is being saved, a
        // record without the new front would send the new node around it.
        if Records::read(store, id).await? == read {
            return Ok((read.proxy, upstream?));
        }
    }
}

/// What the store says of a proxy, all of it at the same moment.
#[derive(Clone, PartialEq)]
struct Records {
    proxy: Proxy,
    is_hidden: bool,
    /// Every proxy, for one that goes through another.
    all: Vec<Proxy>,
}

impl Records {
    async fn read(store: &StoreHandle, id: ProxyId) -> Result<Self, ApiError> {
        store
            .call(move |store| {
                let Some((proxy, is_hidden)) = store.any_proxy(id)? else {
                    return Ok(None);
                };
                let all = match proxy.front_id {
                    Some(_) => store.list_proxies()?,
                    None => Vec::new(),
                };
                Ok(Some(Self {
                    proxy,
                    is_hidden,
                    all,
                }))
            })
            .await?
            .ok_or_else(|| ApiError::not_found("proxy", id))
    }
}

/// Runs `read` off the async threads: a secret store may wait on a prompt.
async fn blocking<T: Send + 'static>(
    read: impl FnOnce() -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(read).await.map_err(api)?
}

/// What a saved proxy connects through, with the proxies of `all` that it goes through first.
/// Blocking.
fn stored_upstream(
    secrets: &dyn SecretStore,
    proxy: &Proxy,
    all: &[Proxy],
) -> Result<Upstream, ApiError> {
    if proxy.front_id.is_none() {
        return saved_upstream(secrets, proxy);
    }
    let fronts = proxy_route::fronts(proxy, all).map_err(|error| error.api(proxy.name.as_str()))?;
    route(secrets, Part::saved(secrets, proxy)?, &fronts)
}

/// `exit` behind the saved proxies `fronts`, the nearest first. Blocking.
fn route(secrets: &dyn SecretStore, exit: Part, fronts: &[&Proxy]) -> Result<Upstream, ApiError> {
    let fronts = fronts
        .iter()
        .map(|front| Part::saved(secrets, front))
        .collect::<Result<Vec<_>, _>>()?;
    exit.behind(fronts).map(Upstream::Core)
}

/// Every proxy people can see, with `named` among them: one that is hidden is the company's,
/// and nothing else goes through it.
pub(crate) async fn visible_proxies(
    store: &StoreHandle,
    named: Vec<ProxyId>,
) -> Result<Vec<Proxy>, ApiError> {
    store
        .call(move |store| {
            for id in named {
                match store.any_proxy(id)? {
                    Some((_, false)) => {}
                    Some((_, true)) => return Ok(Err(proxy_managed())),
                    None => return Ok(Err(ApiError::not_found("proxy", id))),
                }
            }
            Ok(Ok(store.list_proxies()?))
        })
        .await?
}

/// Blocking.
fn saved_upstream(secrets: &dyn SecretStore, proxy: &Proxy) -> Result<Upstream, ApiError> {
    if let Some(spec) = saved_core(secrets, proxy)? {
        return Ok(Upstream::Core(CoreUpstream::alone(
            spec,
            authority(&proxy.host, proxy.port),
            proxy.name.as_str(),
        )));
    }
    let credentials = saved_credentials(secrets, proxy)?;
    let config = crate::proxy_check::config(proxy, credentials.as_ref());
    Ok(Upstream::Socks(config))
}

/// What a SOCKS5 server signs in with, or `None` when it asks for nothing. One whose sign-in is
/// not stored is never tried without it: the server's refusal would blame the password.
/// Blocking.
pub(crate) fn saved_credentials(
    secrets: &dyn SecretStore,
    proxy: &Proxy,
) -> Result<Option<ProxyCredentials>, ApiError> {
    if !proxy.has_credentials {
        return Ok(None);
    }
    let stored = secrets.proxy_credentials(proxy.id).map_err(api)?;
    let missing = || not_stored().with_param("proxy", proxy.name.as_str());
    stored.map(Some).ok_or_else(missing)
}

/// The node a proxy runs in Xray, or `None` for a SOCKS5 server the gateway dials itself.
/// Nothing else decides which: a SOCKS5 server is behind a front node when both its record
/// (`detail`) and its stored node say so, and is refused when only one does, never dialed
/// without the front node. Blocking.
pub(crate) fn saved_core(
    secrets: &dyn SecretStore,
    proxy: &Proxy,
) -> Result<Option<CoreSpec>, ApiError> {
    let stored = secrets.proxy_core(proxy.id).map_err(api)?;
    let is_socks = proxy.protocol.is_native();
    match (stored, is_socks, proxy.detail.is_some()) {
        (None, true, false) => Ok(None),
        (None, true, true) => Err(front_unclear(proxy.name.as_str())),
        (None, false, _) => Err(not_stored().with_param("proxy", proxy.name.as_str())),
        (Some(stored), true, false) => match checked_core(&stored, proxy) {
            // A server behind a front node is stored as a SOCKS5 node, so one of another
            // protocol is left over from what the proxy was before.
            Ok(spec) if !spec.summary().protocol.is_native() => {
                tracing::warn!(proxy = %proxy.id, "ignoring a node the proxy no longer uses");
                Ok(None)
            }
            _ => Err(front_unclear(proxy.name.as_str())),
        },
        (Some(stored), true, true) => match checked_core(&stored, proxy) {
            Ok(spec) if spec.summary().protocol.is_native() => Ok(Some(spec)),
            // Refused for what one setting says, which tells more.
            Err(error) if error.param("reason").is_some() => Err(error),
            _ => Err(front_unclear(proxy.name.as_str())),
        },
        (Some(stored), false, _) => checked_core(&stored, proxy).map(Some),
    }
}

/// The Keychain answers, and keeps nothing for the proxy: its settings came from another
/// computer, or the item was deleted. Reading again does not help, entering the proxy again
/// does. Says no name, for a hidden proxy has none to say.
pub(crate) fn not_stored() -> ApiError {
    ApiError::new(
        ErrorCode::KeychainFailed,
        "nothing is stored for the proxy on this computer",
    )
    .with_param("reason", "not_stored")
}

/// A SOCKS5 server's record and stored node disagree about a front node, or the saved proxy it
/// goes through is not there.
pub(crate) fn front_unclear(proxy: &str) -> ApiError {
    ApiError::new(
        ErrorCode::ProxyLinkInvalid,
        "the proxy's front node is missing or does not match",
    )
    .with_param("reason", "front_unclear")
    .with_param("proxy", proxy)
}

/// A stored node, checked again: the rules may be stricter than when it was saved.
fn checked_core(stored: &[u8], proxy: &Proxy) -> Result<CoreSpec, ApiError> {
    let json = std::str::from_utf8(stored).map_err(|_| {
        ApiError::new(
            ErrorCode::KeychainFailed,
            "the proxy's settings are unreadable",
        )
    })?;
    CoreSpec::from_json(json).map_err(|error| {
        crate::handlers::proxies::link_error(error).with_param("proxy", proxy.name.as_str())
    })
}

/// What settings from the editor connect through before they are saved, and the name for their
/// errors: their address, or the name of the saved proxy they are taken from.
pub(crate) async fn draft(
    store: &StoreHandle,
    secrets: &Arc<dyn SecretStore>,
    params: &DraftProxy,
) -> Result<(Upstream, String), ApiError> {
    if let Some(id) = params.saved {
        return saved_draft(store, secrets, id, params).await;
    }
    let exit = Part::typed(params)?;
    let name = exit.name.clone();
    let Some(front) = params.front else {
        return Ok((exit.alone(), name));
    };
    let all = visible_proxies(store, vec![front]).await?;
    let secrets = Arc::clone(secrets);
    let upstream = blocking(move || {
        let fronts =
            proxy_route::through(Some(front), None, &all).map_err(|error| error.api(&exit.name))?;
        route(secrets.as_ref(), exit, &fronts)
    })
    .await?;
    Ok((upstream, name))
}

/// What is stored for the proxy `id`, behind the front of the draft instead of its own.
async fn saved_draft(
    store: &StoreHandle,
    secrets: &Arc<dyn SecretStore>,
    id: ProxyId,
    params: &DraftProxy,
) -> Result<(Upstream, String), ApiError> {
    let is_typed = !params.host.trim().is_empty()
        || params.port != 0
        || params.credentials.is_some()
        || params.link.is_some();
    if is_typed {
        return Err(ApiError::invalid_request(
            "a saved proxy is checked with what is stored for it; leave its other settings out",
        ));
    }
    let named = [Some(id), params.front].into_iter().flatten().collect();
    let all = visible_proxies(store, named).await?;
    let saved = all
        .iter()
        .find(|proxy| proxy.id == id)
        .ok_or_else(|| ApiError::not_found("proxy", id))?;
    let proxy = Proxy {
        front_id: params.front,
        ..saved.clone()
    };
    let name = proxy.name.as_str().to_owned();
    let secrets = Arc::clone(secrets);
    let upstream = blocking(move || stored_upstream(secrets.as_ref(), &proxy, &all)).await?;
    Ok((upstream, name))
}

/// What a node's caches and running core are keyed by: a hash of its whole definition.
pub(crate) fn key_of(spec: &CoreSpec) -> [u8; 32] {
    Sha256::digest(spec.as_json().as_bytes()).into()
}

#[cfg(test)]
mod tests {
    use cm_model::{ProxyName, ProxyProtocol};
    use cm_platform::MemoryStore;
    use cm_proxy_link::LinkSecret;
    use jiff::Timestamp;

    use super::*;

    pub(super) const TROJAN: &str =
        "trojan://trojan-secret-pass@node.example.com:443?sni=node.example.com";
    /// A SOCKS5 server behind a front node.
    pub(super) const CHAIN: &str = r#"{"outbounds":[
        {"tag":"exit","protocol":"socks","settings":{"address":"203.0.113.10","port":1080,
         "user":"exit-user","pass":"exit-pass"},
         "streamSettings":{"sockopt":{"dialerProxy":"front"}}},
        {"tag":"front","protocol":"shadowsocks","settings":{"address":"front.example.com",
         "port":8388,"method":"aes-256-gcm","password":"front-secret-pass"}}]}"#;

    pub(super) fn core_of(link: &str) -> CoreSpec {
        match cm_proxy_link::parse(link).unwrap().secret {
            LinkSecret::Core(spec) => spec,
            LinkSecret::Socks(_) => panic!("expected a node"),
        }
    }

    fn node() -> CoreSpec {
        core_of(TROJAN)
    }

    pub(super) fn record(protocol: ProxyProtocol, detail: Option<&str>) -> Proxy {
        Proxy {
            id: ProxyId::generate(),
            name: ProxyName::parse("Tokyo").unwrap(),
            host: cm_model::Host::parse("node.example.com").unwrap(),
            port: std::num::NonZeroU16::new(443).unwrap(),
            has_credentials: false,
            protocol,
            detail: detail.map(str::to_owned),
            front_id: None,
            created_at: Timestamp::UNIX_EPOCH,
            updated_at: Timestamp::UNIX_EPOCH,
        }
    }

    /// `error` says that nothing is stored for `proxy`, not that the Keychain can't be read.
    pub(super) fn assert_not_stored(error: &ApiError, proxy: &str) {
        assert_eq!(error.code, ErrorCode::KeychainFailed, "{error:?}");
        assert_eq!(error.param("reason"), Some("not_stored"), "{error:?}");
        assert_eq!(error.param("proxy"), Some(proxy), "{error:?}");
    }

    fn saved(store: &mut cm_store::Store) -> Proxy {
        let proxy = record(ProxyProtocol::Trojan, None);
        store.create_proxy(&proxy).unwrap();
        proxy
    }

    #[test]
    fn a_socks5_server_has_a_front_node_when_its_record_and_node_both_say_so() {
        let decided = |proxy: &Proxy, stored: Option<&[u8]>| {
            let secrets = MemoryStore::new();
            if let Some(stored) = stored {
                secrets.set_proxy_core(proxy.id, stored).unwrap();
            }
            saved_core(&secrets, proxy)
        };
        let alone = record(ProxyProtocol::Socks5, None);
        let behind = record(ProxyProtocol::Socks5, Some("chained"));
        let (chain, other) = (core_of(CHAIN), node());
        let (chain, other) = (chain.as_json().as_bytes(), other.as_json().as_bytes());

        assert!(decided(&alone, None).unwrap().is_none());
        let found = decided(&behind, Some(chain)).unwrap().unwrap();
        assert_eq!(found.as_json().as_bytes(), chain);
        assert!(
            decided(&alone, Some(other)).unwrap().is_none(),
            "a node left over from an earlier definition changes nothing"
        );

        let unreadable = b"\xff".as_slice();
        for (case, proxy, stored) in [
            ("the node is gone", &behind, None),
            ("the description is gone", &alone, Some(chain)),
            ("the node is of another protocol", &behind, Some(other)),
            ("nobody can tell what the node is", &alone, Some(unreadable)),
            ("the node is unreadable", &behind, Some(unreadable)),
            ("the node is empty", &behind, Some(b"{}".as_slice())),
        ] {
            let error = decided(proxy, stored).unwrap_err();
            assert_eq!(error.code, ErrorCode::ProxyLinkInvalid, "{case}");
            assert_eq!(error.param("reason"), Some("front_unclear"), "{case}");
            assert_eq!(error.param("proxy"), Some("Tokyo"), "{case}");
        }

        let refused = CHAIN.replace(r#""dialerProxy":"#, r#""interface":"en0","dialerProxy":"#);
        let refused = refused.replace(r#""tag":"exit""#, r#""tag":"proxy""#);
        let error = decided(&behind, Some(refused.as_bytes())).unwrap_err();
        assert_eq!(error.code, ErrorCode::ProxyLinkInvalid);
        assert_eq!(error.param("setting"), Some("interface"));
        assert_eq!(error.param("proxy"), Some("Tokyo"));
    }

    #[tokio::test]
    async fn a_socks5_server_is_never_dialed_without_its_front_node() {
        let mut store = cm_store::Store::open_in_memory().unwrap();
        let proxy = record(ProxyProtocol::Socks5, Some("chained"));
        store.create_proxy(&proxy).unwrap();
        let store = StoreHandle::new(store);
        let secrets: Arc<dyn SecretStore> = Arc::new(MemoryStore::new());
        let chain = core_of(CHAIN);
        secrets
            .set_proxy_core(proxy.id, chain.as_json().as_bytes())
            .unwrap();
        let (_, upstream) = load(&store, &secrets, proxy.id).await.unwrap();
        let Upstream::Core(core) = upstream else {
            panic!("a SOCKS5 server behind a front node runs in Xray");
        };
        assert_eq!(core.key, key_of(&chain));

        secrets.delete_proxy_core(proxy.id).unwrap();
        let error = load(&store, &secrets, proxy.id).await.err().unwrap();
        assert_eq!(error.param("reason"), Some("front_unclear"));
    }

    #[tokio::test]
    async fn a_node_loads_from_its_own_secret() {
        let mut store = cm_store::Store::open_in_memory().unwrap();
        let proxy = saved(&mut store);
        let store = StoreHandle::new(store);
        let secrets: Arc<dyn SecretStore> = Arc::new(MemoryStore::new());

        let error = load(&store, &secrets, proxy.id).await.err().unwrap();
        assert_not_stored(&error, "Tokyo");

        secrets
            .set_proxy_core(proxy.id, node().as_json().as_bytes())
            .unwrap();
        let (loaded, upstream) = load(&store, &secrets, proxy.id).await.unwrap();
        assert_eq!(loaded.protocol, ProxyProtocol::Trojan);
        let Upstream::Core(core) = upstream else {
            panic!("a node runs in Xray");
        };
        assert_eq!(core.label, "node.example.com:443");
        assert_eq!(core.key, key_of(&node()));
        assert_eq!(core.spec.as_json(), node().as_json());

        secrets
            .set_proxy_core(proxy.id, br#"{"outbounds":[]}"#)
            .unwrap();
        let error = load(&store, &secrets, proxy.id).await.err().unwrap();
        assert_eq!(error.code, ErrorCode::ProxyLinkInvalid);
    }

    #[tokio::test]
    async fn a_saved_node_is_checked_by_the_names_xray_reads() {
        let mut store = cm_store::Store::open_in_memory().unwrap();
        let proxy = saved(&mut store);
        let store = StoreHandle::new(store);
        let secrets: Arc<dyn SecretStore> = Arc::new(MemoryStore::new());
        let load_changed = async |from: &str, to: &str| {
            let json = node().as_json().replacen(from, to, 1);
            assert_ne!(json, node().as_json());
            secrets.set_proxy_core(proxy.id, json.as_bytes()).unwrap();
            load(&store, &secrets, proxy.id).await
        };

        let (_, upstream) = load_changed("serverName", "ServerName").await.unwrap();
        let Upstream::Core(core) = upstream else {
            panic!("a node runs in Xray");
        };
        assert_eq!(core.spec.as_json(), node().as_json(), "the same node");

        let network = r#""network":"raw""#;
        for (added, reason, setting) in [
            (
                r#","SockOpt":{"MARK":1}"#,
                "forbidden_setting",
                Some("mark"),
            ),
            (
                r#","FinalMask":{"udp":[{"Type":"realm"}]}"#,
                "forbidden_mask",
                Some("realm"),
            ),
            (r#","Network":"raw""#, "repeated_setting", None),
        ] {
            let error = load_changed(network, &format!("{network}{added}"))
                .await
                .err()
                .unwrap();
            assert_eq!(error.code, ErrorCode::ProxyLinkInvalid);
            assert_eq!(error.param("reason"), Some(reason));
            assert_eq!(error.param("setting"), setting);
            assert_eq!(error.param("proxy"), Some(proxy.name.as_str()));
        }
    }

    #[tokio::test]
    async fn a_hidden_node_is_named_neutrally() {
        let mut store = cm_store::Store::open_in_memory().unwrap();
        let id = ProxyId::generate();
        let row = crate::hidden_proxy::row(id, false, Timestamp::UNIX_EPOCH);
        let records = cm_store::RestoreRecords {
            proxies: vec![row.clone()],
            instances: Vec::new(),
            folders: Vec::new(),
            port_forwards: Vec::new(),
            next_slot: store.next_slot().unwrap(),
            preferences: store.load_preferences().unwrap(),
            restored_at: Timestamp::UNIX_EPOCH,
        };
        let mut staged = store.stage_restore(&records).unwrap();
        staged.hide_proxy(id).unwrap();
        staged.commit().unwrap();
        let secrets: Arc<dyn SecretStore> = Arc::new(MemoryStore::new());
        let hidden = crate::hidden_proxy::HiddenProxy::with_core(node()).unwrap();
        crate::hidden_proxy::write(secrets.as_ref(), id, &hidden).unwrap();

        let (loaded, upstream) = load(&StoreHandle::new(store), &secrets, id).await.unwrap();
        assert_eq!(
            loaded.protocol,
            ProxyProtocol::Socks5,
            "the row says nothing"
        );
        let Upstream::Core(core) = upstream else {
            panic!("a node runs in Xray");
        };
        assert_eq!(core.label, row.name.as_str());
        assert!(!core.label.contains("node.example.com"));
    }

    #[tokio::test]
    async fn drafts_with_a_link_run_where_the_link_says() {
        let store = StoreHandle::new(cm_store::Store::open_in_memory().unwrap());
        let secrets: Arc<dyn SecretStore> = Arc::new(MemoryStore::new());
        let drafted = async |link: &str| {
            let params = DraftProxy {
                host: String::new(),
                port: 0,
                credentials: None,
                link: Some(link.to_owned()),
                saved: None,
                front: None,
                providers: None,
            };
            draft(&store, &secrets, &params).await.unwrap()
        };
        let (upstream, label) = drafted(TROJAN).await;
        assert!(upstream.is_core());
        assert_eq!(label, "node.example.com:443");
        let (upstream, _) = drafted("socks5://u:p@127.0.0.1:1080").await;
        assert!(!upstream.is_core());
        let (upstream, label) = drafted(CHAIN).await;
        assert!(upstream.is_core(), "a front node only works in Xray");
        assert_eq!(label, "203.0.113.10:1080");
    }
}
