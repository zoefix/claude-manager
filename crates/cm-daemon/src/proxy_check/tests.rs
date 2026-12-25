use std::io;
use std::num::NonZeroU16;
use std::sync::Arc;
use std::time::Duration;

use cm_instance::ConnectError;
use cm_instance::testing::{MockSocks, SocksReply};
use cm_model::{ProxyId, ProxyName};
use cm_netstack::{Rep, Stage};
use cm_platform::SecretStore;
use cm_proto::ErrorCode;
use jiff::Timestamp;
use url::Url;

use super::*;

/// Stands for Claude's own site, which a proxy gets the address of.
const CLAUDE_HOST: &str = "198.51.100.200";

fn services() -> (ExitIpService, GeolocationService) {
    let exit = ExitIpService {
        claude_url: Url::parse(&format!("http://{CLAUDE_HOST}/")).unwrap(),
        trace_url: Url::parse("http://trace.cm-test.invalid/").unwrap(),
        fallback_url: Url::parse("http://ip.cm-test.invalid/").unwrap(),
        second_fallback_url: Url::parse("http://checkip.cm-test.invalid/").unwrap(),
    };
    let geolocation = GeolocationService::with_endpoints(
        Url::parse("http://places.cm-test.invalid/").unwrap(),
        Url::parse("http://geo.cm-test.invalid/").unwrap(),
    )
    .unwrap();
    (exit, geolocation)
}

#[tokio::test]
async fn geoip_enriches_the_confirmed_exit_without_another_exit_check() {
    let socks = MockSocks::with_credentials("account", "private-password").await;
    socks.reply(
        "trace.cm-test.invalid",
        80,
        SocksReply::Http("ip=203.0.113.7\nloc=US\n".into()),
    );
    socks.reply("geo.cm-test.invalid", 80, SocksReply::Http(r#"{"success":true,"ip":"203.0.113.7","latitude":41.8781,"longitude":-87.6298,"city":"Chicago","region":"Illinois","country":"United States","country_code":"US","timezone":{"id":"America/Chicago"}}"#.into()));
    let (exit, geolocation) = services();
    let found = check(&socks.proxy(), &exit, &geolocation, "account proxy")
        .await
        .unwrap();
    assert_eq!(found.exit_ip, "203.0.113.7");
    assert_eq!(found.country.as_deref(), Some("US"));
    let location = found.location.unwrap();
    assert_eq!(location.city.as_deref(), Some("Chicago"));
    assert_eq!(location.timezone.as_deref(), Some("America/Chicago"));
    assert_eq!(location.country_code.as_deref(), Some("US"));
    assert_eq!(location.source, "geo.cm-test.invalid");
    let connects = socks.connects();
    assert_eq!(connects.len(), 4, "Claude's site is asked too");
    assert_eq!(
        connects
            .iter()
            .filter(|connect| connect.host == "trace.cm-test.invalid")
            .count(),
        2
    );
    assert_eq!(
        connects
            .iter()
            .filter(|connect| connect.host == "geo.cm-test.invalid")
            .count(),
        1
    );
    assert!(
        connects
            .iter()
            .all(|connect| connect.is_domain || connect.host == CLAUDE_HOST)
    );
}

/// `ip` as the trace page of a site shows it.
fn trace(ip: &str, country: &str) -> SocksReply {
    SocksReply::Http(format!("ip={ip}\nloc={country}\n"))
}

#[tokio::test]
async fn where_claude_sees_the_exit_counts_and_is_located() {
    let socks = MockSocks::start().await;
    socks.reply(CLAUDE_HOST, 80, trace("198.51.100.138", "US"));
    socks.reply("trace.cm-test.invalid", 80, trace("203.0.113.7", "JP"));
    socks.reply("geo.cm-test.invalid", 80, SocksReply::Http(r#"{"success":true,"ip":"198.51.100.138","latitude":41.8781,"longitude":-87.6298,"city":"Chicago","region":"Illinois","country":"United States","country_code":"US","timezone":{"id":"America/Chicago"}}"#.into()));
    let (exit, geolocation) = services();
    let endpoint = Endpoint {
        config: socks.proxy(),
        lease: None,
    };
    let exits = ExitWatch::new(Duration::MAX);
    let question = Question::test("account proxy", &exits);
    let found = check_through(&endpoint, &exit, &geolocation, question)
        .await
        .unwrap();
    assert!(found.check.is_split);
    assert_eq!(found.check.exit_ip, "198.51.100.138");
    assert_eq!(found.check.country.as_deref(), Some("US"));
    let timezone = found.check.location.unwrap().timezone;
    assert_eq!(timezone.as_deref(), Some("America/Chicago"));
    assert_eq!(found.check.others_ip, None, "the exit of another way");
    assert!(!found.awaits_claude);
}

#[tokio::test]
async fn without_claude_the_exit_other_sites_see_counts() {
    let socks = MockSocks::start().await;
    socks.reply(CLAUDE_HOST, 80, trace("198.51.100.138", "US"));
    socks.reply("trace.cm-test.invalid", 80, trace("203.0.113.7", "JP"));
    let (exit, geolocation) = services();
    let endpoint = Endpoint {
        config: socks.proxy(),
        lease: None,
    };
    let exits = ExitWatch::new(Duration::MAX);
    let question = Question {
        is_for_claude: false,
        ..Question::test("account proxy", &exits)
    };
    let found = check_through(&endpoint, &exit, &geolocation, question)
        .await
        .unwrap();
    assert_eq!(found.check.exit_ip, "203.0.113.7");
    assert_eq!(found.check.country.as_deref(), Some("JP"));
    assert_eq!(found.check.others_ip, None);
    assert!(!found.check.is_split && !found.awaits_claude);
    let connects = socks.connects();
    assert!(connects.iter().all(|connect| connect.host != CLAUDE_HOST));
}

#[tokio::test]
async fn a_server_is_asked_for_the_site_that_the_accounts_agent_needs() {
    let socks = MockSocks::start().await;
    for (provider, site) in [
        (Provider::Claude, "api.anthropic.com"),
        (Provider::Codex, "chatgpt.com"),
    ] {
        socks.reply(site, 443, SocksReply::Refuse(0x05));
        assert!(is_server_up(&socks.proxy(), provider).await, "{provider}");
        let connects = socks.connects();
        assert_eq!(connects.last().unwrap().host, site);
    }
}

#[tokio::test]
async fn the_exit_other_sites_see_counts_while_claudes_does_not_answer() {
    let socks = MockSocks::start().await;
    socks.reply("trace.cm-test.invalid", 80, trace("203.0.113.7", "JP"));
    let (exit, geolocation) = services();
    let endpoint = Endpoint {
        config: socks.proxy(),
        lease: None,
    };
    let exits = ExitWatch::new(Duration::MAX);
    let question = Question::test("account proxy", &exits);
    let found = check_through(&endpoint, &exit, &geolocation, question)
        .await
        .unwrap();
    assert_eq!(found.check.exit_ip, "203.0.113.7");
    assert!(!found.check.is_split);
    assert_eq!(found.check.others_ip, None);
    assert!(found.awaits_claude);
}

#[tokio::test]
async fn what_other_sites_see_is_told_only_where_claude_sees_another_address() {
    for (claude, others) in [("203.0.113.8", Some("203.0.113.7")), ("203.0.113.7", None)] {
        let socks = MockSocks::start().await;
        socks.reply(CLAUDE_HOST, 80, trace(claude, "JP"));
        socks.reply("trace.cm-test.invalid", 80, trace("203.0.113.7", "JP"));
        let (exit, geolocation) = services();
        let endpoint = Endpoint {
            config: socks.proxy(),
            lease: None,
        };
        let exits = ExitWatch::new(Duration::MAX);
        let question = Question::test("account proxy", &exits);
        let found = check_through(&endpoint, &exit, &geolocation, question)
            .await
            .unwrap();
        assert!(!found.check.is_split);
        assert_eq!(found.check.exit_ip, claude);
        assert_eq!(found.check.others_ip.as_deref(), others);
        assert!(!found.awaits_claude);
    }
}

#[tokio::test]
async fn a_hidden_proxy_shows_neither_of_its_addresses() {
    let socks = MockSocks::start().await;
    socks.reply(CLAUDE_HOST, 80, trace("203.0.113.8", "JP"));
    socks.reply("trace.cm-test.invalid", 80, trace("203.0.113.7", "JP"));
    let (exit, geolocation) = services();
    let config = socks.proxy();
    let exits = ExitWatch::new(Duration::MAX);
    let question = Question::test("managed-0123", &exits);
    let found = check_hidden(&config, &exit, &geolocation, question)
        .await
        .unwrap();
    let token = |ip: [u8; 4]| crate::hidden_proxy::exit_token(&config, ip.into());
    assert_eq!(found.check.exit_ip, token([203, 0, 113, 8]));
    assert_eq!(found.check.others_ip, Some(token([203, 0, 113, 7])));
    assert!(!format!("{found:?}").contains("203.0.113."));
}

#[tokio::test]
async fn a_hidden_proxy_is_checked_and_located_through_its_stored_address() {
    let socks = MockSocks::with_credentials("hidden-user", "hidden-password").await;
    socks.reply(
        "trace.cm-test.invalid",
        80,
        SocksReply::Http("ip=203.0.113.7\nloc=JP\n".into()),
    );
    socks.reply("geo.cm-test.invalid", 80, SocksReply::Http(r#"{"success":true,"ip":"203.0.113.7","latitude":35.6,"longitude":139.7,"city":"Tokyo","region":"Tokyo","country":"Japan","country_code":"JP","timezone":{"id":"Asia/Tokyo"}}"#.into()));
    let id = ProxyId::generate();
    let row = crate::hidden_proxy::row(id, true, Timestamp::UNIX_EPOCH);
    let mut store = cm_store::Store::open_in_memory().unwrap();
    store.create_proxy(&row).unwrap();
    let records = cm_store::RestoreRecords {
        proxies: Vec::new(),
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
    let secrets: Arc<dyn SecretStore> = Arc::new(cm_platform::MemoryStore::new());
    let address = socks.address();
    let hidden = crate::hidden_proxy::HiddenProxy::new(
        &address.ip().to_string(),
        address.port(),
        Some(ProxyCredentials {
            username: "hidden-user".into(),
            password: "hidden-password".into(),
        }),
    )
    .unwrap();
    crate::hidden_proxy::write(secrets.as_ref(), id, &hidden).unwrap();

    let (proxy, upstream) =
        crate::proxy_upstream::load(&crate::store_handle::StoreHandle::new(store), &secrets, id)
            .await
            .unwrap();
    let crate::proxy_upstream::Upstream::Socks(config) = upstream else {
        panic!("a hidden SOCKS5 proxy is dialed directly");
    };
    assert_eq!(proxy.host.to_string(), cm_store::HIDDEN_PROXY_HOST);
    assert_eq!(
        (config.host.as_str(), config.port),
        (address.ip().to_string().as_str(), address.port())
    );
    let (exit, geolocation) = services();
    let found = check(&config, &exit, &geolocation, proxy.name.as_str())
        .await
        .unwrap();
    assert_eq!(found.country.as_deref(), Some("JP"));
    assert_eq!(found.location.unwrap().city.as_deref(), Some("Tokyo"));

    socks.reply("trace.cm-test.invalid", 80, SocksReply::Refuse(0x05));
    socks.reply("ip.cm-test.invalid", 80, SocksReply::Refuse(0x05));
    socks.reply("checkip.cm-test.invalid", 80, SocksReply::Refuse(0x05));
    let exits = ExitWatch::new(Duration::MAX);
    let question = Question::test(proxy.name.as_str(), &exits);
    let error = check_hidden(&config, &exit, &geolocation, question)
        .await
        .unwrap_err();
    let shown = format!("{error:?}");
    assert!(!shown.contains(&format!(":{}", address.port())), "{shown}");
    assert!(!shown.contains("hidden-user"), "{shown}");
    assert!(error.param("proxy").unwrap().starts_with("managed-"));
}

#[tokio::test]
async fn failed_or_wrong_ip_metadata_keeps_a_successful_proxy_check() {
    for body in [
        "not JSON",
        r#"{"success":false,"message":"rate limited"}"#,
        r#"{"success":true,"ip":"198.51.100.9","latitude":41.8781,"longitude":-87.6298,"country":"United States"}"#,
    ] {
        let socks = MockSocks::start().await;
        socks.reply(
            "trace.cm-test.invalid",
            80,
            SocksReply::Http("ip=203.0.113.7\nloc=US\n".into()),
        );
        socks.reply("geo.cm-test.invalid", 80, SocksReply::Http(body.into()));
        let (exit, geolocation) = services();
        let found = check(&socks.proxy(), &exit, &geolocation, "account proxy")
            .await
            .unwrap();
        assert_eq!(found.exit_ip, "203.0.113.7");
        assert_eq!(found.country.as_deref(), Some("US"));
        assert!(found.location.is_none());
        assert_eq!(socks.connects().len(), 4);
    }
}

#[tokio::test]
async fn a_geoip_connection_refusal_does_not_change_the_proxy_result() {
    let socks = MockSocks::start().await;
    socks.reply(
        "trace.cm-test.invalid",
        80,
        SocksReply::Http("ip=203.0.113.7\nloc=US\n".into()),
    );
    socks.reply("geo.cm-test.invalid", 80, SocksReply::Refuse(0x02));
    let (exit, geolocation) = services();
    let found = check(&socks.proxy(), &exit, &geolocation, "account proxy")
        .await
        .unwrap();
    assert_eq!(found.exit_ip, "203.0.113.7");
    assert_eq!(found.country.as_deref(), Some("US"));
    assert!(found.location.is_none());
    assert_eq!(socks.connects().len(), 4);
}

#[test]
fn connect_failures_name_the_cause() {
    let cases = [
        (ConnectError::AuthRejected, ErrorCode::ProxyAuthFailed),
        (ConnectError::NoAcceptableMethod, ErrorCode::ProxyAuthFailed),
        (
            ConnectError::Timeout(Stage::ProxyTcp),
            ErrorCode::ProxyTimeout,
        ),
        (
            ConnectError::ProxyIo {
                stage: Stage::ProxyTcp,
                source: io::Error::from(io::ErrorKind::ConnectionRefused),
            },
            ErrorCode::ProxyUnreachable,
        ),
        (
            ConnectError::ProxyIo {
                stage: Stage::ConnectReply,
                source: io::Error::from(io::ErrorKind::ConnectionReset),
            },
            ErrorCode::ProxyTimeout,
        ),
        (
            ConnectError::Reply(Rep::NotAllowed),
            ErrorCode::ProxyRejected,
        ),
        (
            ConnectError::ProxyProtocol("bad version"),
            ErrorCode::ProxyRejected,
        ),
    ];
    for (error, code) in cases {
        let api_error = connect_error(&error, "tokyo");
        assert_eq!(api_error.code, code, "{error:?}");
        assert_eq!(api_error.param("proxy"), Some("tokyo"));
    }
}

#[test]
fn configs_carry_credentials_without_showing_them() {
    let proxy = Proxy {
        id: ProxyId::generate(),
        name: ProxyName::parse("tokyo").unwrap(),
        host: Host::parse("::1").unwrap(),
        port: NonZeroU16::new(1080).unwrap(),
        has_credentials: true,
        protocol: cm_model::ProxyProtocol::Socks5,
        detail: None,
        front_id: None,
        created_at: Timestamp::UNIX_EPOCH,
        updated_at: Timestamp::UNIX_EPOCH,
    };
    let credentials = ProxyCredentials {
        username: "user".into(),
        password: "hunter2-secret".into(),
    };
    let config = config(&proxy, Some(&credentials));
    assert_eq!(config.host, "::1");
    assert_eq!(config.port, 1080);
    assert_eq!(
        config.auth.as_ref().unwrap().password.as_str(),
        "hunter2-secret"
    );
    assert!(!format!("{config:?}").contains("hunter2-secret"));
}

#[test]
fn failures_reported_by_the_proxy_engine_are_the_node_s() {
    let refused = || ConnectError::ProxyIo {
        stage: Stage::ProxyTcp,
        source: io::Error::from(io::ErrorKind::ConnectionRefused),
    };
    let cases = [
        (
            ConnectError::Reply(Rep::ConnectionRefused),
            ErrorCode::ProxyUnreachable,
        ),
        (
            ConnectError::Reply(Rep::GeneralFailure),
            ErrorCode::ProxyUnreachable,
        ),
        (
            ConnectError::Reply(Rep::NotAllowed),
            ErrorCode::ProxyUnreachable,
        ),
        (
            ConnectError::ProxyIo {
                stage: Stage::ConnectReply,
                source: io::Error::from(io::ErrorKind::UnexpectedEof),
            },
            ErrorCode::ProxyUnreachable,
        ),
        (
            ConnectError::Timeout(Stage::ConnectReply),
            ErrorCode::ProxyTimeout,
        ),
        // The engine itself not answering, or refusing its own credentials.
        (refused(), ErrorCode::ProxyCoreFailed),
        (ConnectError::AuthRejected, ErrorCode::ProxyCoreFailed),
        (
            ConnectError::Timeout(Stage::Handshake),
            ErrorCode::ProxyCoreFailed,
        ),
    ];
    for (error, code) in cases {
        let api_error = relay_connect_error(&error, "tokyo");
        assert_eq!(api_error.code, code, "{error:?}");
        assert_ne!(api_error.code, ErrorCode::ProxyRejected);
        assert_eq!(api_error.param("proxy"), Some("tokyo"));
    }
    assert_eq!(relay_timeout("tokyo").code, ErrorCode::ProxyTimeout);
}

#[tokio::test]
async fn a_check_through_the_engine_never_blames_the_destination() {
    let socks = MockSocks::start().await;
    for host in [
        "trace.cm-test.invalid",
        "ip.cm-test.invalid",
        "checkip.cm-test.invalid",
    ] {
        socks.reply(host, 80, SocksReply::Refuse(0x05));
    }
    let (exit, geolocation) = services();
    let endpoint = Endpoint {
        config: socks.proxy(),
        lease: None,
    };
    let exits = ExitWatch::new(Duration::MAX);
    let question = Question::test("node", &exits);
    // A SOCKS5 server refusing the destination is the destination's doing…
    let error = check_through(&endpoint, &exit, &geolocation, question)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::ProxyRejected);
    // …but the engine says the same when the node is down.
    let error = checked(
        &socks.proxy(),
        ProxyKind::Relay,
        &exit,
        &geolocation,
        question,
    )
    .await
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::ProxyUnreachable);
}
