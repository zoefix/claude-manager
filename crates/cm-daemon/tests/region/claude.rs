//! The exit that counts is the one Claude sees. Its own site tells, and is asked as seldom as
//! possible (`docs/security.md`); here an address that only the mock proxies answer for stands
//! for it.

use cm_client::Client;
use cm_daemon::RegionTiming;
use cm_instance::testing::MockSocks;
use cm_model::ProxyId;
use cm_proto::{InstancePatch, ProxyCheck, ProxyLocationChange, ProxyTarget, RecheckProxy, method};

use crate::common::eventually;
use crate::exits::{
    BERLIN, CHICAGO, TOKYO, TOKYO_TOO, asks, checks, claude_sees, exits_at, only_others_see,
    others_see,
};
use crate::running::move_proxy;
use crate::support::{
    NEVER, launch, launch_with, patient, proxy, restless, running_follower, start, until_saved,
    update, view,
};
use crate::switch::{Line, Switch};

/// How often in a row Claude's site is asked soon while it says nothing.
const TRIES: usize = 3;

/// What a person who tests the proxy is told.
async fn tested(client: &Client, id: ProxyId) -> ProxyCheck {
    client
        .call::<method::ProxyTest>(ProxyTarget { id })
        .await
        .unwrap()
}

/// What the app is told when it asks by itself.
async fn rechecked(client: &Client, id: ProxyId) -> ProxyCheck {
    client
        .call::<method::ProxyRecheck>(RecheckProxy {
            id,
            providers: None,
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn an_account_goes_by_the_exit_that_claude_sees() {
    let daemon = launch(restless()).await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    claude_sees(&socks, &CHICAGO);
    others_see(&socks, &TOKYO);
    let proxy = proxy(&client, "By site", socks.address()).await;
    let id = running_follower(&client, "Work", proxy).await.id;

    // Claude's site told once, and that holds.
    let before = checks(&socks);
    eventually(|| async { checks(&socks) >= before + 3 }).await;
    let account = view(&client, id).await.instance;
    assert_eq!(account.environment, CHICAGO.environment());
    assert_eq!(asks(&socks), 1);

    let found = tested(&client, proxy).await;
    assert!(found.is_split);
    assert_eq!(found.exit_ip, CHICAGO.ip);
    assert_eq!(found.others_ip, None, "the exit of another way");
    assert_eq!(found.country.as_deref(), Some("US"));
    assert_eq!(asks(&socks), 2);
    daemon.stop().await;
}

#[tokio::test]
async fn an_account_starts_while_claudes_site_says_nothing() {
    let daemon = launch(restless()).await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    only_others_see(&socks, &TOKYO);
    let proxy = proxy(&client, "Tokyo", socks.address()).await;
    let account = running_follower(&client, "Work", proxy).await;
    assert_eq!(account.environment, TOKYO.environment());
    assert!(account.is_timezone_settled);

    // It is asked a few times soon, and then left alone.
    eventually(|| async { asks(&socks) == TRIES }).await;
    let before = checks(&socks);
    eventually(|| async { checks(&socks) >= before + 3 }).await;
    let found = rechecked(&client, proxy).await;
    assert!(!found.is_split);
    assert_eq!(found.exit_ip, TOKYO.ip);
    assert_eq!(found.others_ip, None);
    assert_eq!(asks(&socks), TRIES);
    daemon.stop().await;
}

/// The usual services do not answer through such a proxy.
#[tokio::test]
async fn accounts_start_behind_a_proxy_that_lets_only_claudes_site_through() {
    let daemon = launch(restless()).await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    claude_sees(&socks, &CHICAGO);
    let proxy = proxy(&client, "Claude only", socks.address()).await;
    let work = running_follower(&client, "Work", proxy).await;
    assert_eq!(work.environment, CHICAGO.environment());

    let before = checks(&socks);
    eventually(|| async { checks(&socks) >= before + 4 }).await;
    let home = running_follower(&client, "Home", proxy).await;
    assert_eq!(home.environment, CHICAGO.environment());
    assert_eq!(asks(&socks), 1);
    daemon.stop().await;
}

#[tokio::test]
async fn only_a_persons_test_asks_claudes_site_every_time() {
    let daemon = launch(patient()).await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    exits_at(&socks, &TOKYO);
    let proxy = proxy(&client, "Tokyo", socks.address()).await;
    for times in 1..=3 {
        let found = rechecked(&client, proxy).await;
        assert_eq!(found.exit_ip, TOKYO.ip);
        assert_eq!(found.others_ip, None, "one address for all sites");
        assert_eq!((checks(&socks), asks(&socks)), (times, 1));
    }
    for times in 1..=2 {
        tested(&client, proxy).await;
        assert_eq!((checks(&socks), asks(&socks)), (3 + times, 1 + times));
    }
    daemon.stop().await;
}

/// Other sites see no difference between the two.
#[tokio::test]
async fn claudes_site_is_asked_at_once_through_another_proxy() {
    let daemon = launch(patient()).await;
    let client = daemon.client().await;
    let (here, there) = (MockSocks::start().await, MockSocks::start().await);
    exits_at(&here, &TOKYO);
    claude_sees(&there, &CHICAGO);
    others_see(&there, &TOKYO);
    let first = proxy(&client, "Tokyo", here.address()).await;
    let second = proxy(&client, "By site", there.address()).await;
    let id = running_follower(&client, "Work", first).await.id;

    let patch = InstancePatch {
        proxy_id: Some(second),
        ..InstancePatch::default()
    };
    update(&client, id, patch).await;
    until_saved(&daemon, id, CHICAGO.environment()).await;
    assert_eq!((asks(&here), asks(&there)), (1, 1));
    daemon.stop().await;
}

#[tokio::test]
async fn claudes_site_is_asked_at_once_when_a_proxy_is_set_another_way() {
    let daemon = launch(patient()).await;
    let client = daemon.client().await;
    let (here, there) = (MockSocks::start().await, MockSocks::start().await);
    exits_at(&here, &TOKYO);
    claude_sees(&there, &CHICAGO);
    others_see(&there, &TOKYO);
    let proxy = proxy(&client, "Travelling", here.address()).await;
    let id = running_follower(&client, "Work", proxy).await.id;

    move_proxy(&client, proxy, there.address().port()).await;
    until_saved(&daemon, id, CHICAGO.environment()).await;
    assert_eq!((asks(&here), asks(&there)), (1, 1));
    daemon.stop().await;
}

/// What other sites see is the same before and after.
#[tokio::test]
async fn claudes_site_is_asked_again_after_an_outage() {
    let daemon = launch(restless()).await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    exits_at(&socks, &TOKYO);
    let line = Switch::before(&socks, Line::Up).await;
    let proxy = proxy(&client, "Travelling", line.address()).await;
    let account = running_follower(&client, "Work", proxy).await;
    assert_eq!(account.environment, TOKYO.environment());

    line.set(Line::Down);
    let met = line.met();
    eventually(|| async { line.met() >= met + 3 }).await;
    claude_sees(&socks, &CHICAGO);
    line.set(Line::Up);
    until_saved(&daemon, account.id, CHICAGO.environment()).await;
    daemon.stop().await;
}

#[tokio::test]
async fn a_confirmed_time_zone_changes_without_claudes_word_only_after_several_tries() {
    let daemon = launch(restless()).await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    exits_at(&socks, &TOKYO);
    let proxy = proxy(&client, "Travelling", socks.address()).await;
    let account = running_follower(&client, "Work", proxy).await;
    assert_eq!(account.environment, TOKYO.environment());
    assert_eq!(asks(&socks), 1);

    only_others_see(&socks, &BERLIN);
    until_saved(&daemon, account.id, BERLIN.environment()).await;
    assert_eq!(asks(&socks), 1 + TRIES);
    daemon.stop().await;
}

#[tokio::test]
async fn what_only_other_sites_see_starts_a_new_account_and_leaves_a_confirmed_one() {
    let daemon = launch(RegionTiming {
        retries: [NEVER; 5],
        fresh: NEVER,
        ..patient()
    })
    .await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    exits_at(&socks, &TOKYO);
    let proxy = proxy(&client, "Travelling", socks.address()).await;
    let work = running_follower(&client, "Work", proxy).await.id;

    only_others_see(&socks, &BERLIN);
    let found = rechecked(&client, proxy).await;
    assert_eq!(found.exit_ip, BERLIN.ip);
    let home = running_follower(&client, "Home", proxy).await;
    assert_eq!(home.environment, BERLIN.environment());
    let account = view(&client, work).await.instance;
    assert_eq!(account.environment, TOKYO.environment());

    claude_sees(&socks, &BERLIN);
    rechecked(&client, proxy).await;
    until_saved(&daemon, work, BERLIN.environment()).await;
    daemon.stop().await;
}

#[tokio::test]
async fn a_persons_correction_never_waits_for_claudes_site() {
    let daemon = launch(RegionTiming {
        retries: [NEVER; 5],
        fresh: NEVER,
        ..patient()
    })
    .await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    exits_at(&socks, &TOKYO);
    let proxy = proxy(&client, "Travelling", socks.address()).await;
    let id = running_follower(&client, "Work", proxy).await.id;
    only_others_see(&socks, &BERLIN);
    let found = rechecked(&client, proxy).await;
    assert_eq!(found.exit_ip, BERLIN.ip);

    let correction = BERLIN.corrected_to(&CHICAGO);
    let patch = InstancePatch {
        proxy_location_override: Some(ProxyLocationChange::Set(Box::new(correction))),
        ..InstancePatch::default()
    };
    update(&client, id, patch).await;
    until_saved(&daemon, id, CHICAGO.environment()).await;
    daemon.stop().await;
}

/// Versions before this one asked only the usual services.
#[tokio::test]
async fn an_account_confirmed_earlier_stays_as_it_is_when_claude_sees_the_same_place() {
    let socks = MockSocks::start().await;
    only_others_see(&socks, &TOKYO);
    let daemon = launch(patient()).await;
    let client = daemon.client().await;
    let proxy = proxy(&client, "Tokyo", socks.address()).await;
    let earlier = running_follower(&client, "Work", proxy).await;
    assert_eq!(earlier.environment, TOKYO.environment());
    eventually(|| async { asks(&socks) == TRIES }).await;
    drop(client);
    let dir = daemon.stop().await;

    claude_sees(&socks, &TOKYO_TOO);
    let before = checks(&socks);
    let daemon = launch_with(dir, restless(), |_| {}).await;
    let client = daemon.client().await;
    start(&client, earlier.id).await.unwrap();
    eventually(|| async { checks(&socks) >= before + 3 }).await;
    assert_eq!(asks(&socks), TRIES + 1);
    let account = view(&client, earlier.id).await.instance;
    assert_eq!(account.environment, earlier.environment);
    assert_eq!(account.updated_at, earlier.updated_at);
    daemon.stop().await;
}

/// A person corrected the address that was shown before Claude's site told another one.
#[tokio::test]
async fn a_correction_holds_when_claude_sees_another_address_of_the_same_way_out() {
    let daemon = launch(restless()).await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    only_others_see(&socks, &TOKYO);
    let proxy = proxy(&client, "Tokyo", socks.address()).await;
    let id = running_follower(&client, "Work", proxy).await.id;
    let correction = TOKYO.corrected_to(&BERLIN);
    let patch = InstancePatch {
        proxy_location_override: Some(ProxyLocationChange::Set(Box::new(correction))),
        ..InstancePatch::default()
    };
    update(&client, id, patch).await;
    until_saved(&daemon, id, BERLIN.environment()).await;

    // Whoever asks is told both addresses, and so can tell that the correction counts here.
    claude_sees(&socks, &TOKYO_TOO);
    for found in [
        tested(&client, proxy).await,
        rechecked(&client, proxy).await,
    ] {
        assert!(!found.is_split);
        assert_eq!(found.exit_ip, TOKYO_TOO.ip);
        assert_eq!(found.others_ip.as_deref(), Some(TOKYO.ip));
    }
    let before = checks(&socks);
    eventually(|| async { checks(&socks) >= before + 2 }).await;
    let account = view(&client, id).await.instance;
    assert_eq!(account.environment, BERLIN.environment());
    let correction = account.proxy_location_override.unwrap();
    assert_eq!(correction.exit_ip, TOKYO.ip, "as the person made it");
    daemon.stop().await;
}
