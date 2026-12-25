//! Creating and opening settings backups against an in-process daemon with the simulated
//! runtime.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::os::unix::fs::MetadataExt;

use cm_model::{ProxyCredentials, Slot};
use cm_proto::method;
use cm_proto::{ErrorCode, NewProxy, PreferencesPatch};
use common::backup::{PASSWORD, create, create_with, decrypt, encrypt, inspect, rewrite};
use common::{TestDaemon, create_instance, project_dir, share};
use secrecy::ExposeSecret;
use serde_json::json;
use tempfile::TempDir;

async fn proxy_with_credentials(client: &cm_client::Client, name: &str) -> cm_model::ProxyId {
    client
        .call::<method::ProxyCreate>(NewProxy {
            name: name.into(),
            host: "proxy.example.com".into(),
            port: 1080,
            link: None,
            credentials: Some(ProxyCredentials {
                username: "proxy-user".into(),
                password: "proxy-password-5150".into(),
            }),
            front: None,
        })
        .await
        .unwrap()
        .id
}

#[tokio::test]
async fn backups_are_age_files_holding_the_settings() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let tokyo = proxy_with_credentials(&client, "tokyo").await;
    let work = create_instance(&client, "Work", Some(tokyo)).await.instance;
    let project = project_dir();
    share(&client, project.path(), work.id).await;
    client
        .call::<method::PrefsUpdate>(PreferencesPatch {
            idle_stop_minutes: Some(45),
            ..PreferencesPatch::default()
        })
        .await
        .unwrap();

    let files = TempDir::new().unwrap();
    let path = files.path().join("settings.cmbackup");
    let created = create(&client, &path).await.unwrap();
    assert_eq!(created.path, path.to_str().unwrap());
    let summary = created.summary;
    assert_eq!(summary.accounts.len(), 1);
    assert_eq!(summary.accounts[0].name.as_str(), "Work");
    assert_eq!(summary.accounts[0].slot, Slot::FIRST);
    assert_eq!(
        summary.accounts[0].proxy_name.as_ref().unwrap().as_str(),
        "tokyo"
    );
    assert_eq!((summary.proxies, summary.folders), (1, 1));
    assert!(summary.has_credentials);
    assert_eq!(summary.app_version, cm_proto::VERSION);
    assert_eq!(std::fs::metadata(&path).unwrap().mode() & 0o777, 0o600);

    // Anyone with the password can read it with age itself.
    let contents = decrypt(&path, PASSWORD);
    assert_eq!(contents["format"], "cm-backup");
    assert_eq!(contents["version"], 1);
    assert_eq!(contents["nextSlot"], 2);
    assert_eq!(contents["instances"][0]["id"], json!(work.id));
    assert_eq!(
        contents["proxies"][0]["credentials"],
        json!({"username": "proxy-user", "password": "proxy-password-5150"})
    );
    assert_eq!(contents["preferences"]["idleStopMinutes"], 45);
    assert!(contents["preferences"].get("shortcuts").is_none());
    let raw = std::fs::read(&path).unwrap();
    let leaks = |needle: &[u8]| raw.windows(needle.len()).any(|window| window == needle);
    assert!(!leaks(b"proxy-password-5150") && !leaks(b"Work"));

    assert_eq!(inspect(&client, &path, PASSWORD).await.unwrap(), summary);
    daemon.stop().await;
}

#[tokio::test]
async fn files_are_never_replaced_without_asking() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let files = TempDir::new().unwrap();
    let path = files.path().join("settings.cmbackup");
    std::fs::write(&path, "someone else's file").unwrap();

    let error = create(&client, &path).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::BackupFileExists);
    assert_eq!(error.param("path"), path.to_str());
    assert_eq!(std::fs::read(&path).unwrap(), b"someone else's file");

    create_with(&client, &path, PASSWORD, true).await.unwrap();
    assert_eq!(std::fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
    assert_eq!(decrypt(&path, PASSWORD)["format"], "cm-backup");
    let names: Vec<_> = std::fs::read_dir(files.path()).unwrap().collect();
    assert_eq!(names.len(), 1, "no temporary file is left behind");

    let missing = files.path().join("no such folder/settings.cmbackup");
    let error = create(&client, &missing).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    let error = create_with(
        &client,
        std::path::Path::new("relative.cmbackup"),
        PASSWORD,
        false,
    )
    .await
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    daemon.stop().await;
}

#[tokio::test]
async fn passwords_need_twelve_characters() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let files = TempDir::new().unwrap();
    let path = files.path().join("settings.cmbackup");
    let error = create_with(&client, &path, "eleven char", false)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::BackupPasswordTooShort);
    assert_eq!(error.param("min"), Some("12"));
    assert!(!path.exists());
    create_with(&client, &path, "twelve chars", false)
        .await
        .unwrap();
    daemon.stop().await;
}

#[tokio::test]
async fn wrong_passwords_and_damaged_files_are_told_apart() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    proxy_with_credentials(&client, "tokyo").await;
    let files = TempDir::new().unwrap();
    let path = files.path().join("settings.cmbackup");
    create(&client, &path).await.unwrap();
    let sealed = std::fs::read(&path).unwrap();

    let error = inspect(&client, &path, "not the right password")
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::BackupWrongPassword);

    let damaged = files.path().join("damaged.cmbackup");
    let damages: Vec<(&str, Vec<u8>)> = vec![
        ("cut in half", sealed[..sealed.len() / 2].to_vec()),
        ("last byte changed", {
            let mut bytes = sealed.clone();
            *bytes.last_mut().unwrap() ^= 0x55;
            bytes
        }),
        ("not age at all", b"{\"format\":\"cm-backup\"}".to_vec()),
        ("empty", Vec::new()),
    ];
    for (what, bytes) in damages {
        std::fs::write(&damaged, bytes).unwrap();
        let error = inspect(&client, &damaged, PASSWORD).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::BackupCorrupt, "{what}");
    }

    let large = std::fs::File::create(&damaged).unwrap();
    large.set_len(16 * 1024 * 1024 + 1).unwrap();
    let error = inspect(&client, &damaged, PASSWORD).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::BackupCorrupt, "too large");

    let error = inspect(&client, files.path(), PASSWORD).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::BackupCorrupt, "a folder");
    let error = inspect(&client, &files.path().join("missing"), PASSWORD)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    daemon.stop().await;
}

#[tokio::test]
async fn backups_from_newer_versions_or_other_formats_are_refused() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let files = TempDir::new().unwrap();
    let path = files.path().join("settings.cmbackup");
    create(&client, &path).await.unwrap();

    rewrite(&path, |contents| contents["version"] = json!(6));
    let error = inspect(&client, &path, PASSWORD).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::BackupUnsupportedVersion);
    let error = common::backup::restore(&client, &path).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::BackupUnsupportedVersion);

    encrypt(
        &path,
        &json!({"format": "other-app", "version": 1}),
        PASSWORD,
    );
    let error = inspect(&client, &path, PASSWORD).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::BackupUnsupportedVersion);

    encrypt(
        &path,
        &json!({"format": "cm-backup", "version": 1}),
        PASSWORD,
    );
    let error = inspect(&client, &path, PASSWORD).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::BackupCorrupt, "fields are missing");
    daemon.stop().await;
}

const TROJAN: &str = "trojan://trojan-secret-pass@node.example.com:443?sni=node.example.com#Tokyo";
const VLESS: &str = "vless://b831381d-6324-4d53-ad4f-8cda48b30811@vless.example.com:443\
    ?encryption=none&security=tls&sni=vless.example.com";
/// A SOCKS5 server behind a front node.
const FRONTED: &str = r#"{"outbounds":[
  {"tag":"exit","protocol":"socks","settings":{"address":"203.0.113.9","port":1080,
    "user":"static-user","pass":"static-secret-pass"},
    "streamSettings":{"sockopt":{"dialerProxy":"front"}}},
  {"tag":"front","protocol":"shadowsocks","settings":{"address":"front.example.com",
    "port":8388,"method":"aes-256-gcm","password":"front-secret-pass"}}]}"#;

async fn by_link(client: &cm_client::Client, name: &str, link: &str) -> cm_model::Proxy {
    client
        .call::<method::ProxyCreate>(NewProxy {
            name: name.into(),
            host: String::new(),
            port: 0,
            credentials: None,
            link: Some(link.into()),
            front: None,
        })
        .await
        .unwrap()
}

async fn relink(client: &cm_client::Client, id: cm_model::ProxyId, link: &str) {
    client
        .call::<method::ProxyUpdate>(cm_proto::UpdateProxy {
            id,
            patch: cm_proto::ProxyPatch {
                link: Some(link.into()),
                ..cm_proto::ProxyPatch::default()
            },
            credentials: cm_proto::CredentialsChange::Keep,
            front: cm_proto::FrontChange::Keep,
        })
        .await
        .unwrap();
}

fn core_of(daemon: &TestDaemon, id: cm_model::ProxyId) -> Option<String> {
    use cm_platform::SecretStore;
    daemon
        .secrets
        .proxy_core(id)
        .unwrap()
        .map(|json| String::from_utf8(json.to_vec()).unwrap())
}

#[tokio::test]
async fn a_node_that_may_not_run_is_named_instead_of_backed_up() {
    use cm_platform::SecretStore;
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let osaka = by_link(&client, "osaka", TROJAN).await;
    let network = r#""network":"raw""#;
    let marked = format!(r#"{network},"SockOpt":{{"MARK":1}}"#);
    let node = core_of(&daemon, osaka.id).unwrap();
    let node = node.replacen(network, &marked, 1);
    daemon
        .secrets
        .set_proxy_core(osaka.id, node.as_bytes())
        .unwrap();

    let files = TempDir::new().unwrap();
    let path = files.path().join("settings.cmbackup");
    let error = create(&client, &path).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::ProxyLinkInvalid);
    assert_eq!(error.param("proxy"), Some("osaka"));
    assert_eq!(error.param("setting"), Some("mark"));
    assert!(!path.exists());
    daemon.stop().await;
}

#[tokio::test]
async fn nodes_are_backed_up_as_version_2_and_restored_with_their_secret() {
    use cm_platform::SecretStore;
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let osaka = by_link(&client, "osaka", TROJAN).await;
    let tokyo = proxy_with_credentials(&client, "tokyo").await;
    let node = core_of(&daemon, osaka.id).unwrap();

    let files = TempDir::new().unwrap();
    let path = files.path().join("settings.cmbackup");
    create(&client, &path).await.unwrap();
    let contents = decrypt(&path, PASSWORD);
    assert_eq!(
        contents["version"], 2,
        "older Apps refuse it rather than misread it"
    );
    let saved = contents["proxies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|proxy| proxy["name"] == "osaka")
        .unwrap();
    assert_eq!(saved["protocol"], "trojan");
    assert_eq!(saved["core"], json!(node));
    let raw = std::fs::read(&path).unwrap();
    assert!(
        !raw.windows(18)
            .any(|window| window == b"trojan-secret-pass")
    );

    // Each proxy changes kind; the restore puts both back with only the secret each needs.
    relink(
        &client,
        osaka.id,
        "socks5://later-user:later-pass@127.0.0.1:1080",
    )
    .await;
    relink(&client, tokyo, VLESS).await;
    common::backup::restore(&client, &path).await.unwrap();
    let proxies = client.call::<method::ProxyList>(()).await.unwrap();
    let restored = proxies.iter().find(|proxy| proxy.id == osaka.id).unwrap();
    assert_eq!(restored.protocol, cm_model::ProxyProtocol::Trojan);
    assert_eq!(restored.detail, osaka.detail);
    assert!(!restored.has_credentials);
    assert_eq!(core_of(&daemon, osaka.id).unwrap(), node);
    assert!(
        daemon
            .secrets
            .proxy_credentials(osaka.id)
            .unwrap()
            .is_none()
    );
    let socks = proxies.iter().find(|proxy| proxy.id == tokyo).unwrap();
    assert_eq!(socks.protocol, cm_model::ProxyProtocol::Socks5);
    assert!(socks.has_credentials && socks.detail.is_none());
    assert!(core_of(&daemon, tokyo).is_none());
    assert_eq!(
        daemon
            .secrets
            .proxy_credentials(tokyo)
            .unwrap()
            .unwrap()
            .username,
        "proxy-user"
    );

    // Another computer gets the node too.
    let elsewhere = TestDaemon::start().await;
    let other = elsewhere.client().await;
    common::backup::restore(&other, &path).await.unwrap();
    let copied = other.call::<method::ProxyList>(()).await.unwrap();
    assert_eq!(copied.len(), 2);
    assert_eq!(core_of(&elsewhere, osaka.id).unwrap(), node);
    elsewhere.stop().await;
    daemon.stop().await;
}

async fn proxy_by_id(client: &cm_client::Client, id: cm_model::ProxyId) -> cm_model::Proxy {
    let proxies = client.call::<method::ProxyList>(()).await.unwrap();
    proxies.into_iter().find(|proxy| proxy.id == id).unwrap()
}

#[tokio::test]
async fn a_front_node_is_backed_up_as_version_3_and_restored_with_its_proxy() {
    use cm_platform::SecretStore;
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let fixed = by_link(&client, "static", FRONTED).await;
    assert_eq!(fixed.protocol, cm_model::ProxyProtocol::Socks5);
    assert_eq!(fixed.detail.as_deref(), Some("chained"));
    let tokyo = proxy_with_credentials(&client, "tokyo").await;
    let node = core_of(&daemon, fixed.id).unwrap();

    let files = TempDir::new().unwrap();
    let path = files.path().join("settings.cmbackup");
    create(&client, &path).await.unwrap();
    let contents = decrypt(&path, PASSWORD);
    assert_eq!(
        contents["version"], 3,
        "older Apps refuse it rather than dial the server directly"
    );
    let saved = contents["proxies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|proxy| proxy["name"] == "static")
        .unwrap();
    assert_eq!(saved["detail"], "chained");
    assert_eq!(saved["core"], json!(node));

    // Each proxy changes kind; the restore puts both back with only the secret each needs.
    let direct = "socks5://later-user:later-pass@127.0.0.1:1080";
    relink(&client, fixed.id, direct).await;
    assert!(core_of(&daemon, fixed.id).is_none());
    relink(&client, tokyo, FRONTED).await;
    common::backup::restore(&client, &path).await.unwrap();
    let restored = proxy_by_id(&client, fixed.id).await;
    assert_eq!(restored.protocol, fixed.protocol);
    assert_eq!(restored.detail, fixed.detail);
    assert_eq!(restored.host.to_string(), "203.0.113.9");
    assert_eq!(restored.port.get(), 1080);
    assert!(!restored.has_credentials);
    assert_eq!(core_of(&daemon, fixed.id).unwrap(), node);
    let credentials = daemon.secrets.proxy_credentials(fixed.id).unwrap();
    assert!(credentials.is_none());
    let plain = proxy_by_id(&client, tokyo).await;
    assert!(plain.has_credentials && plain.detail.is_none());
    assert!(core_of(&daemon, tokyo).is_none());

    // Another computer gets the front node too.
    let elsewhere = TestDaemon::start().await;
    let other = elsewhere.client().await;
    common::backup::restore(&other, &path).await.unwrap();
    assert_eq!(proxy_by_id(&other, fixed.id).await.detail, fixed.detail);
    assert_eq!(core_of(&elsewhere, fixed.id).unwrap(), node);
    elsewhere.stop().await;
    daemon.stop().await;
}

#[tokio::test]
async fn a_proxy_in_doubt_about_its_front_node_is_named_instead_of_backed_up() {
    use cm_platform::SecretStore;
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let fixed = by_link(&client, "static", FRONTED).await;
    let tokyo = proxy_with_credentials(&client, "tokyo").await;
    let node = core_of(&daemon, fixed.id).unwrap();
    let files = TempDir::new().unwrap();
    let path = files.path().join("settings.cmbackup");

    // The record says there is a front node, and none is stored.
    daemon.secrets.delete_proxy_core(fixed.id).unwrap();
    let error = create(&client, &path).await.unwrap_err();
    assert_eq!(error.param("reason"), Some("front_unclear"));
    assert_eq!(error.param("proxy"), Some("static"));
    daemon
        .secrets
        .set_proxy_core(fixed.id, node.as_bytes())
        .unwrap();

    // One is stored, and the record says nothing of it.
    daemon
        .secrets
        .set_proxy_core(tokyo, node.as_bytes())
        .unwrap();
    let error = create(&client, &path).await.unwrap_err();
    assert_eq!(error.param("reason"), Some("front_unclear"));
    assert_eq!(error.param("proxy"), Some("tokyo"));
    assert!(!path.exists());
    daemon.stop().await;
}

/// `static`, which goes through `tokyo` first, and `tokyo`; each has a password of its own.
async fn static_behind_tokyo(client: &cm_client::Client) -> [cm_model::ProxyId; 2] {
    let tokyo = proxy_with_credentials(client, "tokyo").await;
    let fixed = client
        .call::<method::ProxyCreate>(NewProxy {
            name: "static".into(),
            host: "203.0.113.9".into(),
            port: 1080,
            link: None,
            credentials: Some(ProxyCredentials {
                username: "static-user".into(),
                password: "static-password-6021".into(),
            }),
            front: Some(tokyo),
        })
        .await
        .unwrap();
    [fixed.id, tokyo]
}

#[tokio::test]
async fn a_proxy_and_the_one_it_goes_through_are_backed_up_as_version_4() {
    use cm_platform::SecretStore;
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let [fixed, tokyo] = static_behind_tokyo(&client).await;
    let files = TempDir::new().unwrap();
    let path = files.path().join("settings.cmbackup");
    create(&client, &path).await.unwrap();
    let contents = decrypt(&path, PASSWORD);
    assert_eq!(
        contents["version"], 4,
        "older Apps refuse it rather than dial the server directly"
    );
    let proxies = &contents["proxies"];
    assert_eq!(proxies[0]["id"], json!(fixed));
    assert_eq!(proxies[0]["front"], json!(tokyo));
    assert!(proxies[1].get("front").is_none());

    // Here it is dialed directly by now; another computer has neither of the two.
    client
        .call::<method::ProxyUpdate>(cm_proto::UpdateProxy {
            id: fixed,
            patch: cm_proto::ProxyPatch::default(),
            credentials: cm_proto::CredentialsChange::Clear,
            front: cm_proto::FrontChange::Clear,
        })
        .await
        .unwrap();
    assert!(proxy_by_id(&client, fixed).await.front_id.is_none());
    let elsewhere = TestDaemon::start().await;
    let other = elsewhere.client().await;
    for (secrets, client) in [(&daemon.secrets, &client), (&elsewhere.secrets, &other)] {
        common::backup::restore(client, &path).await.unwrap();
        for (id, front, password) in [
            (fixed, Some(tokyo), "static-password-6021"),
            (tokyo, None, "proxy-password-5150"),
        ] {
            assert_eq!(proxy_by_id(client, id).await.front_id, front);
            let stored = secrets.proxy_credentials(id).unwrap().unwrap();
            assert_eq!(stored.password.expose_secret(), password);
        }
    }
    elsewhere.stop().await;
    daemon.stop().await;
}

#[tokio::test]
async fn a_backup_with_a_route_that_leads_nowhere_is_refused_whole() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let [fixed, tokyo] = static_behind_tokyo(&client).await;
    let files = TempDir::new().unwrap();
    let path = files.path().join("settings.cmbackup");
    create(&client, &path).await.unwrap();
    let complete = std::fs::read(&path).unwrap();

    let elsewhere = TestDaemon::start().await;
    let other = elsewhere.client().await;
    for (case, version, proxy, front) in [
        ("a stranger", 4, 0_usize, cm_model::ProxyId::generate()),
        ("itself", 4, 0, fixed),
        ("round in a circle", 4, 1, fixed),
        ("a version without routes", 3, 0, tokyo),
    ] {
        std::fs::write(&path, &complete).unwrap();
        rewrite(&path, |contents| {
            contents["version"] = json!(version);
            contents["proxies"][proxy]["front"] = json!(front);
        });
        let error = inspect(&other, &path, PASSWORD).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::BackupCorrupt, "{case}");
        let error = common::backup::restore(&other, &path).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::BackupCorrupt, "{case}");
        let proxies = other.call::<method::ProxyList>(()).await.unwrap();
        assert!(proxies.is_empty(), "{case}");
    }
    elsewhere.stop().await;
    daemon.stop().await;
}
