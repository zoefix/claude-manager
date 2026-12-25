use super::*;
use crate::instance::fixtures::instance;

/// An account on `proxy` that has Claude, or Codex alone.
fn account(proxy: ProxyId, has_claude: bool) -> Instance {
    Instance {
        proxy_id: Some(proxy),
        has_claude,
        has_codex: !has_claude,
        ..instance()
    }
}

#[test]
fn each_agent_has_its_own_say_in_whose_sight_counts() {
    assert!(go_by_claude(&[Provider::Claude]));
    assert!(!go_by_claude(&[Provider::Codex]));
    assert!(go_by_claude(&[Provider::Codex, Provider::Claude]));
    assert!(!go_by_claude(&[]), "nobody is asked for nobody");
}

#[test]
fn claude_is_used_through_a_proxy_once_an_account_there_has_it() {
    let (first, second) = (ProxyId::generate(), ProxyId::generate());
    let (claude, codex) = (account(first, true), account(second, false));
    let accounts = [claude, codex];
    assert!(is_claude_behind(Some(first), &accounts));
    assert!(!is_claude_behind(Some(second), &accounts));

    let accounts = [account(second, false), account(second, true)];
    assert!(is_claude_behind(Some(second), &accounts), "they share it");
}

#[test]
fn a_proxy_nobody_has_yet_is_like_the_others() {
    let (first, second) = (ProxyId::generate(), ProxyId::generate());
    let (claude, codex) = (account(first, true), account(second, false));
    for free in [None, Some(ProxyId::generate())] {
        assert!(is_claude_behind(free, &[]), "there is no account at all");
        assert!(is_claude_behind(free, &[claude.clone(), codex.clone()]));
        assert!(!is_claude_behind(free, std::slice::from_ref(&codex)));
    }

    // Having no proxy yet is not the same as having this one.
    let without = Instance {
        proxy_id: None,
        ..codex
    };
    assert!(is_claude_behind(None, &[claude, without]));
}
