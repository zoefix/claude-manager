//! Account copies whose proxy goes through other saved ones first: an export makes one node of
//! the whole route, which arrives as one proxy. A route that is too large for a copy or can't be
//! read is refused, and never exported without a part of it.

use std::sync::Arc;

use cm_model::{InstanceId, Proxy, ProxyId, ProxyName, ProxyProtocol};
use cm_platform::SecretStore;
use cm_proto::{ApiError, ErrorCode};
use cm_proxy_link::CoreSpec;
use jiff::Timestamp;

use super::configuration;
use super::error::ArchiveError;
use super::format::{ArchivedCore, ArchivedProxy, Manifest};
use super::front_node_tests::{Destination, archived_fronted, archived_plain, import};
use super::proxy_archive_tests::{archived_node, is_invalid, manifest, node_of, record};
use crate::proxy_upstream::{self, Upstream, saved_core};
use crate::store_handle::StoreHandle;

const VLESS: &str = "vless://b831381d-6324-4d53-ad4f-8cda48b30811@vless.example.com:443\
    ?encryption=none&security=tls&sni=vless.example.com";
const FRONT: &str = "trojan://front-secret-pass@front.example.com:443?sni=front.example.com";

/// A computer with an account whose proxy goes through another one first.
struct Origin {
    store: StoreHandle,
    secrets: Arc<dyn SecretStore>,
    account: InstanceId,
    /// The account's proxy, `Route`.
    exit: Proxy,
    _data: tempfile::TempDir,
}

impl Origin {
    /// The proxy of a copy of `schema`, going through `Tokyo`, which runs `front`.
    fn new(exit: ArchivedProxy, schema: u32, front: &CoreSpec) -> Self {
        let (files, mut copy) = manifest(exit);
        copy.schema = schema;
        let here = import(&files, copy);
        let tokyo = Proxy {
            name: ProxyName::parse("Tokyo").unwrap(),
            ..record(ProxyProtocol::Trojan, false)
        };
        let exit = Proxy {
            front_id: Some(tokyo.id),
            ..here.row()
        };
        let Destination {
            mut store,
            secrets,
            applied,
            _data,
        } = here;
        store.create_proxy(&tokyo).unwrap();
        store.update_proxy(&exit).unwrap();
        secrets
            .set_proxy_core(tokyo.id, front.as_json().as_bytes())
            .unwrap();
        Self {
            store: StoreHandle::new(store),
            secrets: Arc::new(secrets),
            account: applied.instance.id,
            exit,
            _data,
        }
    }

    async fn export(&self) -> Result<Manifest, ApiError> {
        configuration::export(&self.store, Arc::clone(&self.secrets), self.account).await
    }

    /// Why the account can't be exported.
    async fn refusal(&self) -> ApiError {
        self.export().await.err().unwrap()
    }

    /// What the account's connections go through.
    async fn node(&self) -> CoreSpec {
        let loaded = proxy_upstream::load(&self.store, &self.secrets, self.exit.id).await;
        match loaded.unwrap().1 {
            Upstream::Core(core) => core.spec,
            Upstream::Socks(_) => panic!("a route runs in Xray"),
        }
    }
}

#[tokio::test]
async fn a_proxy_and_the_one_it_goes_through_arrive_as_one() {
    let vless = ArchivedProxy {
        proxy: record(ProxyProtocol::Vless, false),
        core: Some(ArchivedCore::new(node_of(VLESS).as_json())),
        ..archived_node()
    };
    for (exit, schema, exported) in [(archived_plain(), 3, 5), (vless, 4, 4)] {
        let here = Origin::new(exit, schema, &node_of(FRONT));
        let (exit, node) = (&here.exit, here.node().await);
        assert!(node.as_json().contains("front-secret-pass"));

        let copy = here.export().await.unwrap();
        assert_eq!(copy.schema, exported);
        copy.validate().unwrap();
        let archived = copy.proxy.as_ref().unwrap();
        assert!(archived.proxy.front_id.is_none());
        assert!(!archived.hidden && archived.credentials.is_none());
        assert_eq!(archived.core.as_ref().unwrap().as_str(), node.as_json());

        let there = import(&tempfile::tempdir().unwrap(), copy);
        let row = there.row();
        let imported = there.store.list_proxies().unwrap();
        assert_eq!(imported.as_slice(), std::slice::from_ref(&row));
        assert_eq!(
            (&row.name, row.protocol, &row.host, row.port),
            (&exit.name, exit.protocol, &exit.host, exit.port)
        );
        assert!(row.front_id.is_none() && !row.has_credentials);
        assert!(row.detail.as_deref().unwrap().ends_with("chained"));
        assert_eq!(saved_core(&there.secrets, &row).unwrap(), Some(node));
    }
}

/// It uses the user's own proxies for as long as no hidden copy of them could be made.
#[tokio::test]
async fn the_route_of_a_company_managed_account_arrives_hidden() {
    let here = Origin::new(archived_plain(), 3, &node_of(FRONT));
    let account = here.account;
    here.store
        .call(move |store| store.manage_company_proxy(account, None, Timestamp::now()))
        .await
        .unwrap();
    let copy = here.export().await.unwrap();
    assert!(copy.proxy.as_ref().unwrap().hidden);

    let there = import(&tempfile::tempdir().unwrap(), copy);
    assert!(there.store.list_proxies().unwrap().is_empty());
    let id = there.applied.instance.proxy_id.unwrap();
    let hidden = crate::hidden_proxy::read(&there.secrets, id).unwrap();
    assert_eq!(hidden.core, Some(here.node().await));
}

#[tokio::test]
async fn a_route_too_large_for_a_copy_is_refused() {
    let long = |host: &str| {
        let password = "p".repeat(900);
        node_of(&format!("trojan://{password}@{host}:443?sni={host}"))
    };
    let exit = ArchivedProxy {
        core: Some(ArchivedCore::new(long("node.example.com").as_json())),
        ..archived_node()
    };
    let here = Origin::new(exit, 4, &long("front.example.com"));
    assert!(
        !here.node().await.fits_storage(),
        "connections still use it"
    );
    let error = here.refusal().await;
    assert_eq!(error.code, ErrorCode::ProxyFrontInvalid);
    assert_eq!(error.param("reason"), Some("export_size"));
    assert_eq!(error.param("proxy"), Some("Route"));
}

#[tokio::test]
async fn a_route_is_never_exported_without_a_part_of_it() {
    let here = Origin::new(archived_plain(), 3, &node_of(FRONT));
    let (secrets, account) = (Arc::clone(&here.secrets), here.account);
    let alone = here
        .store
        .call(move |store| Ok(configuration::collect(store, secrets.as_ref(), account)))
        .await
        .unwrap();
    assert!(matches!(alone, Err(ArchiveError::SourceChanged(_))));

    let front = here.exit.front_id.unwrap();
    here.secrets.delete_proxy_core(front).unwrap();
    let error = here.refusal().await;
    assert_eq!(error.code, ErrorCode::KeychainFailed);
    assert_eq!(error.param("proxy"), Some("Tokyo"));
    here.secrets.delete_proxy_credentials(here.exit.id).unwrap();
    let error = here.refusal().await;
    assert_eq!(error.code, ErrorCode::KeychainFailed);
    assert_eq!(error.param("proxy"), Some("Route"));
}

#[test]
fn a_copy_that_names_a_front_is_refused() {
    for (mut proxy, schema) in [
        (archived_plain(), 3),
        (archived_node(), 4),
        (archived_fronted(), 5),
    ] {
        proxy.proxy.front_id = Some(ProxyId::generate());
        let (_source, mut copy) = manifest(proxy);
        copy.schema = schema;
        assert!(is_invalid(&copy), "schema {schema}");
        copy.proxy.as_mut().unwrap().proxy.front_id = None;
        copy.validate().unwrap();
    }
}
