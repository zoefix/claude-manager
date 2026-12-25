//! Proxies that go through another saved one first, through the daemon's API: what is saved,
//! what is refused, and that neither a check nor a running account dials such a proxy without
//! the ones in front of it. Nothing here starts Xray.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::atomic::Ordering;

use cm_client::Client;
use cm_instance::testing::MockSocks;
use cm_model::{Proxy, ProxyId, ProxyProtocol};
use cm_platform::SecretStore;
use cm_proto::{
    ApiError, CredentialsChange, DraftProxy, ErrorCode, FrontChange, InstanceState, InstanceStatus,
    InstanceTarget, NewProxy, ProxyLink, ProxyPatch, ProxyTarget, StartInstance, UpdateProxy,
    method,
};
use common::real::RealDaemon;
use common::secrets::Faults;
use common::{TestDaemon, eventually};

const EXIT: &str = "socks5://exit-user:exit-pass@203.0.113.10:1080";
const TROJAN: &str = "trojan://trojan-secret-pass@node.example.com:443?sni=node.example.com";
const OVER_UDP: &str = "hysteria2://udp-secret-pass@udp.example.com:443?sni=udp.example.com";
/// A SOCKS5 server pasted with a front node of its own.
const PASTED: &str = r#"{"outbounds":[
    {"tag":"exit","protocol":"socks","settings":{"address":"203.0.113.10","port":1080,
     "user":"exit-user","pass":"exit-pass"},
     "streamSettings":{"sockopt":{"dialerProxy":"front"}}},
    {"tag":"front","protocol":"shadowsocks","settings":{"address":"front.example.com",
     "port":8388,"method":"aes-256-gcm","password":"front-secret-pass"}}]}"#;

const SERVFAIL: u8 = 2;

async fn create(
    client: &Client,
    name: &str,
    link: &str,
    front: Option<ProxyId>,
) -> Result<Proxy, ApiError> {
    client
        .call::<method::ProxyCreate>(NewProxy {
            name: name.into(),
            host: String::new(),
            port: 0,
            credentials: None,
            link: Some(link.into()),
            front,
        })
        .await
}

async fn change(
    client: &Client,
    id: ProxyId,
    patch: ProxyPatch,
    front: FrontChange,
) -> Result<Proxy, ApiError> {
    client
        .call::<method::ProxyUpdate>(UpdateProxy {
            id,
            patch,
            credentials: CredentialsChange::Keep,
            front,
        })
        .await
}

async fn set_front(client: &Client, id: ProxyId, front: ProxyId) -> Result<Proxy, ApiError> {
    change(client, id, ProxyPatch::default(), FrontChange::Set(front)).await
}

fn rename(name: &str) -> ProxyPatch {
    ProxyPatch {
        name: Some(name.into()),
        ..ProxyPatch::default()
    }
}

fn relink(link: &str) -> ProxyPatch {
    ProxyPatch {
        link: Some(link.into()),
        ..ProxyPatch::default()
    }
}

async fn list(client: &Client) -> Vec<Proxy> {
    client.call::<method::ProxyList>(()).await.unwrap()
}

/// The proxy that the list says `id` goes through.
async fn saved_front(client: &Client, id: ProxyId) -> Option<ProxyId> {
    let saved = list(client).await;
    saved.iter().find(|proxy| proxy.id == id).unwrap().front_id
}

async fn delete(client: &Client, id: ProxyId) -> Result<(), ApiError> {
    client.call::<method::ProxyDelete>(ProxyTarget { id }).await
}

async fn check_draft(
    client: &Client,
    saved: Option<ProxyId>,
    front: Option<ProxyId>,
) -> Result<cm_proto::ProxyCheck, ApiError> {
    client
        .call::<method::ProxyTestDraft>(DraftProxy {
            host: String::new(),
            port: 0,
            credentials: None,
            link: None,
            saved,
            front,
            providers: None,
        })
        .await
}

/// `error` refuses a front for `reason`, naming `proxy`.
fn assert_refused(error: &ApiError, reason: &str, proxy: &str) {
    assert_eq!(error.code, ErrorCode::ProxyFrontInvalid, "{error:?}");
    assert_eq!(error.param("reason"), Some(reason));
    assert_eq!(error.param("proxy"), Some(proxy));
}

fn stored_user(daemon: &TestDaemon, id: ProxyId) -> Option<String> {
    let stored = daemon.secrets.proxy_credentials(id).unwrap();
    stored.map(|credentials| credentials.username)
}

#[tokio::test]
async fn a_proxy_keeps_its_front_until_told_otherwise() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let tokyo = create(&client, "Tokyo", TROJAN, None).await.unwrap();
    let osaka = create(&client, "Osaka", TROJAN, None).await.unwrap();
    assert_eq!(tokyo.front_id, None);
    let exit = create(&client, "Static", EXIT, Some(tokyo.id))
        .await
        .unwrap();
    let id = exit.id;
    assert_eq!(exit.front_id, Some(tokyo.id));
    assert_eq!(exit.protocol, ProxyProtocol::Socks5);
    assert!(exit.has_credentials && exit.detail.is_none(), "{exit:?}");
    assert_eq!(saved_front(&client, id).await, Some(tokyo.id));

    let keep = FrontChange::Keep;
    let renamed = change(&client, id, rename("Renamed"), keep).await.unwrap();
    assert_eq!(renamed.front_id, Some(tokyo.id));
    let link = "socks5://again-user:again-pass@203.0.113.11:1080";
    let relinked = change(&client, id, relink(link), keep).await.unwrap();
    assert_eq!(relinked.front_id, Some(tokyo.id));
    let moved = set_front(&client, id, osaka.id).await.unwrap();
    assert_eq!(moved.front_id, Some(osaka.id));
    assert_eq!(saved_front(&client, id).await, Some(osaka.id));
    let alone = change(&client, id, ProxyPatch::default(), FrontChange::Clear)
        .await
        .unwrap();
    assert_eq!(alone.front_id, None);
    assert_eq!(saved_front(&client, id).await, None);
    assert_eq!(stored_user(&daemon, id).as_deref(), Some("again-user"));
    daemon.stop().await;
}

/// A new link and a new front take several writes. The front comes first, so that whatever
/// connects in between never reaches the new server around it.
#[tokio::test]
async fn a_new_front_is_saved_ahead_of_the_link_that_comes_with_it() {
    let faults = Faults::default();
    let daemon = TestDaemon::start_with_faults(faults.clone()).await;
    let client = daemon.client().await;
    let tokyo = create(&client, "Tokyo", TROJAN, None).await.unwrap().id;
    let before = create(&client, "Exit", TROJAN, None).await.unwrap();
    let id = before.id;
    let link = "trojan://other-secret-pass@new.example.com:443?sni=new.example.com";

    faults.nodes_held.store(true, Ordering::SeqCst);
    let saving = {
        let client = daemon.client().await;
        tokio::spawn(
            async move { change(&client, id, relink(link), FrontChange::Set(tokyo)).await },
        )
    };
    eventually(|| async { saved_front(&client, id).await == Some(tokyo) }).await;
    let halfway = list(&client).await;
    let halfway = halfway.iter().find(|proxy| proxy.id == id).unwrap();
    assert_eq!(halfway.host, before.host, "the rest comes last");
    faults.nodes_held.store(false, Ordering::SeqCst);
    let saved = saving.await.unwrap().unwrap();
    assert_eq!(saved.front_id, Some(tokyo));
    assert_eq!(saved.host.to_string(), "new.example.com");

    // It is taken back with the rest when that is not saved.
    let alone = change(&client, id, ProxyPatch::default(), FrontChange::Clear)
        .await
        .unwrap();
    let node = daemon.secrets.proxy_core(id).unwrap();
    faults.nodes_stuck.store(true, Ordering::SeqCst);
    let error = change(&client, id, relink(EXIT), FrontChange::Set(tokyo))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::KeychainFailed);
    let listed = list(&client).await;
    let listed = listed.iter().find(|proxy| proxy.id == id).unwrap();
    let updated_at = listed.updated_at;
    assert_eq!(
        *listed,
        Proxy {
            updated_at,
            ..alone
        }
    );
    assert_eq!(daemon.secrets.proxy_core(id).unwrap(), node);
    faults.nodes_stuck.store(false, Ordering::SeqCst);
    daemon.stop().await;
}

#[tokio::test]
async fn a_route_that_loops_or_gets_too_long_is_refused() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let mut ids: Vec<ProxyId> = Vec::new();
    for index in 0..5 {
        let front = ids.last().copied();
        let proxy = create(&client, &format!("p{index}"), EXIT, front).await;
        ids.push(proxy.unwrap().id);
    }
    let other = create(&client, "other", EXIT, None).await.unwrap();
    let before = list(&client).await;

    let error = create(&client, "p5", EXIT, Some(ids[4])).await.unwrap_err();
    assert_refused(&error, "too_many", "p5");
    assert_eq!(error.param("limit"), Some("4"));
    // Another in front of the first makes the last one's route too long.
    let error = set_front(&client, ids[0], other.id).await.unwrap_err();
    assert_refused(&error, "too_many", "p4");
    for (id, front, name) in [
        (ids[0], ids[0], "p0"),
        (ids[0], ids[4], "p0"),
        (ids[1], ids[3], "p1"),
    ] {
        let error = set_front(&client, id, front).await.unwrap_err();
        assert_refused(&error, "loop", name);
    }
    let unknown = ProxyId::generate();
    let error = set_front(&client, other.id, unknown).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    let error = create(&client, "p5", EXIT, Some(unknown))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    assert_eq!(list(&client).await, before, "nothing was saved");

    // Shorter, there is room again.
    change(&client, ids[2], ProxyPatch::default(), FrontChange::Clear)
        .await
        .unwrap();
    set_front(&client, ids[0], ids[4]).await.unwrap();
    daemon.stop().await;
}

#[tokio::test]
async fn a_route_passes_eight_servers_at_most() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let first = create(&client, "p0", EXIT, None).await.unwrap().id;
    let mut last = first;
    for index in 1..=3 {
        let proxy = create(&client, &format!("p{index}"), PASTED, Some(last)).await;
        last = proxy.unwrap().id;
    }
    let beyond = create(&client, "p4", PASTED, Some(last)).await.unwrap_err();
    assert_refused(&beyond, "servers", "p4");
    assert_eq!(beyond.param("limit"), Some("8"));
    create(&client, "p4", EXIT, Some(last)).await.unwrap();

    // The first gets a front node of its own, and the last one's route passes nine.
    let keep = FrontChange::Keep;
    let error = change(&client, first, relink(PASTED), keep)
        .await
        .unwrap_err();
    assert_refused(&error, "servers", "p4");
    assert!(daemon.secrets.proxy_core(first).unwrap().is_none());
    assert_eq!(stored_user(&daemon, first).as_deref(), Some("exit-user"));

    // One on the way that can't be read has its own error when it is used.
    daemon.secrets.delete_proxy_core(last).unwrap();
    let changed = change(&client, first, relink(PASTED), keep).await.unwrap();
    assert_eq!(changed.detail.as_deref(), Some("chained"));
    daemon.stop().await;
}

#[tokio::test]
async fn a_proxy_reached_over_udp_goes_through_no_other() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    for (link, over_udp) in [
        (OVER_UDP, true),
        (TROJAN, false),
        (PASTED, false),
        (EXIT, false),
    ] {
        let preview = client
            .call::<method::ProxyParseLink>(ProxyLink { link: link.into() })
            .await
            .unwrap();
        assert_eq!(preview.over_udp, over_udp, "{:?}", preview.protocol);
    }
    let tokyo = create(&client, "Tokyo", TROJAN, None).await.unwrap().id;
    let error = create(&client, "Hop", OVER_UDP, Some(tokyo))
        .await
        .unwrap_err();
    assert_refused(&error, "udp", "Hop");
    let hop = create(&client, "Hop", OVER_UDP, None).await.unwrap().id;
    let error = set_front(&client, hop, tokyo).await.unwrap_err();
    assert_refused(&error, "udp", "Hop");

    // Others go through it, since this computer reaches it itself.
    let exit = create(&client, "Static", EXIT, Some(hop)).await.unwrap().id;
    let error = change(&client, exit, relink(OVER_UDP), FrontChange::Keep)
        .await
        .unwrap_err();
    assert_refused(&error, "udp", "Static");
    assert!(daemon.secrets.proxy_core(exit).unwrap().is_none());
    assert_eq!(stored_user(&daemon, exit).as_deref(), Some("exit-user"));
    let alone = change(&client, exit, relink(OVER_UDP), FrontChange::Clear)
        .await
        .unwrap();
    assert_eq!(alone.protocol, ProxyProtocol::Hysteria2);
    assert_eq!(alone.front_id, None);
    daemon.stop().await;
}

#[tokio::test]
async fn a_hidden_proxy_is_nobodys_front() {
    let secret = r#"{"host":"203.0.113.9","port":1080}"#;
    let (daemon, account) = RealDaemon::start_with_hidden_proxy("Work", secret).await;
    let client = daemon.client().await;
    let hidden = account.proxy_id.unwrap();
    let exit = create(&client, "Static", EXIT, None).await.unwrap().id;
    let errors = [
        create(&client, "Other", EXIT, Some(hidden))
            .await
            .unwrap_err(),
        set_front(&client, exit, hidden).await.unwrap_err(),
        set_front(&client, hidden, exit).await.unwrap_err(),
        check_draft(&client, Some(exit), Some(hidden))
            .await
            .unwrap_err(),
        check_draft(&client, Some(hidden), None).await.unwrap_err(),
    ];
    for error in errors {
        assert_eq!(error.code, ErrorCode::ProxyManaged, "{error:?}");
    }
    assert_eq!(list(&client).await.len(), 1);
    daemon.stop().await;
}

#[tokio::test]
async fn a_proxy_that_others_go_through_is_not_deleted() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let tokyo = create(&client, "Tokyo", TROJAN, None).await.unwrap().id;
    let beta = create(&client, "beta", EXIT, Some(tokyo)).await.unwrap().id;
    let alpha = create(&client, "Alpha", EXIT, Some(tokyo))
        .await
        .unwrap()
        .id;
    let refused = delete(&client, tokyo).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ProxyInUse);
    assert_eq!(refused.param("proxy"), Some("Tokyo"));
    assert_eq!(refused.param("proxies"), Some("Alpha, beta"));
    assert!(daemon.secrets.proxy_core(tokyo).unwrap().is_some());

    delete(&client, beta).await.unwrap();
    change(&client, alpha, ProxyPatch::default(), FrontChange::Clear)
        .await
        .unwrap();
    delete(&client, tokyo).await.unwrap();
    assert!(daemon.secrets.proxy_core(tokyo).unwrap().is_none());
    daemon.stop().await;
}

#[tokio::test]
async fn nothing_is_dialed_when_a_front_cannot_be_used() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let front_server = MockSocks::with_credentials("front-user", "front-pass").await;
    let exit_server = MockSocks::start().await;
    let link = format!("socks5://front-user:front-pass@{}", front_server.address());
    let front = create(&client, "Front", &link, None).await.unwrap().id;
    let link = format!("socks5://{}", exit_server.address());
    let exit = create(&client, "Static", &link, Some(front))
        .await
        .unwrap()
        .id;
    daemon.secrets.delete_proxy_credentials(front).unwrap();

    let saved = client
        .call::<method::ProxyTest>(ProxyTarget { id: exit })
        .await
        .unwrap_err();
    let drafted = check_draft(&client, Some(exit), Some(front))
        .await
        .unwrap_err();
    // On its own it is not tried without its password either.
    let alone = client
        .call::<method::ProxyTest>(ProxyTarget { id: front })
        .await
        .unwrap_err();
    for error in [saved, drafted, alone] {
        assert_eq!(error.code, ErrorCode::KeychainFailed, "{error:?}");
        assert_eq!(error.param("reason"), Some("not_stored"), "{error:?}");
        assert_eq!(error.param("proxy"), Some("Front"), "the one to mend");
    }
    assert!(exit_server.connects().is_empty());
    assert!(front_server.connects().is_empty());
    assert_eq!(front_server.auth_failures(), 0);
    daemon.stop().await;
}

async fn status(client: &Client) -> InstanceStatus {
    client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap()
        .status
}

/// CONNECTs a proxy received for DNS resolvers.
fn dns_connects(socks: &MockSocks) -> usize {
    socks
        .connects()
        .iter()
        .filter(|connect| connect.port == 53)
        .count()
}

/// Waits until the running account has no network because `proxy` can't be read.
async fn offline_for(client: &Client, proxy: &str) {
    eventually(|| async {
        status(client).await.last_error.is_some_and(|error| {
            error.code == ErrorCode::KeychainFailed && error.param("proxy") == Some(proxy)
        })
    })
    .await;
}

/// The missing password keeps the route from being built, so its changes show in the account's
/// error without an engine to run it.
#[tokio::test]
async fn a_running_account_follows_every_proxy_on_its_way() {
    let (daemon, client, _) = RealDaemon::with_ready_accounts(&["Work"]).await;
    let proxy = list(&client).await[0].id;
    let started = client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    assert_eq!(started.state, InstanceState::Running);
    let vm = daemon.last_vm();
    assert!(vm.ask_dns("direct.example").await.is_some());

    let far = "socks5://far-user:far-pass@198.51.100.7:1080";
    let far = create(&client, "Far", far, None).await.unwrap().id;
    let near = "socks5://198.51.100.8:1080";
    let near = create(&client, "Near", near, Some(far)).await.unwrap().id;
    daemon.daemon.secrets.delete_proxy_credentials(far).unwrap();
    let asked_before = dns_connects(&daemon.socks);
    set_front(&client, proxy, near).await.unwrap();
    offline_for(&client, "Far").await;
    assert_eq!(status(&client).await.state, InstanceState::Running);
    assert_eq!(vm.ask_dns("offline.example").await, Some(SERVFAIL));
    assert_eq!(
        dns_connects(&daemon.socks),
        asked_before,
        "never dialed without the ones in front of it"
    );

    // A change two proxies away reaches the account too.
    change(&client, far, rename("Farther"), FrontChange::Keep)
        .await
        .unwrap();
    offline_for(&client, "Farther").await;

    change(&client, proxy, ProxyPatch::default(), FrontChange::Clear)
        .await
        .unwrap();
    eventually(|| async { status(&client).await.last_error.is_none() }).await;
    assert!(vm.ask_dns("online.example").await.is_some());
    assert!(dns_connects(&daemon.socks) > asked_before);
    daemon.stop().await;
}
