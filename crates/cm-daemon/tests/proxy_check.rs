//! `proxy.test` and `proxy.testDraft` through a SOCKS5 proxy on 127.0.0.1 that answers the
//! address lookup itself; nothing leaves the Mac.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_instance::testing::{MockSocks, SocksReply};
use cm_model::ProxyCredentials;
use cm_proto::method;
use cm_proto::{
    CredentialsChange, DraftProxy, ErrorCode, FrontChange, NewProxy, ProxyTarget, UpdateProxy,
};
use common::real::{CLAUDE_HOST, RealDaemon, TRACE_HOST};

const TRACE: &str = "fl=1\nip=203.0.113.7\nloc=JP\n";

#[tokio::test]
async fn a_saved_proxy_reports_its_exit_address() {
    let daemon = RealDaemon::start().await;
    let client = daemon.client().await;
    let socks = MockSocks::with_credentials("user", "s3cret pass").await;
    socks.reply(TRACE_HOST, 80, SocksReply::Http(TRACE.into()));
    let proxy = client
        .call::<method::ProxyCreate>(NewProxy {
            name: "tokyo".into(),
            host: "127.0.0.1".into(),
            port: socks.address().port(),
            link: None,
            credentials: Some(ProxyCredentials {
                username: "user".into(),
                password: "s3cret pass".into(),
            }),
            front: None,
        })
        .await
        .unwrap();
    let check = client
        .call::<method::ProxyTest>(ProxyTarget { id: proxy.id })
        .await
        .unwrap();
    assert_eq!(check.exit_ip, "203.0.113.7");
    assert_eq!(check.country.as_deref(), Some("JP"));
    assert!(
        socks
            .connects()
            .iter()
            .all(|connect| connect.is_domain || connect.host == CLAUDE_HOST)
    );

    client
        .call::<method::ProxyUpdate>(UpdateProxy {
            id: proxy.id,
            patch: Default::default(),
            credentials: CredentialsChange::Set(ProxyCredentials {
                username: "user".into(),
                password: "wrong".into(),
            }),
            front: FrontChange::Keep,
        })
        .await
        .unwrap();
    let refused = client
        .call::<method::ProxyTest>(ProxyTarget { id: proxy.id })
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::ProxyAuthFailed);
    assert_eq!(refused.param("proxy"), Some("tokyo"));
    assert!(!format!("{refused:?}").contains("wrong"));
    daemon.stop().await;
}

#[tokio::test]
async fn draft_settings_are_checked_before_saving() {
    let daemon = RealDaemon::start().await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    socks.reply(TRACE_HOST, 80, SocksReply::Http(TRACE.into()));
    let draft = |port: u16| DraftProxy {
        host: "127.0.0.1".into(),
        port,
        credentials: None,
        link: None,
        saved: None,
        front: None,
        providers: None,
    };
    let check = client
        .call::<method::ProxyTestDraft>(draft(socks.address().port()))
        .await
        .unwrap();
    assert_eq!(check.exit_ip, "203.0.113.7");
    assert!(
        client
            .call::<method::ProxyList>(())
            .await
            .unwrap()
            .is_empty(),
        "nothing is saved"
    );

    socks.reply(TRACE_HOST, 80, SocksReply::Refuse(0x02));
    let refused = client
        .call::<method::ProxyTestDraft>(draft(socks.address().port()))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::ProxyRejected);
    assert_eq!(
        refused.param("proxy"),
        Some(format!("127.0.0.1:{}", socks.address().port()).as_str())
    );

    let address = socks.address();
    drop(socks);
    let unreachable = client
        .call::<method::ProxyTestDraft>(draft(address.port()))
        .await
        .unwrap_err();
    assert!(
        matches!(
            unreachable.code,
            ErrorCode::ProxyUnreachable | ErrorCode::ProxyTimeout
        ),
        "{unreachable:?}"
    );
    let invalid = client
        .call::<method::ProxyTestDraft>(DraftProxy {
            host: "not a host".into(),
            port: 1080,
            credentials: None,
            link: None,
            saved: None,
            front: None,
            providers: None,
        })
        .await
        .unwrap_err();
    assert_eq!(invalid.code, ErrorCode::InvalidHost);
    daemon.stop().await;
}

#[tokio::test]
async fn a_working_proxy_whose_exit_address_cant_be_told_is_not_blamed() {
    let daemon = RealDaemon::start().await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    // The proxy connects to the address service, but nothing answers with an address.
    socks.reply(TRACE_HOST, 80, SocksReply::Http("fl=1\nloc=JP\n".into()));
    let error = client
        .call::<method::ProxyTestDraft>(DraftProxy {
            host: "127.0.0.1".into(),
            port: socks.address().port(),
            credentials: None,
            link: None,
            saved: None,
            front: None,
            providers: None,
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::ExitIpUnavailable);
    assert_eq!(
        error.param("proxy"),
        Some(format!("127.0.0.1:{}", socks.address().port()).as_str())
    );
    assert!(
        error
            .param("detail")
            .is_some_and(|detail| !detail.is_empty())
    );
    daemon.stop().await;
}
