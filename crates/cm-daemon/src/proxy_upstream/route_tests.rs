//! Proxies that go through others first: what they connect through, and that none is dialed
//! without the ones in front of it.

use std::sync::Mutex;

use cm_model::{ProxyCredentials, ProxyName, ProxyProtocol};
use cm_platform::{MemoryStore, SecretError};
use cm_proxy_link::{LinkSecret, MAX_SERVERS};
use jiff::Timestamp;
use tokio::runtime::Handle;
use zeroize::Zeroizing;

use super::tests::{CHAIN, TROJAN, assert_not_stored, core_of, record};
use super::*;

const EXIT: &str = "socks5://exit-user:exit-pass@203.0.113.10:1080";
const SOCKS_FRONT: &str = "socks5://front-user:front-pass@198.51.100.7:1080";
const OVER_UDP: &str = "hysteria2://udp-secret-pass@udp.example.com:443?sni=udp.example.com";

struct Saved {
    store: StoreHandle,
    secrets: Arc<dyn SecretStore>,
}

impl Saved {
    fn new() -> Self {
        Self {
            store: StoreHandle::new(cm_store::Store::open_in_memory().unwrap()),
            secrets: Arc::new(MemoryStore::new()),
        }
    }

    async fn add(&self, name: &str, link: &str, front: Option<ProxyId>) -> ProxyId {
        let parsed = cm_proxy_link::parse(link).unwrap();
        let mut proxy = Proxy {
            name: ProxyName::parse(name).unwrap(),
            host: parsed.host,
            port: parsed.port,
            front_id: front,
            ..record(parsed.protocol, parsed.detail.as_deref())
        };
        let id = proxy.id;
        match parsed.secret {
            LinkSecret::Socks(None) => {}
            LinkSecret::Socks(Some(credentials)) => {
                proxy.has_credentials = true;
                self.secrets
                    .set_proxy_credentials(id, &credentials)
                    .unwrap();
            }
            LinkSecret::Core(spec) => self.set_node(id, &spec),
        }
        self.store
            .call(move |store| store.create_proxy(&proxy))
            .await
            .unwrap();
        id
    }

    async fn add_hidden(&self) -> ProxyId {
        let id = ProxyId::generate();
        let row = crate::hidden_proxy::row(id, false, Timestamp::UNIX_EPOCH);
        self.store
            .call(move |store| {
                let records = cm_store::RestoreRecords {
                    proxies: vec![row],
                    instances: Vec::new(),
                    folders: Vec::new(),
                    port_forwards: Vec::new(),
                    next_slot: store.next_slot()?,
                    preferences: store.load_preferences()?,
                    restored_at: Timestamp::UNIX_EPOCH,
                };
                let mut staged = store.stage_restore(&records)?;
                staged.hide_proxy(id)?;
                staged.commit()
            })
            .await
            .unwrap();
        id
    }

    fn set_node(&self, id: ProxyId, node: &CoreSpec) {
        self.secrets
            .set_proxy_core(id, node.as_json().as_bytes())
            .unwrap();
    }

    /// Changes a record alone, past the checks that a request goes through.
    async fn change(&self, id: ProxyId, change: impl FnOnce(&mut Proxy) + Send + 'static) {
        self.store
            .call(move |store| {
                let mut proxy = store.proxy(id)?.unwrap();
                change(&mut proxy);
                store.update_proxy(&proxy)
            })
            .await
            .unwrap();
    }

    async fn route(&self, id: ProxyId) -> CoreUpstream {
        let (_, upstream) = load(&self.store, &self.secrets, id).await.unwrap();
        node_of(upstream)
    }

    async fn refused(&self, id: ProxyId) -> ApiError {
        load(&self.store, &self.secrets, id).await.err().unwrap()
    }

    async fn draft(&self, params: &DraftProxy) -> Result<(Upstream, String), ApiError> {
        draft(&self.store, &self.secrets, params).await
    }
}

/// Secrets of a proxy that is edited at the moment its node is read first.
struct EditedMeanwhile {
    saved: Arc<dyn SecretStore>,
    edit: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl SecretStore for EditedMeanwhile {
    fn proxy_core(&self, proxy: ProxyId) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        let edit = self.edit.lock().unwrap().take();
        if let Some(edit) = edit {
            edit();
        }
        self.saved.proxy_core(proxy)
    }
    fn proxy_credentials(&self, proxy: ProxyId) -> Result<Option<ProxyCredentials>, SecretError> {
        self.saved.proxy_credentials(proxy)
    }
    fn set_proxy_credentials(&self, _: ProxyId, _: &ProxyCredentials) -> Result<(), SecretError> {
        Err(SecretError::Damaged)
    }
    fn delete_proxy_credentials(&self, _: ProxyId) -> Result<(), SecretError> {
        Err(SecretError::Damaged)
    }
    fn check_access(&self) -> Result<(), SecretError> {
        Ok(())
    }
    fn mcp_secrets(&self, _: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Ok(None)
    }
    fn set_mcp_secrets(&self, _: &str, _: &[u8]) -> Result<(), SecretError> {
        Err(SecretError::Damaged)
    }
    fn delete_mcp_secrets(&self, _: &str) -> Result<(), SecretError> {
        Err(SecretError::Damaged)
    }
    fn session_secret(&self) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Ok(None)
    }
    fn set_session_secret(&self, _: &[u8]) -> Result<(), SecretError> {
        Err(SecretError::Damaged)
    }
    fn delete_session_secret(&self) -> Result<(), SecretError> {
        Err(SecretError::Damaged)
    }
}

/// Finds what `0` keeps, and can't read any of it: a Keychain that is locked, or refuses.
struct Unreadable(Arc<dyn SecretStore>);

impl SecretStore for Unreadable {
    fn proxy_core(&self, proxy: ProxyId) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        match self.0.proxy_core(proxy)? {
            Some(_) => Err(SecretError::Damaged),
            None => Ok(None),
        }
    }
    fn proxy_credentials(&self, proxy: ProxyId) -> Result<Option<ProxyCredentials>, SecretError> {
        match self.0.proxy_credentials(proxy)? {
            Some(_) => Err(SecretError::Damaged),
            None => Ok(None),
        }
    }
    fn set_proxy_credentials(&self, _: ProxyId, _: &ProxyCredentials) -> Result<(), SecretError> {
        Err(SecretError::Damaged)
    }
    fn delete_proxy_credentials(&self, _: ProxyId) -> Result<(), SecretError> {
        Err(SecretError::Damaged)
    }
    fn check_access(&self) -> Result<(), SecretError> {
        Err(SecretError::Damaged)
    }
    fn mcp_secrets(&self, _: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Err(SecretError::Damaged)
    }
    fn set_mcp_secrets(&self, _: &str, _: &[u8]) -> Result<(), SecretError> {
        Err(SecretError::Damaged)
    }
    fn delete_mcp_secrets(&self, _: &str) -> Result<(), SecretError> {
        Err(SecretError::Damaged)
    }
    fn session_secret(&self) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Err(SecretError::Damaged)
    }
    fn set_session_secret(&self, _: &[u8]) -> Result<(), SecretError> {
        Err(SecretError::Damaged)
    }
    fn delete_session_secret(&self) -> Result<(), SecretError> {
        Err(SecretError::Damaged)
    }
}

fn node_of(upstream: Upstream) -> CoreUpstream {
    match upstream {
        Upstream::Core(core) => core,
        Upstream::Socks(_) => panic!("a proxy behind another runs in Xray"),
    }
}

fn named(name: &str) -> ServerName {
    ServerName::Proxy(name.to_owned())
}

fn untyped() -> DraftProxy {
    DraftProxy {
        host: String::new(),
        port: 0,
        credentials: None,
        link: None,
        saved: None,
        front: None,
        providers: None,
    }
}

/// `error` refuses a front for `reason`, naming `proxy`.
fn assert_refused(error: &ApiError, reason: &str, proxy: &str) {
    assert_eq!(error.code, ErrorCode::ProxyFrontInvalid, "{error:?}");
    assert_eq!(error.param("reason"), Some(reason));
    assert_eq!(error.param("proxy"), Some(proxy));
}

#[tokio::test]
async fn a_proxy_and_the_one_it_goes_through_are_one_node() {
    let saved = Saved::new();
    let tokyo = saved.add("Tokyo", TROJAN, None).await;
    let exit = saved.add("Static", EXIT, Some(tokyo)).await;
    let route = saved.route(exit).await;
    assert_eq!(route.label, "203.0.113.10:1080", "still the exit's address");
    assert_eq!(route.key, key_of(&route.spec));
    assert_eq!(route.servers, [named("Static"), named("Tokyo")]);
    assert_eq!(route.spec.server_count(), 2);
    let summary = route.spec.summary();
    assert_eq!(summary.protocol, ProxyProtocol::Socks5);
    assert_eq!(summary.host.to_string(), "203.0.113.10");
    for secret in ["exit-user", "exit-pass", "trojan-secret-pass"] {
        assert!(route.spec.as_json().contains(secret), "{secret}");
    }
}

#[tokio::test]
async fn a_change_in_front_changes_the_way_and_a_new_name_does_not() {
    let saved = Saved::new();
    let osaka = saved.add("Osaka", SOCKS_FRONT, None).await;
    let tokyo = saved.add("Tokyo", TROJAN, Some(osaka)).await;
    let exit = saved.add("Static", EXIT, Some(tokyo)).await;
    let before = saved.route(exit).await;
    let servers = [named("Static"), named("Tokyo"), named("Osaka")];
    assert_eq!(before.servers, servers);

    saved
        .change(osaka, |proxy| {
            proxy.name = ProxyName::parse("Kyoto").unwrap();
        })
        .await;
    let renamed = saved.route(exit).await;
    assert_eq!(renamed.key, before.key);
    assert_eq!(renamed.servers[2], named("Kyoto"));

    let other = core_of("trojan://another-secret-pass@node.example.com:443?sni=node.example.com");
    saved.set_node(tokyo, &other);
    let changed = saved.route(exit).await;
    assert_ne!(changed.key, before.key);
    saved
        .change(osaka, |proxy| proxy.port = another_port())
        .await;
    assert_ne!(saved.route(exit).await.key, changed.key, "two proxies away");

    saved.change(exit, |proxy| proxy.front_id = None).await;
    let (_, upstream) = load(&saved.store, &saved.secrets, exit).await.unwrap();
    assert!(!upstream.is_core(), "dialed directly, as ever");
}

fn another_port() -> std::num::NonZeroU16 {
    std::num::NonZeroU16::new(1081).unwrap()
}

#[tokio::test]
async fn front_nodes_pasted_with_a_proxy_stay_next_to_it() {
    let saved = Saved::new();
    let tokyo = saved.add("Tokyo", TROJAN, None).await;
    let pasted = saved.add("Pasted", CHAIN, Some(tokyo)).await;
    let servers = [named("Pasted"), ServerName::Pasted, named("Tokyo")];
    assert_eq!(saved.route(pasted).await.servers, servers);
    let exit = saved.add("Static", EXIT, Some(pasted)).await;
    let route = saved.route(exit).await;
    assert_eq!(route.servers[0], named("Static"));
    assert_eq!(route.servers[1..], servers);
    assert_eq!(route.spec.server_count(), route.servers.len());

    // One that goes through no other proxy is the node it always was.
    let alone = saved.add("Alone", CHAIN, None).await;
    let route = saved.route(alone).await;
    assert_eq!(route.servers, [named("Alone"), ServerName::Pasted]);
    assert_eq!(route.spec.as_json(), core_of(CHAIN).as_json());
    assert_eq!(route.key, key_of(&core_of(CHAIN)));
    assert_eq!(saved.route(tokyo).await.key, key_of(&core_of(TROJAN)));
}

#[tokio::test]
async fn a_route_needs_what_is_stored_for_every_proxy_on_it() {
    let saved = Saved::new();
    let osaka = saved.add("Osaka", SOCKS_FRONT, None).await;
    let tokyo = saved.add("Tokyo", TROJAN, Some(osaka)).await;
    let exit = saved.add("Static", EXIT, Some(tokyo)).await;
    saved.route(exit).await;

    let password = saved.secrets.proxy_credentials(osaka).unwrap().unwrap();
    saved.secrets.delete_proxy_credentials(osaka).unwrap();
    assert_not_stored(&saved.refused(exit).await, "Osaka");
    saved
        .secrets
        .set_proxy_credentials(osaka, &password)
        .unwrap();

    saved.secrets.delete_proxy_core(tokyo).unwrap();
    assert_not_stored(&saved.refused(exit).await, "Tokyo");
    saved.set_node(tokyo, &core_of(TROJAN));

    // Its record says it has a front node of its own, and none is stored.
    saved
        .change(osaka, |proxy| proxy.detail = Some("chained".into()))
        .await;
    let error = saved.refused(exit).await;
    assert_eq!(error.param("reason"), Some("front_unclear"));
    assert_eq!(error.param("proxy"), Some("Osaka"));
    saved.change(osaka, |proxy| proxy.detail = None).await;
    saved.route(exit).await;

    saved.secrets.delete_proxy_credentials(exit).unwrap();
    assert_not_stored(&saved.refused(exit).await, "Static");
}

#[tokio::test]
async fn a_proxy_that_is_not_stored_is_told_from_one_that_cannot_be_read() {
    let saved = Saved::new();
    let node = saved.add("Tokyo", TROJAN, None).await;
    let socks = saved.add("Static", EXIT, None).await;
    let unreadable: Arc<dyn SecretStore> = Arc::new(Unreadable(Arc::clone(&saved.secrets)));
    for id in [node, socks] {
        let error = load(&saved.store, &unreadable, id).await.err().unwrap();
        assert_eq!(error.code, ErrorCode::KeychainFailed);
        assert_eq!(error.param("reason"), None, "{error:?}");
    }

    saved.secrets.delete_proxy_core(node).unwrap();
    saved.secrets.delete_proxy_credentials(socks).unwrap();
    assert_not_stored(&saved.refused(node).await, "Tokyo");
    // Its server would only say that the password is wrong.
    assert_not_stored(&saved.refused(socks).await, "Static");
}

#[tokio::test]
async fn a_socks5_server_without_a_password_is_dialed_as_ever() {
    let saved = Saved::new();
    let auth = async |id| match load(&saved.store, &saved.secrets, id).await.unwrap() {
        (_, Upstream::Socks(config)) => config.auth,
        (_, Upstream::Core(_)) => panic!("a SOCKS5 server on its own is dialed directly"),
    };
    let open = saved.add("Open", "socks5://203.0.113.11:1080", None).await;
    assert!(auth(open).await.is_none(), "it asks for nothing");

    let empty = saved.add("Empty", EXIT, None).await;
    let credentials = ProxyCredentials {
        username: "exit-user".into(),
        password: "".into(),
    };
    saved
        .secrets
        .set_proxy_credentials(empty, &credentials)
        .unwrap();
    let sent = auth(empty).await.unwrap();
    assert_eq!(sent.username, "exit-user");
    assert_eq!(sent.password.as_str(), "");
}

#[tokio::test]
async fn a_route_that_loops_or_is_too_long_is_not_dialed() {
    let saved = Saved::new();
    let first = saved.add("p0", EXIT, None).await;
    let mut last = first;
    for index in 1..=proxy_route::MAX_FRONTS {
        last = saved.add(&format!("p{index}"), EXIT, Some(last)).await;
    }
    saved.route(last).await;
    let beyond = saved.add("beyond", EXIT, Some(last)).await;
    let error = saved.refused(beyond).await;
    assert_refused(&error, "too_many", "beyond");
    assert_eq!(error.param("limit"), Some("4"));

    saved
        .change(first, move |proxy| proxy.front_id = Some(last))
        .await;
    assert_refused(&saved.refused(first).await, "loop", "p0");
    assert_refused(&saved.refused(last).await, "loop", "p4");
}

#[tokio::test]
async fn a_route_passes_eight_servers_at_most() {
    let saved = Saved::new();
    let mut last = None;
    for index in 0..MAX_SERVERS / 2 {
        last = Some(saved.add(&format!("p{index}"), CHAIN, last).await);
    }
    let longest = saved.route(last.unwrap()).await;
    assert_eq!(longest.servers.len(), MAX_SERVERS);
    let beyond = saved.add("beyond", EXIT, last).await;
    let error = saved.refused(beyond).await;
    assert_refused(&error, "servers", "beyond");
    assert_eq!(error.param("limit"), Some("8"));
}

#[tokio::test]
async fn a_proxy_reached_over_udp_goes_through_no_other() {
    let saved = Saved::new();
    let udp = saved.add("Hop", OVER_UDP, None).await;
    let exit = saved.add("Static", EXIT, Some(udp)).await;
    let servers = [named("Static"), named("Hop")];
    assert_eq!(saved.route(exit).await.servers, servers, "as the last");

    let tokyo = saved.add("Tokyo", TROJAN, None).await;
    saved
        .change(udp, move |proxy| proxy.front_id = Some(tokyo))
        .await;
    for id in [udp, exit] {
        assert_refused(&saved.refused(id).await, "udp", "Hop");
    }
}

#[tokio::test]
async fn a_draft_goes_through_the_saved_proxy_it_names() {
    let saved = Saved::new();
    let tokyo = saved.add("Tokyo", TROJAN, None).await;
    let typed = DraftProxy {
        host: "203.0.113.10".into(),
        port: 1080,
        credentials: Some(ProxyCredentials {
            username: "typed-user".into(),
            password: "typed-pass".into(),
        }),
        front: Some(tokyo),
        ..untyped()
    };
    let (upstream, name) = saved.draft(&typed).await.unwrap();
    assert_eq!(name, "203.0.113.10:1080");
    let route = node_of(upstream);
    assert_eq!(route.servers, [named(&name), named("Tokyo")]);
    assert!(route.spec.as_json().contains("typed-pass"));

    let pasted = DraftProxy {
        link: Some(CHAIN.to_owned()),
        front: Some(tokyo),
        ..untyped()
    };
    let (upstream, name) = saved.draft(&pasted).await.unwrap();
    assert_eq!(name, "203.0.113.10:1080");
    let servers = [named(&name), ServerName::Pasted, named("Tokyo")];
    assert_eq!(node_of(upstream).servers, servers);

    let over_udp = DraftProxy {
        link: Some(OVER_UDP.to_owned()),
        front: Some(tokyo),
        ..untyped()
    };
    let error = saved.draft(&over_udp).await.err().unwrap();
    assert_refused(&error, "udp", "udp.example.com:443");

    let hidden = saved.add_hidden().await;
    for (front, code) in [
        (hidden, ErrorCode::ProxyManaged),
        (ProxyId::generate(), ErrorCode::NotFound),
    ] {
        let params = DraftProxy {
            front: Some(front),
            ..typed.clone()
        };
        let error = saved.draft(&params).await.err().unwrap();
        assert_eq!(error.code, code);
    }
}

#[tokio::test]
async fn a_draft_can_take_what_is_stored_for_a_proxy() {
    let saved = Saved::new();
    let tokyo = saved.add("Tokyo", TROJAN, None).await;
    let osaka = saved.add("Osaka", SOCKS_FRONT, None).await;
    let exit = saved.add("Static", EXIT, Some(tokyo)).await;
    let stored = |id: ProxyId, front: Option<ProxyId>| DraftProxy {
        saved: Some(id),
        front,
        ..untyped()
    };

    let (upstream, name) = saved.draft(&stored(exit, Some(osaka))).await.unwrap();
    assert_eq!(name, "Static");
    let route = node_of(upstream);
    assert_eq!(route.servers, [named("Static"), named("Osaka")]);
    assert!(route.spec.as_json().contains("exit-pass"));
    let (upstream, _) = saved.draft(&stored(exit, Some(tokyo))).await.unwrap();
    assert_eq!(node_of(upstream).key, saved.route(exit).await.key);
    let (upstream, name) = saved.draft(&stored(exit, None)).await.unwrap();
    assert_eq!(name, "Static");
    let Upstream::Socks(config) = upstream else {
        panic!("without a front it is dialed directly");
    };
    assert_eq!(config.auth.unwrap().password.as_str(), "exit-pass");

    let error = saved.draft(&stored(tokyo, Some(exit))).await.err().unwrap();
    assert_refused(&error, "loop", "Tokyo");
    let hidden = saved.add_hidden().await;
    for (id, front, code) in [
        (hidden, None, ErrorCode::ProxyManaged),
        (exit, Some(hidden), ErrorCode::ProxyManaged),
        (ProxyId::generate(), None, ErrorCode::NotFound),
        (exit, Some(ProxyId::generate()), ErrorCode::NotFound),
    ] {
        let error = saved.draft(&stored(id, front)).await.err().unwrap();
        assert_eq!(error.code, code);
    }
    for mixed in [
        DraftProxy {
            host: "203.0.113.10".into(),
            ..stored(exit, None)
        },
        DraftProxy {
            port: 1080,
            ..stored(exit, None)
        },
        DraftProxy {
            credentials: Some(ProxyCredentials {
                username: "typed-user".into(),
                password: "typed-pass".into(),
            }),
            ..stored(exit, None)
        },
        DraftProxy {
            link: Some(TROJAN.to_owned()),
            ..stored(exit, None)
        },
    ] {
        let error = saved.draft(&mixed).await.err().unwrap();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
    }
}

/// An edit saves a proxy's new front and its new node one after the other. Whoever read the
/// record before the edit and the node after it would dial the new node around the front.
#[tokio::test]
async fn a_proxy_that_is_edited_while_it_is_read_is_read_again() {
    let saved = Saved::new();
    let front = saved.add("Front", SOCKS_FRONT, None).await;
    let exit = saved.add("Exit", TROJAN, None).await;
    let new = core_of("trojan://other-secret-pass@new.example.com:443?sni=new.example.com");
    let there = Saved {
        store: saved.store.clone(),
        secrets: Arc::clone(&saved.secrets),
    };
    let (runtime, node) = (Handle::current(), new.clone());
    let edit = move || {
        runtime.block_on(there.change(exit, move |proxy| proxy.front_id = Some(front)));
        there.set_node(exit, &node);
    };
    let secrets: Arc<dyn SecretStore> = Arc::new(EditedMeanwhile {
        saved: Arc::clone(&saved.secrets),
        edit: Mutex::new(Some(Box::new(edit))),
    });
    let (proxy, upstream) = load(&saved.store, &secrets, exit).await.unwrap();
    assert_eq!(proxy.front_id, Some(front));
    let route = node_of(upstream);
    assert_eq!(route.servers, [named("Exit"), named("Front")]);
    assert_eq!(route.spec.summary().host, new.summary().host);
}
