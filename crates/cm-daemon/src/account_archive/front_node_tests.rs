//! Account copies whose proxy is a SOCKS5 server behind a front node: schema 5, what else a
//! copy may say of one, and importing and exporting it, hidden or not. One that is dialed
//! directly travels as before, and none is ever dialed past its front node.

use std::num::NonZeroU16;

use cm_model::{Host, Proxy, ProxyCredentials, ProxyProtocol};
use cm_platform::{MemoryStore, SecretStore};
use cm_proto::ApiError;
use cm_proxy_link::CoreSpec;
use cm_store::Store;

use super::error::{ArchiveError, Result};
use super::format::{ArchivedCore, ArchivedProxy, Manifest};
use super::proxy_archive_tests::{archived_node, is_invalid, manifest, node_of, record};
use super::{commit, configuration, tests};
use crate::proxy_upstream::saved_core;

const FRONTED: &str = r#"{"outbounds":[
  {"tag":"exit","protocol":"socks","settings":{"address":"203.0.113.9","port":1080,
    "user":"static-user","pass":"static-secret-pass"},
    "streamSettings":{"sockopt":{"dialerProxy":"front"}}},
  {"tag":"front","protocol":"shadowsocks","settings":{"address":"front.example.com",
    "port":8388,"method":"aes-256-gcm","password":"front-secret-pass"}}]}"#;

fn fronted_node() -> CoreSpec {
    node_of(FRONTED)
}

pub(super) fn archived_fronted() -> ArchivedProxy {
    ArchivedProxy {
        proxy: Proxy {
            host: Host::parse("203.0.113.9").unwrap(),
            port: NonZeroU16::new(1080).unwrap(),
            detail: Some("chained".into()),
            ..record(ProxyProtocol::Socks5, false)
        },
        credentials: None,
        core: Some(ArchivedCore::new(fronted_node().as_json())),
        hidden: false,
    }
}

/// A SOCKS5 server that is dialed directly.
pub(super) fn archived_plain() -> ArchivedProxy {
    ArchivedProxy {
        proxy: Proxy {
            detail: None,
            ..record(ProxyProtocol::Socks5, true)
        },
        credentials: Some(ProxyCredentials {
            username: "user".into(),
            password: "pass".into(),
        }),
        core: None,
        hidden: false,
    }
}

/// The computer a copy was imported on.
pub(super) struct Destination {
    pub(super) store: Store,
    pub(super) secrets: MemoryStore,
    pub(super) applied: commit::Applied,
    pub(super) _data: tempfile::TempDir,
}

impl Destination {
    /// The imported proxy, unless it is hidden.
    pub(super) fn row(&self) -> Proxy {
        let id = self.applied.instance.proxy_id.unwrap();
        self.store.proxy(id).unwrap().unwrap()
    }

    fn export(&self) -> Result<Manifest> {
        configuration::collect(&self.store, &self.secrets, self.applied.instance.id)
    }

    /// Why the account can't be exported.
    fn refusal(&self) -> ApiError {
        ApiError::from(self.export().err().unwrap())
    }
}

pub(super) fn import(source: &tempfile::TempDir, manifest: Manifest) -> Destination {
    let data = tempfile::tempdir().unwrap();
    let instances = data.path().join("instances");
    cm_platform::create_private_dir(&instances).unwrap();
    let mut store = Store::open(&data.path().join("state.db")).unwrap();
    let secrets = MemoryStore::new();
    let stage = tests::extracted_stage(source.path(), &manifest, data.path());
    let applied = commit::apply(&mut store, &secrets, &instances, stage, manifest).unwrap();
    Destination {
        store,
        secrets,
        applied,
        _data: data,
    }
}

#[test]
fn only_schema_5_holds_a_socks5_server_behind_a_front_node() {
    let (_source, mut copy) = manifest(archived_fronted());
    copy.schema = 5;
    copy.validate().unwrap();
    let json = serde_json::to_value(&copy).unwrap();
    assert_eq!(json["proxy"]["proxy"]["detail"], "chained");
    assert_eq!(json["proxy"]["proxy"]["core"], fronted_node().as_json());
    assert!(json["proxy"]["credentials"].is_null(), "the node has them");
    let decoded: Manifest = serde_json::from_value(json).unwrap();
    decoded.validate().unwrap();

    for schema in [3, 4] {
        copy.schema = schema;
        assert!(is_invalid(&copy), "schema {schema}");
    }
    copy.schema = 6;
    assert!(matches!(copy.validate(), Err(ArchiveError::Platform)));

    for other in [archived_node(), archived_plain()] {
        let (_source, mut copy) = manifest(other);
        copy.schema = 5;
        assert!(is_invalid(&copy), "only for a front node");
        copy.proxy = None;
        copy.instance.proxy_id = None;
        assert!(is_invalid(&copy), "not without a proxy");
    }
}

#[test]
fn a_front_node_and_its_record_agree() {
    let is_refused = |change: &dyn Fn(&mut ArchivedProxy)| {
        let mut proxy = archived_fronted();
        change(&mut proxy);
        let (_source, mut copy) = manifest(proxy);
        copy.schema = 5;
        is_invalid(&copy)
    };
    assert!(!is_refused(&|_| ()));
    assert!(is_refused(&|proxy| {
        proxy.proxy.protocol = ProxyProtocol::Vless;
    }));
    assert!(is_refused(&|proxy| proxy.core = archived_node().core));
    assert!(is_refused(&|proxy| proxy.core = None));
    assert!(is_refused(&|proxy| {
        proxy.proxy.has_credentials = true;
        proxy.credentials = archived_plain().credentials;
    }));
}

#[test]
fn a_front_node_is_imported_and_exported_with_its_proxy() {
    let (source, mut copy) = manifest(archived_fronted());
    copy.schema = 5;
    let there = import(&source, copy);
    let row = there.row();
    assert_eq!(there.applied.proxy.as_ref(), Some(&row));
    assert_eq!(row.protocol, ProxyProtocol::Socks5);
    assert_eq!(row.detail.as_deref(), Some("chained"));
    assert_eq!(row.host.to_string(), "203.0.113.9");
    assert!(!row.has_credentials);
    let node = saved_core(&there.secrets, &row).unwrap();
    assert_eq!(node, Some(fronted_node()));

    let exported = there.export().unwrap();
    assert_eq!(exported.schema, 5);
    exported.validate().unwrap();
    let archived = exported.proxy.unwrap();
    assert!(!archived.hidden && archived.credentials.is_none());
    assert_eq!(archived.proxy.detail.as_deref(), Some("chained"));
    assert_eq!(archived.core.unwrap().as_str(), fronted_node().as_json());
}

#[test]
fn a_hidden_front_node_stays_hidden_both_ways() {
    let mut hidden = archived_fronted();
    hidden.hidden = true;
    let (source, mut copy) = manifest(hidden);
    copy.schema = 5;
    let there = import(&source, copy);
    assert!(there.applied.proxy.is_none());
    let id = there.applied.instance.proxy_id.unwrap();
    let (row, is_hidden) = there.store.any_proxy(id).unwrap().unwrap();
    assert!(is_hidden && !row.has_credentials);
    assert_eq!((row.protocol, row.detail), (ProxyProtocol::Socks5, None));
    assert_eq!(row.host.to_string(), cm_store::HIDDEN_PROXY_HOST);
    assert!(there.secrets.proxy_core(id).unwrap().is_none());
    let hidden = crate::hidden_proxy::read(&there.secrets, id).unwrap();
    assert!(hidden.credentials.is_none());
    assert_eq!(hidden.core, Some(fronted_node()));

    let exported = there.export().unwrap();
    assert_eq!(exported.schema, 5);
    exported.validate().unwrap();
    let archived = exported.proxy.unwrap();
    assert!(archived.hidden && archived.credentials.is_none());
    assert_eq!(archived.proxy.protocol, ProxyProtocol::Socks5);
    assert_eq!(archived.proxy.detail.as_deref(), Some("chained"));
    assert_eq!(archived.proxy.host.to_string(), "203.0.113.9");
    assert_eq!(archived.core.unwrap().as_str(), fronted_node().as_json());
}

#[test]
fn a_socks5_server_that_is_dialed_directly_travels_as_before() {
    let (source, mut copy) = manifest(archived_plain());
    copy.schema = 3;
    let there = import(&source, copy);
    let row = there.row();
    assert!(row.detail.is_none() && row.has_credentials);
    assert!(there.secrets.proxy_core(row.id).unwrap().is_none());
    assert!(saved_core(&there.secrets, &row).unwrap().is_none());

    let exported = there.export().unwrap();
    let schema = if exported.browser.is_some() { 3 } else { 2 };
    assert_eq!(exported.schema, schema);
    exported.validate().unwrap();
    let archived = exported.proxy.unwrap();
    assert!(archived.core.is_none() && archived.proxy.detail.is_none());
    assert_eq!(archived.credentials.unwrap().username, "user");

    // A stored front node that the record knows nothing of: neither side is believed.
    let node = fronted_node();
    there
        .secrets
        .set_proxy_core(row.id, node.as_json().as_bytes())
        .unwrap();
    let refusal = there.refusal();
    assert_eq!(refusal.param("reason"), Some("front_unclear"));
    assert_eq!(refusal.param("proxy"), Some("Route"));
}

/// Apps from before schema 5 take a SOCKS5 server behind a front node for a plain one.
#[test]
fn a_copy_that_lacks_the_front_node_never_leads_past_it() {
    let without_node = || ArchivedProxy {
        core: None,
        ..archived_fronted()
    };
    for schema in [2, 3] {
        let (source, mut copy) = manifest(without_node());
        copy.schema = schema;
        copy.browser = copy.browser.filter(|_| schema >= 3);
        let there = import(&source, copy);
        let row = there.row();
        assert_eq!(row.detail.as_deref(), Some("chained"), "schema {schema}");
        let error = saved_core(&there.secrets, &row).unwrap_err();
        for error in [error, there.refusal()] {
            assert_eq!(error.param("reason"), Some("front_unclear"));
            assert_eq!(error.param("proxy"), Some("Route"));
        }
    }

    // Nothing would keep the description of a hidden one, so the copy is refused.
    let mut hidden = without_node();
    hidden.hidden = true;
    let (_source, mut copy) = manifest(hidden);
    copy.schema = 3;
    assert!(is_invalid(&copy));
}
