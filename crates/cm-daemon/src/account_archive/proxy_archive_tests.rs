//! Account copies whose proxy is not SOCKS5: schema 4, the node inside the proxy record, what
//! older Apps make of it, and importing and exporting one.

use std::num::NonZeroU16;

use cm_model::{Host, Proxy, ProxyCredentials, ProxyId, ProxyName, ProxyProtocol};
use cm_platform::{MemoryStore, SecretStore};
use cm_proto::{ApiError, ErrorCode};
use jiff::Timestamp;
use serde::Deserialize;
use zeroize::Zeroizing;

use super::browser_metadata::{
    ArchivedBrowser, CHROMIUM_MAJOR, ENCRYPTION_VERSION, FINGERPRINT_VERSION,
    PROFILE_FORMAT_VERSION,
};
use super::error::ArchiveError;
use super::format::{ArchivedCore, ArchivedProxy, Manifest};
use super::{commit, configuration, tests};

const TROJAN: &str = "trojan://trojan-secret-pass@node.example.com:443?sni=node.example.com#Tokyo";

/// The node of a share link or of pasted Xray JSON.
pub(super) fn node_of(link: &str) -> cm_proxy_link::CoreSpec {
    match cm_proxy_link::parse(link).unwrap().secret {
        cm_proxy_link::LinkSecret::Core(spec) => spec,
        cm_proxy_link::LinkSecret::Socks(_) => panic!("expected a node"),
    }
}

fn node() -> cm_proxy_link::CoreSpec {
    node_of(TROJAN)
}

pub(super) fn record(protocol: ProxyProtocol, has_credentials: bool) -> Proxy {
    Proxy {
        id: ProxyId::generate(),
        name: ProxyName::parse("Route").unwrap(),
        host: Host::parse("node.example.com").unwrap(),
        port: NonZeroU16::new(443).unwrap(),
        has_credentials,
        protocol,
        detail: node().summary().detail.clone(),
        front_id: None,
        created_at: Timestamp::now(),
        updated_at: Timestamp::now(),
    }
}

pub(super) fn archived_node() -> ArchivedProxy {
    ArchivedProxy {
        proxy: record(ProxyProtocol::Trojan, false),
        credentials: None,
        core: Some(ArchivedCore::new(node().as_json())),
        hidden: false,
    }
}

/// A schema 4 copy of an account whose proxy is a node, with a browser as on this platform.
pub(super) fn manifest(proxy: ArchivedProxy) -> (tempfile::TempDir, Manifest) {
    let (source, mut manifest) = tests::fixture();
    manifest.schema = 4;
    manifest
        .entries
        .retain(|entry| !entry.path.starts_with("vm/"));
    manifest.browser = Some(ArchivedBrowser {
        seed: Zeroizing::new([71; 32]),
        algorithm_version: FINGERPRINT_VERSION,
        encryption_version: ENCRYPTION_VERSION,
        key: Zeroizing::new([19; 32]),
        profile_present: false,
        profile_format_version: PROFILE_FORMAT_VERSION,
        chromium_major: CHROMIUM_MAJOR,
    });
    manifest.instance.proxy_id = Some(proxy.proxy.id);
    manifest.proxy = Some(proxy);
    (source, manifest)
}

pub(super) fn is_invalid(manifest: &Manifest) -> bool {
    matches!(manifest.validate(), Err(ArchiveError::Invalid(_)))
}

/// How Apps before schema 4 read the archived proxy.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code, reason = "only decoded")]
struct OlderArchivedProxy {
    proxy: Proxy,
    credentials: Option<ProxyCredentials>,
    #[serde(default)]
    hidden: bool,
}

#[test]
fn a_node_travels_inside_the_proxy_record_and_older_apps_refuse_it_by_schema() {
    let (_source, manifest) = manifest(archived_node());
    manifest.validate().unwrap();
    let json = serde_json::to_value(&manifest).unwrap();
    assert_eq!(json["schema"], 4);
    let archived = &json["proxy"];
    assert_eq!(archived["proxy"]["protocol"], "trojan");
    assert_eq!(archived["proxy"]["core"], node().as_json());
    assert!(archived["credentials"].is_null());
    assert!(
        archived.get("core").is_none(),
        "nothing new beside the record"
    );

    let decoded: Manifest = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(
        decoded
            .proxy
            .as_ref()
            .unwrap()
            .core
            .as_ref()
            .unwrap()
            .as_str(),
        node().as_json()
    );
    decoded.validate().unwrap();

    // An older App reads the record leniently, so it gets as far as the schema, which it
    // refuses as unsupported rather than calling the copy damaged.
    let older: OlderArchivedProxy = serde_json::from_value(archived.clone()).unwrap();
    assert_eq!(older.proxy.host.to_string(), "node.example.com");
    assert!(!matches!(decoded.schema, 1..=3));
}

#[test]
fn the_schema_and_the_proxy_agree() {
    let (_source, mut copy) = manifest(archived_node());
    copy.schema = 3;
    assert!(is_invalid(&copy), "a node needs schema 4");

    let socks = ArchivedProxy {
        proxy: Proxy {
            detail: None,
            ..record(ProxyProtocol::Socks5, false)
        },
        credentials: None,
        core: None,
        hidden: false,
    };
    let (_source, copy) = manifest(socks);
    assert!(is_invalid(&copy), "schema 4 is only for nodes");

    let (_source, mut copy) = manifest(archived_node());
    copy.proxy = None;
    copy.instance.proxy_id = None;
    assert!(is_invalid(&copy));

    let mut with_credentials = archived_node();
    with_credentials.proxy.has_credentials = true;
    with_credentials.credentials = Some(ProxyCredentials {
        username: "user".into(),
        password: "pass".into(),
    });
    assert!(is_invalid(&manifest(with_credentials).1));

    let mut mismatched = archived_node();
    mismatched.proxy.protocol = ProxyProtocol::Vless;
    assert!(is_invalid(&manifest(mismatched).1));

    let mut broken = archived_node();
    broken.core = Some(ArchivedCore::new(
        r#"{"outbounds":[{"protocol":"freedom","tag":"proxy"}]}"#,
    ));
    assert!(is_invalid(&manifest(broken).1));

    let mut missing = archived_node();
    missing.core = None;
    assert!(is_invalid(&manifest(missing).1));

    let mut long_detail = archived_node();
    long_detail.proxy.detail = Some("TLS\nWebSocket".into());
    assert!(is_invalid(&manifest(long_detail).1));
}

#[test]
fn an_imported_node_is_an_ordinary_proxy_and_exported_again_as_schema_4() {
    let (source, manifest) = manifest(archived_node());
    let data = tempfile::tempdir().unwrap();
    let instances = data.path().join("instances");
    cm_platform::create_private_dir(&instances).unwrap();
    let mut store = cm_store::Store::open(&data.path().join("state.db")).unwrap();
    let secrets = MemoryStore::new();
    let stage = tests::extracted_stage(source.path(), &manifest, data.path());
    let applied = commit::apply(&mut store, &secrets, &instances, stage, manifest).unwrap();
    let id = applied.instance.proxy_id.unwrap();

    let row = store.proxy(id).unwrap().unwrap();
    assert_eq!(applied.proxy.as_ref(), Some(&row));
    assert!(!row.has_credentials);
    assert_eq!(row.protocol, ProxyProtocol::Trojan);
    assert_eq!(row.detail, node().summary().detail.clone());
    assert_eq!(row.host.to_string(), "node.example.com");
    assert_eq!(
        secrets.proxy_core(id).unwrap().unwrap().as_slice(),
        node().as_json().as_bytes()
    );
    assert!(secrets.hidden_proxy(id).unwrap().is_none());

    let exported = configuration::collect(&store, &secrets, applied.instance.id).unwrap();
    assert_eq!(exported.schema, 4);
    let archived = exported.proxy.as_ref().unwrap();
    assert!(!archived.hidden && archived.credentials.is_none());
    assert_eq!(archived.proxy.protocol, ProxyProtocol::Trojan);
    assert_eq!(archived.core.as_ref().unwrap().as_str(), node().as_json());
    exported.validate().unwrap();
}

#[test]
fn a_node_hidden_where_it_was_copied_stays_hidden_and_exports_as_hidden() {
    let mut hidden_node = archived_node();
    hidden_node.hidden = true;
    let (source, manifest) = manifest(hidden_node);
    let data = tempfile::tempdir().unwrap();
    let instances = data.path().join("instances");
    cm_platform::create_private_dir(&instances).unwrap();
    let mut store = cm_store::Store::open(&data.path().join("state.db")).unwrap();
    let secrets = MemoryStore::new();
    let stage = tests::extracted_stage(source.path(), &manifest, data.path());
    let applied = commit::apply(&mut store, &secrets, &instances, stage, manifest).unwrap();
    let id = applied.instance.proxy_id.unwrap();
    assert!(applied.proxy.is_none());

    let (row, is_hidden) = store.any_proxy(id).unwrap().unwrap();
    assert!(is_hidden && !row.has_credentials);
    assert_eq!((row.protocol, row.detail), (ProxyProtocol::Socks5, None));
    assert_eq!(row.host.to_string(), cm_store::HIDDEN_PROXY_HOST);
    let hidden = crate::hidden_proxy::read(&secrets, id).unwrap();
    assert_eq!(hidden.protocol(), ProxyProtocol::Trojan);
    assert_eq!(hidden.core.unwrap().as_json(), node().as_json());
    assert!(
        secrets.proxy_core(id).unwrap().is_none(),
        "a hidden node lives in its blob"
    );

    let exported = configuration::collect(&store, &secrets, applied.instance.id).unwrap();
    assert_eq!(exported.schema, 4);
    let archived = exported.proxy.as_ref().unwrap();
    assert!(archived.hidden && archived.credentials.is_none());
    assert_eq!(archived.proxy.protocol, ProxyProtocol::Trojan);
    assert_eq!(archived.proxy.host.to_string(), "node.example.com");
    assert_eq!(archived.core.as_ref().unwrap().as_str(), node().as_json());
    exported.validate().unwrap();
}

#[test]
fn a_saved_node_is_exported_with_its_secret() {
    let mut store = cm_store::Store::open_in_memory().unwrap();
    let secrets = MemoryStore::new();
    let proxy = record(ProxyProtocol::Trojan, false);
    store.create_proxy(&proxy).unwrap();
    let account = store
        .create_instance(cm_store::NewInstanceRecord {
            id: cm_model::InstanceId::generate(),
            name: cm_model::InstanceName::parse("Work").unwrap(),
            color: None,
            proxy_id: Some(proxy.id),
            environment: cm_model::Environment {
                timezone: cm_model::Timezone::utc(),
                locale: cm_model::Locale::parse(cm_model::Locale::DEFAULT).unwrap(),
            },
            resources: cm_model::Resources::DEFAULT,
            hardware: cm_model::HardwareProfile::default(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            disk_location: None,
            has_claude: true,
            has_codex: false,
            created_at: Timestamp::now(),
        })
        .unwrap();
    let refusal = |secrets: &MemoryStore| {
        let refused = configuration::collect(&store, secrets, account.id).err();
        ApiError::from(refused.unwrap())
    };
    let error = refusal(&secrets);
    assert_eq!(
        error.code,
        ErrorCode::KeychainFailed,
        "a node without its secret is not exported"
    );

    let network = r#""network":"raw""#;
    let marked = format!(r#"{network},"SockOpt":{{"MARK":1}}"#);
    let json = node().as_json().replacen(network, &marked, 1);
    secrets.set_proxy_core(proxy.id, json.as_bytes()).unwrap();
    let error = refusal(&secrets);
    assert_eq!(error.code, ErrorCode::ProxyLinkInvalid);
    assert_eq!(error.param("setting"), Some("mark"), "what to take out");

    secrets
        .set_proxy_core(proxy.id, node().as_json().as_bytes())
        .unwrap();
    let exported = configuration::collect(&store, &secrets, account.id).unwrap();
    assert_eq!(exported.schema, 4);
    let archived = exported.proxy.unwrap();
    assert!(!archived.hidden);
    assert_eq!(archived.proxy.protocol, ProxyProtocol::Trojan);
    assert_eq!(archived.core.unwrap().as_str(), node().as_json());
}
