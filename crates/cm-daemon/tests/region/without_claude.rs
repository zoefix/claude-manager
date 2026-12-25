//! Accounts without Claude go by the exit that other sites see. Claude's own site is never asked
//! for them (`docs/security.md`), only for the sake of one that has it.

use std::net::SocketAddr;

use cm_client::Client;
use cm_instance::testing::MockSocks;
use cm_model::{Instance, Provider, ProxyId};
use cm_proto::{
    AddProvider, DraftProxy, NewInstance, ProxyTarget, RecheckProxy, RemoveProvider, method,
};

use crate::common::codex::window;
use crate::common::eventually;
use crate::exits::{BERLIN, TOKYO, asks, checks, claudes_site_names, exits_in_the_country_of};
use crate::support::{
    launch, new_account, patient, proxy, restless, running_follower, start, until_saved, view,
};

/// A proxy that takes Claude to Berlin and everybody else to Tokyo; the country alone tells the
/// time zone of both.
async fn by_site() -> MockSocks {
    let socks = MockSocks::start().await;
    exits_in_the_country_of(&socks, &TOKYO);
    claudes_site_names(&socks, &BERLIN);
    socks
}

/// An account that has these and follows `proxy`, up already.
async fn running_with(
    client: &Client,
    name: &str,
    proxy: ProxyId,
    providers: &[Provider],
) -> Instance {
    let new = NewInstance {
        has_claude: providers.contains(&Provider::Claude),
        has_codex: providers.contains(&Provider::Codex),
        ..new_account(name, Some(proxy))
    };
    let created = client.call::<method::InstanceCreate>(new).await.unwrap();
    let id = created.instance.id;
    start(client, id).await.unwrap();
    view(client, id).await.instance
}

/// The app's own look at `proxy`, for the accounts that go through it or for these agents.
fn looked_at(id: ProxyId, providers: Option<&[Provider]>) -> RecheckProxy {
    RecheckProxy {
        id,
        providers: providers.map(<[_]>::to_vec),
    }
}

/// The same of a proxy that is not saved yet.
fn typed(address: SocketAddr, providers: Option<&[Provider]>) -> DraftProxy {
    DraftProxy {
        host: address.ip().to_string(),
        port: address.port(),
        credentials: None,
        link: None,
        saved: None,
        front: None,
        providers: providers.map(<[_]>::to_vec),
    }
}

#[tokio::test]
async fn one_that_has_codex_alone_goes_by_what_other_sites_see() {
    let daemon = launch(restless()).await;
    let client = window(&daemon).await;
    let socks = by_site().await;
    let address = socks.address();
    let proxy = proxy(&client, "By site", address).await;
    let account = running_with(&client, "Work", proxy, &[Provider::Codex]).await;
    assert_eq!(account.environment, TOKYO.environment());
    assert!(account.is_timezone_settled);

    let before = checks(&socks);
    eventually(|| async { checks(&socks) >= before + 3 }).await;
    let target = ProxyTarget { id: proxy };
    let tested = client.call::<method::ProxyTest>(target).await;
    let rechecked = client
        .call::<method::ProxyRecheck>(looked_at(proxy, None))
        .await;
    // Nor is it asked through a proxy that no account has yet: all there are do without Claude.
    let drafted = client
        .call::<method::ProxyTestDraft>(typed(address, None))
        .await;
    for found in [tested, rechecked, drafted] {
        let found = found.unwrap();
        assert_eq!(found.exit_ip, TOKYO.ip);
        assert!(!found.is_split);
    }
    assert_eq!(asks(&socks), 0);
    daemon.stop().await;
}

#[tokio::test]
async fn one_with_claude_on_the_same_proxy_makes_claudes_sight_count_for_both() {
    let daemon = launch(patient()).await;
    let client = window(&daemon).await;
    let socks = by_site().await;
    let proxy = proxy(&client, "By site", socks.address()).await;
    let work = running_with(&client, "Work", proxy, &[Provider::Codex]).await;
    assert_eq!(work.environment, TOKYO.environment());
    assert_eq!(asks(&socks), 0);

    let home = running_follower(&client, "Home", proxy).await;
    assert_eq!(home.environment, BERLIN.environment());
    until_saved(&daemon, work.id, BERLIN.environment()).await;
    assert_eq!(asks(&socks), 1);
    daemon.stop().await;
}

/// Where both kinds of look see the proxy exit for these agents.
async fn seen_by(
    client: &Client,
    socks: &MockSocks,
    saved: ProxyId,
    picked: &[Provider],
) -> String {
    let look = looked_at(saved, Some(picked));
    let looked = client.call::<method::ProxyRecheck>(look).await.unwrap();
    let draft = typed(socks.address(), Some(picked));
    let drafted = client.call::<method::ProxyTestDraft>(draft).await.unwrap();
    assert_eq!(looked.exit_ip, drafted.exit_ip);
    looked.exit_ip
}

/// As the window does in which a person picks the agents of an account that is about to be made,
/// whatever those of the accounts there are.
#[tokio::test]
async fn a_look_for_the_agents_somebody_picks_asks_for_nobody_else() {
    let daemon = launch(patient()).await;
    let client = window(&daemon).await;
    for (has, own) in [(Provider::Claude, BERLIN), (Provider::Codex, TOKYO)] {
        let socks = by_site().await;
        let saved = proxy(&client, &format!("For {has}"), socks.address()).await;
        let account = running_with(&client, &format!("Has {has}"), saved, &[has]).await;
        assert_eq!(account.environment, own.environment());

        let before = asks(&socks);
        for others in [vec![], vec![Provider::Codex]] {
            let seen = seen_by(&client, &socks, saved, &others).await;
            assert_eq!(seen, TOKYO.ip, "{others:?}");
        }
        assert_eq!(asks(&socks), before);
        for with_claude in [vec![Provider::Claude], Provider::ALL.to_vec()] {
            let seen = seen_by(&client, &socks, saved, &with_claude).await;
            assert_eq!(seen, BERLIN.ip, "{with_claude:?}");
        }
        // Each draft asks for itself; what Claude's site told of the saved one holds.
        assert_eq!(asks(&socks), 3);
        let account = view(&client, account.id).await.instance;
        assert_eq!(account.environment, own.environment());
    }
    daemon.stop().await;
}

/// What the proxy does is the same all along.
#[tokio::test]
async fn the_exit_is_looked_at_again_once_claude_goes_and_once_it_is_back() {
    let daemon = launch(patient()).await;
    let client = window(&daemon).await;
    let socks = by_site().await;
    let proxy = proxy(&client, "By site", socks.address()).await;
    let account = running_with(&client, "Work", proxy, &Provider::ALL).await;
    assert_eq!(account.environment, BERLIN.environment());

    let instance = account.id.to_string();
    let removal = RemoveProvider {
        instance: instance.clone(),
        provider: Provider::Claude,
        deletes_records: false,
    };
    client
        .call::<method::InstanceRemoveProvider>(removal)
        .await
        .unwrap();
    until_saved(&daemon, account.id, TOKYO.environment()).await;

    let addition = AddProvider {
        instance,
        provider: Provider::Claude,
    };
    client
        .call::<method::InstanceAddProvider>(addition)
        .await
        .unwrap();
    until_saved(&daemon, account.id, BERLIN.environment()).await;
    assert_eq!(asks(&socks), 1, "what Claude's site told still holds");
    daemon.stop().await;
}
