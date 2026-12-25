//! Whether Claude is used through a proxy. Where it is, the exit that Claude sees counts for
//! every account on the proxy; elsewhere what other sites see does, and Claude's site is never
//! asked.

use cm_model::{Instance, Provider, ProxyId};
use cm_proto::ApiError;

use crate::daemon::Daemon;

/// Whether one of these agents goes by where Claude sees the proxy exit. Each has its own say in
/// whom to ask: a site of its own, or the usual services alone, which are asked for everybody.
pub(crate) fn go_by_claude(providers: &[Provider]) -> bool {
    providers.iter().any(|provider| match provider {
        Provider::Claude => true,
        Provider::Codex => false,
    })
}

/// Whether an account that has Claude goes through `proxy`; `None` stands for settings that are
/// not saved.
pub(crate) async fn is_for_claude(
    daemon: &Daemon,
    proxy: Option<ProxyId>,
) -> Result<bool, ApiError> {
    let accounts = daemon.store.call(|store| store.list_instances()).await?;
    Ok(is_claude_behind(proxy, &accounts))
}

/// Before anybody goes through a proxy, it is taken for one like the others: Claude is used
/// through it unless every account there is does without.
fn is_claude_behind(proxy: Option<ProxyId>, accounts: &[Instance]) -> bool {
    let mut behind = accounts
        .iter()
        .filter(|account| proxy.is_some() && account.proxy_id == proxy)
        .peekable();
    if behind.peek().is_some() {
        behind.any(|account| account.has_claude)
    } else {
        accounts.is_empty() || accounts.iter().any(|account| account.has_claude)
    }
}

#[cfg(all(test, feature = "fake", unix))]
#[path = "claude_tests.rs"]
mod tests;
