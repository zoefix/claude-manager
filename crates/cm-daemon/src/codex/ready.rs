//! Bringing an account to where a conversation with its Codex can begin.

use cm_model::{Instance, Provider};
use cm_proto::{ApiError, provider};

use crate::auth::Auth;
use crate::instance::{InstanceHandle, not_running, up};

/// Has Linux up, Codex installed and its service listening, for a conversation that is about to
/// open in `folder` when there is one. Not for an account without Codex, nor for one that may not
/// start: neither gets as far as Linux.
pub(super) async fn reach(
    instance: &Instance,
    handle: &InstanceHandle,
    auth: &Auth,
    folder: Option<&str>,
) -> Result<(), ApiError> {
    if !instance.has(Provider::Codex) {
        return Err(provider::missing(Provider::Codex));
    }
    let _linux = up(instance, handle, auth).await?;
    let account = handle.account().ok_or_else(|| not_running(instance))?;
    match folder {
        Some(folder) => account.codex_ready_in(folder).await,
        None => account.codex_ready().await,
    }
}

#[cfg(all(test, feature = "fake", unix))]
#[path = "ready_tests.rs"]
mod tests;
