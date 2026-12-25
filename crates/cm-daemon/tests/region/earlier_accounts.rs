//! Accounts from before the daemon kept whether they follow their proxy. Their first start
//! waits a little for the app to say what it had recorded.

use std::net::SocketAddr;
use std::num::NonZeroU16;
use std::time::Duration;

use cm_client::Client;
use cm_daemon::RegionTiming;
use cm_instance::testing::MockSocks;
use cm_model::{
    HardwareProfile, Host, InstanceId, InstanceName, Proxy, ProxyId, ProxyName, ProxyProtocol,
    Resources,
};
use cm_store::{NewInstanceRecord, Store};
use jiff::Timestamp;
use tempfile::TempDir;

use crate::common::{TestDaemon, eventually};
use crate::exits::{BERLIN, TOKYO, checks, environment, exits_at, lookups};
use crate::support::{
    begin, held_back, launch_with, patient, rename, restless, running_follower, say_follows, start,
    until_running, until_saved, view,
};

const TIMEZONE: &str = "Asia/Taipei";
const LOCALE: &str = "zh_TW.UTF-8";

struct Earlier {
    daemon: TestDaemon,
    client: Client,
    socks: MockSocks,
    proxy: ProxyId,
    id: InstanceId,
}

/// One earlier account on a proxy that exits in Tokyo.
async fn earlier(region: RegionTiming) -> Earlier {
    let socks = MockSocks::start().await;
    exits_at(&socks, &TOKYO);
    let address = socks.address();
    let mut made = None;
    let daemon = launch_with(TempDir::new().unwrap(), region, |store| {
        made = Some(account_from_before(store, address));
    })
    .await;
    let (proxy, id) = made.unwrap();
    let client = daemon.client().await;
    let account = view(&client, id).await.instance;
    assert_eq!(account.follow_proxy_region, None);
    assert!(!account.is_timezone_settled);
    Earlier {
        daemon,
        client,
        socks,
        proxy,
        id,
    }
}

/// As an upgrade leaves it: nothing says whether its time zone was somebody's choice.
fn account_from_before(store: &mut Store, address: SocketAddr) -> (ProxyId, InstanceId) {
    let now = Timestamp::now();
    let proxy = Proxy {
        id: ProxyId::generate(),
        name: ProxyName::parse("Tokyo").unwrap(),
        host: Host::parse(&address.ip().to_string()).unwrap(),
        port: NonZeroU16::new(address.port()).unwrap(),
        has_credentials: false,
        protocol: ProxyProtocol::Socks5,
        detail: None,
        front_id: None,
        created_at: now,
        updated_at: now,
    };
    store.create_proxy(&proxy).unwrap();
    let account = store
        .create_instance(NewInstanceRecord {
            id: InstanceId::generate(),
            name: InstanceName::parse("Work").unwrap(),
            color: None,
            proxy_id: Some(proxy.id),
            environment: environment(TIMEZONE, LOCALE),
            resources: Resources::DEFAULT,
            hardware: HardwareProfile::default(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            disk_location: None,
            has_claude: true,
            has_codex: false,
            created_at: now,
        })
        .unwrap();
    (proxy.id, account.id)
}

#[tokio::test]
async fn one_that_followed_follows_with_its_language_too() {
    let Earlier {
        daemon,
        client,
        socks,
        id,
        ..
    } = earlier(patient()).await;
    begin(&client, id).await;
    // Its exit is known by now, and still the app's word is waited for.
    eventually(|| async { lookups(&socks) > 0 }).await;
    assert_eq!(view(&client, id).await.status.state, held_back());

    say_follows(&client, id, true).await;
    let account = until_running(&client, id).await;
    assert_eq!(account.environment, TOKYO.environment());
    assert_eq!(account.follow_proxy_region, Some(true));
    assert!(account.is_timezone_settled);
    daemon.stop().await;
}

#[tokio::test]
async fn one_with_a_chosen_time_zone_keeps_it() {
    let Earlier {
        daemon,
        client,
        socks,
        proxy,
        id,
    } = earlier(restless()).await;
    begin(&client, id).await;
    say_follows(&client, id, false).await;
    let account = until_running(&client, id).await;
    assert_eq!(account.environment, environment(TIMEZONE, LOCALE));
    assert_eq!(account.follow_proxy_region, Some(false));
    assert!(account.is_timezone_settled);

    let follower = running_follower(&client, "Home", proxy).await.id;
    exits_at(&socks, &BERLIN);
    until_saved(&daemon, follower, BERLIN.environment()).await;
    let before = checks(&socks);
    eventually(|| async { checks(&socks) >= before + 2 }).await;
    let account = view(&client, id).await.instance;
    assert_eq!(account.environment, environment(TIMEZONE, LOCALE));
    daemon.stop().await;
}

/// An app too old to say it, or none at all: the time zone is made right, the language stays.
#[tokio::test]
async fn one_nobody_speaks_for_gets_the_time_zone_and_can_still_have_its_own_back() {
    let Earlier {
        daemon,
        client,
        socks: _socks,
        id,
        ..
    } = earlier(RegionTiming {
        word_limit: Duration::from_millis(200),
        ..patient()
    })
    .await;
    start(&client, id).await.unwrap();
    let account = view(&client, id).await.instance;
    assert_eq!(account.environment, environment(TOKYO.timezone, LOCALE));
    assert!(account.is_timezone_settled);
    assert_eq!(
        account.follow_proxy_region, None,
        "the app may still say it"
    );
    let renamed = rename(&client, id, "Office").await;
    assert_eq!(renamed.follow_proxy_region, None);
    assert!(renamed.is_timezone_settled);

    let account = say_follows(&client, id, false).await;
    assert_eq!(account.environment, environment(TIMEZONE, LOCALE));
    assert_eq!(account.follow_proxy_region, Some(false));
    assert!(account.is_timezone_settled);
    daemon.stop().await;
}

#[tokio::test]
async fn one_that_followed_without_a_word_gets_its_language_once_the_app_says_so() {
    let Earlier {
        daemon,
        client,
        socks: _socks,
        id,
        ..
    } = earlier(RegionTiming {
        word_limit: Duration::from_millis(200),
        ..patient()
    })
    .await;
    start(&client, id).await.unwrap();
    let account = say_follows(&client, id, true).await;
    assert_eq!(account.follow_proxy_region, Some(true));
    drop(client);
    until_saved(&daemon, id, TOKYO.environment()).await;
    daemon.stop().await;
}
