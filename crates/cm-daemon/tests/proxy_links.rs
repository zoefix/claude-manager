//! Proxies defined by a share link or Xray JSON through the daemon's API: what is stored
//! (the record keeps protocol, server and a secret-free detail; the node goes to the secret
//! store as `proxy-core:<id>`), replacing one kind of definition with the other, removing one,
//! and SOCKS5 servers behind a front node, which are never dialed without it. Nothing here
//! starts Xray.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::atomic::Ordering;

use cm_client::Client;
use cm_instance::testing::MockSocks;
use cm_model::{Proxy, ProxyCredentials, ProxyId, ProxyProtocol};
use cm_platform::SecretStore;
use cm_proto::{
    ApiError, CredentialsChange, ErrorCode, FrontChange, NewProxy, ProxyLink, ProxyPatch,
    ProxyTarget, UpdateProxy, method,
};
use common::TestDaemon;
use common::secrets::Faults;
use secrecy::ExposeSecret;
use serde_json::{Value, json};

const UUID: &str = "b831381d-6324-4d53-ad4f-8cda48b30811";
const TROJAN: &str = "trojan://trojan-secret-pass@node.example.com:443?sni=node.example.com#Tokyo";

fn vless() -> String {
    format!(
        "vless://{UUID}@vless.example.com:8443?encryption=none&security=tls\
         &sni=vless.example.com&type=ws&path=%2Fws&host=cdn.example.com#Osaka"
    )
}

fn by_link(name: &str, link: &str) -> NewProxy {
    NewProxy {
        name: name.into(),
        host: String::new(),
        port: 0,
        credentials: None,
        link: Some(link.into()),
        front: None,
    }
}

fn link_patch(link: &str) -> UpdateProxy {
    UpdateProxy {
        id: cm_model::ProxyId::generate(),
        patch: ProxyPatch {
            link: Some(link.into()),
            ..ProxyPatch::default()
        },
        credentials: CredentialsChange::Keep,
        front: FrontChange::Keep,
    }
}

/// What of [`chain`] only the secret store may hold.
const CHAIN_SECRETS: [&str; 4] = [
    "exit-user",
    "exit-pass",
    "front.example.com",
    "front-secret-pass",
];

/// A static IP sold as a SOCKS5 server, behind a front node that kept the tag its client gave
/// it.
fn chain() -> Value {
    json!({ "outbounds": [
        {
            "tag": "static-ip",
            "protocol": "socks",
            "settings": {
                "address": "203.0.113.10", "port": 1080, "user": "exit-user", "pass": "exit-pass",
            },
            "streamSettings": { "sockopt": { "dialerProxy": "proxy" } },
        },
        {
            "tag": "proxy",
            "protocol": "shadowsocks",
            "settings": {
                "address": "front.example.com", "port": 8388,
                "method": "aes-256-gcm", "password": "front-secret-pass",
            },
        },
    ] })
}

fn rename(name: &str) -> ProxyPatch {
    ProxyPatch {
        name: Some(name.into()),
        ..ProxyPatch::default()
    }
}

fn to_port(port: u16) -> ProxyPatch {
    ProxyPatch {
        port: Some(port),
        ..ProxyPatch::default()
    }
}

async fn create(client: &Client, name: &str, link: &str) -> Proxy {
    client
        .call::<method::ProxyCreate>(by_link(name, link))
        .await
        .unwrap()
}

async fn update(
    client: &Client,
    id: ProxyId,
    patch: ProxyPatch,
    credentials: CredentialsChange,
) -> Result<Proxy, ApiError> {
    client
        .call::<method::ProxyUpdate>(UpdateProxy {
            id,
            patch,
            credentials,
            front: FrontChange::Keep,
        })
        .await
}

async fn relink(client: &Client, id: ProxyId, link: &str) -> Proxy {
    update(client, id, link_patch(link).patch, CredentialsChange::Keep)
        .await
        .unwrap()
}

/// The user name and password stored for a SOCKS5 proxy.
fn stored_account(daemon: &TestDaemon, id: ProxyId) -> Option<String> {
    let stored = daemon.secrets.proxy_credentials(id).unwrap()?;
    let password = stored.password.expose_secret();
    Some(format!("{}:{password}", stored.username))
}

fn stored_core(daemon: &TestDaemon, id: ProxyId) -> Option<String> {
    daemon
        .secrets
        .proxy_core(id)
        .unwrap()
        .map(|json| String::from_utf8(json.to_vec()).unwrap())
}

#[tokio::test]
async fn a_link_defines_the_whole_proxy_and_its_node_stays_secret() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let preview = client
        .call::<method::ProxyParseLink>(ProxyLink { link: vless() })
        .await
        .unwrap();
    let proxy = client
        .call::<method::ProxyCreate>(by_link("Osaka", &vless()))
        .await
        .unwrap();
    assert_eq!(proxy.protocol, ProxyProtocol::Vless);
    assert_eq!(proxy.host.to_string(), "vless.example.com");
    assert_eq!(proxy.port.get(), 8443);
    assert_eq!(proxy.detail, preview.detail);
    assert!(proxy.detail.is_some());
    assert!(
        !proxy.has_credentials,
        "a node's secrets are not SOCKS5 credentials"
    );
    let listed = client.call::<method::ProxyList>(()).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(
        (listed[0].id, listed[0].protocol, &listed[0].detail),
        (proxy.id, ProxyProtocol::Vless, &proxy.detail),
        "the record keeps what was saved"
    );
    let shown = serde_json::to_string(&proxy).unwrap();
    assert!(!shown.contains(UUID) && !shown.contains("/ws"), "{shown}");

    let core = stored_core(&daemon, proxy.id).unwrap();
    assert!(core.contains(UUID));
    assert!(
        daemon
            .secrets
            .proxy_credentials(proxy.id)
            .unwrap()
            .is_none()
    );

    // A SOCKS5 link is dialed by the gateway itself, as before.
    let socks = client
        .call::<method::ProxyCreate>(by_link(
            "Tokyo",
            "socks5://link-user:link-pass@127.0.0.1:1080",
        ))
        .await
        .unwrap();
    assert_eq!(socks.protocol, ProxyProtocol::Socks5);
    assert!(socks.has_credentials && socks.detail.is_none());
    assert_eq!(
        daemon
            .secrets
            .proxy_credentials(socks.id)
            .unwrap()
            .unwrap()
            .username,
        "link-user"
    );
    assert!(stored_core(&daemon, socks.id).is_none());
}

#[tokio::test]
async fn previews_say_when_a_node_sends_its_secrets_without_tls() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let preview = |link: &str| {
        let client = &client;
        let link = link.to_owned();
        async move {
            client
                .call::<method::ProxyParseLink>(ProxyLink { link })
                .await
                .unwrap()
        }
    };
    let checked = preview(TROJAN).await;
    assert_eq!(checked.protocol, ProxyProtocol::Trojan);
    assert!(!checked.insecure && !checked.has_credentials);
    // Only a node on this computer or the local network may go without TLS.
    let plain = preview(&format!(
        "vless://{UUID}@192.168.1.20:8080?encryption=none&security=none"
    ))
    .await;
    assert_eq!(plain.protocol, ProxyProtocol::Vless);
    assert!(plain.insecure);
    let socks = preview("socks5://u:p@127.0.0.1:1080").await;
    assert!(socks.has_credentials && !socks.insecure);
}

#[tokio::test]
async fn a_link_with_an_address_or_credentials_is_refused() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let mixed = [
        NewProxy {
            host: "127.0.0.1".into(),
            ..by_link("A", TROJAN)
        },
        NewProxy {
            port: 1080,
            ..by_link("B", TROJAN)
        },
        NewProxy {
            credentials: Some(ProxyCredentials {
                username: "u".into(),
                password: "p".into(),
            }),
            ..by_link("C", TROJAN)
        },
    ];
    for params in mixed {
        let error = client
            .call::<method::ProxyCreate>(params)
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest, "{error:?}");
    }
    let error = client
        .call::<method::ProxyCreate>(by_link("D", "naive+https://user:pass@example.com:443"))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::ProxyLinkInvalid);
    assert!(!format!("{error:?}").contains("pass@"), "{error:?}");
    assert!(
        client
            .call::<method::ProxyList>(())
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn a_link_refused_for_a_setting_says_which() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let json = |stream: &str| {
        format!(
            r#"{{"protocol":"trojan","settings":{{"address":"node.example.com","port":443,
               "password":"trojan-secret-pass"}},"streamSettings":{{"security":"tls",{stream}}}}}"#
        )
    };
    for (stream, reason, setting) in [
        (
            r#""sockopt":{"domainstrategy":"UseIP"}"#,
            Some("forbidden_setting"),
            Some("domainStrategy"),
        ),
        (
            r#""finalmask":{"udp":[{"type":"udphop","settings":{"remotePorts":"env:PORTS"}}]}"#,
            Some("environment_value"),
            Some("remotePorts"),
        ),
        (
            r#""finalmask":{"udp":[{"type":"Realm","settings":{}}]}"#,
            Some("forbidden_mask"),
            Some("realm"),
        ),
        (
            r#""network":"raw","Network":"ws""#,
            Some("repeated_setting"),
            None,
        ),
        (r#""network":"carrier-pigeon""#, None, None),
    ] {
        let error = client
            .call::<method::ProxyParseLink>(ProxyLink { link: json(stream) })
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::ProxyLinkInvalid);
        assert_eq!(error.param("reason"), reason, "{stream}");
        assert_eq!(error.param("setting"), setting, "{stream}");
        assert!(!format!("{error:?}").contains("secret"), "{error:?}");
    }
}

#[tokio::test]
async fn replacing_a_definition_keeps_only_the_secret_it_needs() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let created = client
        .call::<method::ProxyCreate>(NewProxy {
            name: "Route".into(),
            host: "127.0.0.1".into(),
            port: 1080,
            credentials: Some(ProxyCredentials {
                username: "socks-user".into(),
                password: "socks-pass".into(),
            }),
            link: None,
            front: None,
        })
        .await
        .unwrap();
    let id = created.id;

    // SOCKS5 to a node: the credentials go.
    let node = client
        .call::<method::ProxyUpdate>(UpdateProxy {
            id,
            ..link_patch(TROJAN)
        })
        .await
        .unwrap();
    assert_eq!(node.protocol, ProxyProtocol::Trojan);
    assert_eq!(
        (node.host.to_string(), node.port.get()),
        ("node.example.com".into(), 443)
    );
    assert!(!node.has_credentials);
    assert_eq!(node.name.as_str(), "Route", "the name stays");
    assert!(daemon.secrets.proxy_credentials(id).unwrap().is_none());
    assert!(
        stored_core(&daemon, id)
            .unwrap()
            .contains("trojan-secret-pass")
    );

    // Its server and secrets change only with a new link; its name changes as ever.
    for patch in [
        ProxyPatch {
            host: Some("127.0.0.1".into()),
            ..ProxyPatch::default()
        },
        ProxyPatch {
            port: Some(1081),
            ..ProxyPatch::default()
        },
    ] {
        let error = client
            .call::<method::ProxyUpdate>(UpdateProxy {
                id,
                patch,
                credentials: CredentialsChange::Keep,
                front: FrontChange::Keep,
            })
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
    }
    let error = client
        .call::<method::ProxyUpdate>(UpdateProxy {
            id,
            patch: ProxyPatch::default(),
            credentials: CredentialsChange::Clear,
            front: FrontChange::Keep,
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    let error = client
        .call::<method::ProxyUpdate>(UpdateProxy {
            id,
            patch: ProxyPatch {
                link: Some(vless()),
                host: Some("127.0.0.1".into()),
                ..ProxyPatch::default()
            },
            credentials: CredentialsChange::Keep,
            front: FrontChange::Keep,
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    let renamed = client
        .call::<method::ProxyUpdate>(UpdateProxy {
            id,
            patch: ProxyPatch {
                name: Some("Renamed".into()),
                ..ProxyPatch::default()
            },
            credentials: CredentialsChange::Keep,
            front: FrontChange::Keep,
        })
        .await
        .unwrap();
    assert_eq!(renamed.protocol, ProxyProtocol::Trojan);

    // A node to another node.
    let other = client
        .call::<method::ProxyUpdate>(UpdateProxy {
            id,
            ..link_patch(&vless())
        })
        .await
        .unwrap();
    assert_eq!(other.protocol, ProxyProtocol::Vless);
    assert!(stored_core(&daemon, id).unwrap().contains(UUID));

    // Back to SOCKS5: the node goes.
    let socks = client
        .call::<method::ProxyUpdate>(UpdateProxy {
            id,
            ..link_patch("socks5://again-user:again-pass@127.0.0.1:1082")
        })
        .await
        .unwrap();
    assert_eq!(socks.protocol, ProxyProtocol::Socks5);
    assert_eq!((socks.port.get(), socks.detail.clone()), (1082, None));
    assert!(socks.has_credentials);
    assert!(stored_core(&daemon, id).is_none());
    assert_eq!(
        daemon
            .secrets
            .proxy_credentials(id)
            .unwrap()
            .unwrap()
            .username,
        "again-user"
    );

    // SOCKS5 without credentials over SOCKS5 with them clears them.
    let bare = client
        .call::<method::ProxyUpdate>(UpdateProxy {
            id,
            ..link_patch("socks5://127.0.0.1:1083")
        })
        .await
        .unwrap();
    assert!(!bare.has_credentials);
    assert!(daemon.secrets.proxy_credentials(id).unwrap().is_none());
}

#[tokio::test]
async fn removing_a_node_removes_its_secret() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let proxy = client
        .call::<method::ProxyCreate>(by_link("Osaka", &vless()))
        .await
        .unwrap();
    assert!(stored_core(&daemon, proxy.id).is_some());
    client
        .call::<method::ProxyDelete>(ProxyTarget { id: proxy.id })
        .await
        .unwrap();
    assert!(stored_core(&daemon, proxy.id).is_none());
    assert!(
        client
            .call::<method::ProxyList>(())
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn deleting_an_account_with_its_node_removes_the_secret_too() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let proxy = client
        .call::<method::ProxyCreate>(by_link("Osaka", &vless()))
        .await
        .unwrap();
    let account = common::create_instance(&client, "Work", Some(proxy.id)).await;
    client
        .call::<method::InstanceDelete>(cm_proto::DeleteInstance {
            id: account.instance.id,
            confirm: account.instance.command(),
            delete_proxy: true,
        })
        .await
        .unwrap();
    assert!(
        client
            .call::<method::ProxyList>(())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(stored_core(&daemon, proxy.id).is_none());
}

#[tokio::test]
async fn a_socks5_server_keeps_the_front_node_it_was_pasted_with() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let link = chain().to_string();
    let preview = client
        .call::<method::ProxyParseLink>(ProxyLink { link: link.clone() })
        .await
        .unwrap();
    assert_eq!(preview.protocol, ProxyProtocol::Socks5);
    assert_eq!(
        (preview.host.as_str(), preview.port),
        ("203.0.113.10", 1080)
    );
    assert_eq!(preview.detail.as_deref(), Some("chained"));
    assert_eq!(preview.name.as_deref(), Some("static-ip"));
    assert!(!preview.has_credentials && !preview.insecure);

    let proxy = create(&client, "Static", &link).await;
    let id = proxy.id;
    assert_eq!(proxy.protocol, ProxyProtocol::Socks5);
    assert_eq!(
        (proxy.host.to_string(), proxy.port.get()),
        ("203.0.113.10".into(), 1080)
    );
    assert_eq!(proxy.detail.as_deref(), Some("chained"));
    assert!(!proxy.has_credentials, "they are part of the node");
    assert!(daemon.secrets.proxy_credentials(id).unwrap().is_none());
    let node = stored_core(&daemon, id);
    let shown = serde_json::to_string(&proxy).unwrap();
    for secret in CHAIN_SECRETS {
        assert!(node.as_ref().unwrap().contains(secret), "{secret}");
        assert!(!shown.contains(secret), "{shown}");
    }

    // Its name changes as ever, its server and secrets only with a new link.
    let renamed = update(&client, id, rename("Renamed"), CredentialsChange::Keep)
        .await
        .unwrap();
    assert_eq!(renamed.detail.as_deref(), Some("chained"));
    let credentials = ProxyCredentials {
        username: "new-user".into(),
        password: "new-pass".into(),
    };
    for (patch, credentials) in [
        (to_port(1081), CredentialsChange::Keep),
        (ProxyPatch::default(), CredentialsChange::Clear),
        (ProxyPatch::default(), CredentialsChange::Set(credentials)),
    ] {
        let error = update(&client, id, patch, credentials).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest, "{error:?}");
    }
    assert_eq!(stored_core(&daemon, id), node);
    assert!(daemon.secrets.proxy_credentials(id).unwrap().is_none());

    // Without its front node it is a SOCKS5 proxy like any other, and back.
    let alone = relink(
        &client,
        id,
        "socks5://again-user:again-pass@203.0.113.10:1080",
    )
    .await;
    assert_eq!(alone.protocol, ProxyProtocol::Socks5);
    assert!(alone.detail.is_none() && alone.has_credentials);
    assert!(stored_core(&daemon, id).is_none());
    let behind = relink(&client, id, &link).await;
    assert_eq!(behind.detail.as_deref(), Some("chained"));
    assert!(!behind.has_credentials);
    assert_eq!(stored_core(&daemon, id), node);
    assert!(daemon.secrets.proxy_credentials(id).unwrap().is_none());

    client
        .call::<method::ProxyDelete>(ProxyTarget { id })
        .await
        .unwrap();
    assert!(stored_core(&daemon, id).is_none());
}

#[tokio::test]
async fn a_socks5_server_on_its_own_has_no_detail_and_no_node() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let earlier = create(&client, "earlier", TROJAN).await;
    let leftover = stored_core(&daemon, earlier.id).unwrap();
    let mut lone = chain()["outbounds"][0].clone();
    lone.as_object_mut().unwrap().remove("streamSettings");
    let by_hand = NewProxy {
        name: "hand".into(),
        host: "203.0.113.10".into(),
        port: 1080,
        credentials: Some(ProxyCredentials {
            username: "exit-user".into(),
            password: "exit-pass".into(),
        }),
        link: None,
        front: None,
    };
    for params in [
        by_hand,
        by_link("link", "socks5://exit-user:exit-pass@203.0.113.10:1080"),
        by_link("bare", "203.0.113.10:1080:exit-user:exit-pass"),
        by_link("json", &lone.to_string()),
    ] {
        let created = client.call::<method::ProxyCreate>(params).await.unwrap();
        let id = created.id;
        assert!(stored_core(&daemon, id).is_none(), "{created:?}");
        let moved = update(&client, id, to_port(1081), CredentialsChange::Keep)
            .await
            .unwrap();
        // Older versions could leave a node behind that the proxy no longer used.
        daemon
            .secrets
            .set_proxy_core(id, leftover.as_bytes())
            .unwrap();
        let again = update(&client, id, to_port(1082), CredentialsChange::Keep)
            .await
            .unwrap();
        assert_eq!((moved.port.get(), again.port.get()), (1081, 1082));
        for saved in [created, moved, again] {
            assert_eq!(saved.protocol, ProxyProtocol::Socks5);
            assert!(saved.detail.is_none() && saved.has_credentials, "{saved:?}");
        }
        let credentials = daemon.secrets.proxy_credentials(id).unwrap().unwrap();
        assert_eq!(credentials.username, "exit-user");
    }
}

#[tokio::test]
async fn a_front_node_only_one_side_knows_of_stops_the_proxy_until_a_new_link() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    // On this computer, so that dialing it without the front node would show.
    let server = MockSocks::start().await;
    let mut chain = chain();
    chain["outbounds"][0]["settings"]["address"] = json!("127.0.0.1");
    chain["outbounds"][0]["settings"]["port"] = json!(server.address().port());
    let (chain, socks) = (chain.to_string(), format!("socks5://{}", server.address()));
    let behind = create(&client, "behind", &chain).await;
    let alone = create(&client, "alone", &socks).await;
    let node = stored_core(&daemon, behind.id).unwrap();
    daemon.secrets.delete_proxy_core(behind.id).unwrap();
    daemon
        .secrets
        .set_proxy_core(alone.id, node.as_bytes())
        .unwrap();

    for (proxy, link) in [(behind, chain), (alone, socks)] {
        let id = proxy.id;
        let tested = client
            .call::<method::ProxyTest>(ProxyTarget { id })
            .await
            .unwrap_err();
        let moved = update(&client, id, to_port(1081), CredentialsChange::Keep)
            .await
            .unwrap_err();
        for error in [tested, moved] {
            assert_eq!(error.code, ErrorCode::ProxyLinkInvalid, "{error:?}");
            assert_eq!(error.param("reason"), Some("front_unclear"));
            assert_eq!(error.param("proxy"), Some(proxy.name.as_str()));
        }
        let name = format!("{}-renamed", proxy.name);
        let renamed = update(&client, id, rename(&name), CredentialsChange::Keep)
            .await
            .unwrap();
        assert_eq!(renamed.detail, proxy.detail);

        let repaired = relink(&client, id, &link).await;
        assert_eq!(repaired.detail, proxy.detail);
        assert_eq!(
            stored_core(&daemon, id).is_some(),
            proxy.detail.is_some(),
            "both sides say the same again"
        );
    }
    assert!(server.connects().is_empty(), "nothing was dialed");
}

#[tokio::test]
async fn a_replacement_that_is_not_saved_leaves_the_proxy_as_it_was() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let link = chain().to_string();
    create(&client, "taken", TROJAN).await;
    let behind = create(&client, "behind", &link).await;
    let alone = create(
        &client,
        "alone",
        "socks5://exit-user:exit-pass@203.0.113.10:1080",
    )
    .await;
    let saved = client.call::<method::ProxyList>(()).await.unwrap();
    let node = stored_core(&daemon, behind.id);
    let taken = |link: Option<&str>| ProxyPatch {
        name: Some("taken".into()),
        link: link.map(str::to_owned),
        ..ProxyPatch::default()
    };
    let other = ProxyCredentials {
        username: "other".into(),
        password: "word".into(),
    };
    let keep = CredentialsChange::Keep;
    for (proxy, patch, credentials) in [
        (
            &behind,
            taken(Some("socks5://203.0.113.11:1080")),
            keep.clone(),
        ),
        (
            &behind,
            taken(Some("socks5://other:word@203.0.113.11:1080")),
            keep.clone(),
        ),
        (&alone, taken(Some(&link)), keep.clone()),
        (
            &alone,
            taken(Some("socks5://203.0.113.11:1080")),
            keep.clone(),
        ),
        (
            &alone,
            taken(Some("socks5://other:word@203.0.113.11:1080")),
            keep,
        ),
        (&alone, taken(None), CredentialsChange::Set(other)),
        (&alone, taken(None), CredentialsChange::Clear),
    ] {
        let error = update(&client, proxy.id, patch, credentials)
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::NameTaken);
        assert_eq!(stored_core(&daemon, behind.id), node);
        assert_eq!(stored_core(&daemon, alone.id), None);
        assert_eq!(stored_account(&daemon, behind.id), None);
        assert_eq!(
            stored_account(&daemon, alone.id).as_deref(),
            Some("exit-user:exit-pass")
        );
    }
    assert_eq!(client.call::<method::ProxyList>(()).await.unwrap(), saved);
}

/// Without its node gone, the record must not say that the server is on its own.
#[tokio::test]
async fn a_node_that_cannot_be_removed_keeps_the_proxy_behind_it() {
    let faults = Faults::default();
    let daemon = TestDaemon::start_with_faults(faults.clone()).await;
    let client = daemon.client().await;
    let behind = create(&client, "behind", &chain().to_string()).await;
    let node = stored_core(&daemon, behind.id);
    assert!(node.is_some());
    let saved = client.call::<method::ProxyList>(()).await.unwrap();
    let alone = "socks5://other:word@203.0.113.11:1080";

    faults.nodes_stuck.store(true, Ordering::SeqCst);
    let patch = link_patch(alone).patch;
    let error = update(&client, behind.id, patch, CredentialsChange::Keep)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::KeychainFailed);
    assert_eq!(client.call::<method::ProxyList>(()).await.unwrap(), saved);
    assert_eq!(stored_core(&daemon, behind.id), node);
    assert_eq!(stored_account(&daemon, behind.id), None);

    faults.nodes_stuck.store(false, Ordering::SeqCst);
    let replaced = relink(&client, behind.id, alone).await;
    assert_eq!((replaced.detail, replaced.has_credentials), (None, true));
    assert_eq!(stored_core(&daemon, behind.id), None);
}

#[tokio::test]
async fn a_chain_that_is_refused_says_why() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let changed = |change: fn(&mut Value)| {
        let mut chain = chain();
        change(&mut chain["outbounds"]);
        chain.to_string()
    };
    for (link, reason) in [
        (
            changed(|outbounds| {
                outbounds.as_array_mut().unwrap().pop();
            }),
            "front_missing",
        ),
        (
            changed(|outbounds| outbounds[0]["tag"] = json!("proxy")),
            "same_tag",
        ),
        (
            changed(|outbounds| {
                let sockopt = json!({ "dialerProxy": "static-ip" });
                outbounds[1]["streamSettings"] = json!({ "sockopt": sockopt });
            }),
            "front_loop",
        ),
        (
            changed(|outbounds| {
                let exit = outbounds[0].as_object_mut().unwrap();
                exit.remove("streamSettings");
            }),
            "several_proxies",
        ),
        (
            changed(|outbounds| {
                let settings = outbounds[0]["settings"].as_object_mut().unwrap();
                settings.remove("pass");
            }),
            "credentials",
        ),
        (
            changed(|outbounds| {
                let server = json!({ "address": "203.0.113.10", "port": 1080 });
                outbounds[0]["settings"] = json!({ "servers": [server, server] });
            }),
            "one_server",
        ),
        (
            changed(|outbounds| {
                outbounds[1]["streamSettings"] = json!({
                    "security": "tls", "tlsSettings": { "allowInsecure": true },
                });
            }),
            "skips_verification",
        ),
    ] {
        let error = client
            .call::<method::ProxyCreate>(by_link("Static", &link))
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::ProxyLinkInvalid, "{reason}");
        assert_eq!(error.param("reason"), Some(reason));
        let shown = format!("{error:?}");
        for secret in CHAIN_SECRETS {
            assert!(!shown.contains(secret), "{shown}");
        }
    }
    assert!(
        client
            .call::<method::ProxyList>(())
            .await
            .unwrap()
            .is_empty()
    );
}
