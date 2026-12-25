//! What the rest of the app asks of an account's Codex: to be ready for a conversation, to rest
//! while there is none, and to be gone.

use std::future::Future;
use std::sync::Arc;

use super::{Codex, CodexError, CodexInstall, install, remove as removal, service};
use crate::error::{InstanceError, Result};
use crate::machine::Machine;
use crate::runtime::Inner;

/// Waits until it is installed, then until its service listens. `folder`: where in Linux a
/// conversation is about to open, when one is.
pub(crate) async fn ready(inner: &Arc<Inner>, folder: Option<&str>) -> Result<()> {
    let machine = inner.ready_machine()?;
    let work = async {
        installed(&inner.codex).await?;
        match start(inner, &machine, folder).await {
            // Somebody took the program away: it comes back, and that is waited for once.
            Err(InstanceError::Codex(CodexError::NotInstalled(_))) => {
                inner
                    .codex
                    .publish(machine.generation, CodexInstall::Waiting);
                inner.codex.ask_again();
                installed(&inner.codex).await?;
                start(inner, &machine, folder).await
            }
            started => started,
        }
    };
    while_running(inner, &machine, work).await
}

async fn start(inner: &Inner, machine: &Machine, folder: Option<&str>) -> Result<()> {
    let client = machine.connected_client().await?;
    let folder = folder.map(str::to_owned);
    let work = async move { service::start(&client, folder.as_deref()).await };
    let other = inner.codex.in_turn(work).await?;
    // The new one made way just now, or did for a `codex` in a terminal, of which nobody told.
    if let Some(earlier) = other
        && inner.codex.is_up_to_date()
    {
        inner.warn(format!(
            "the new Codex does not start: {earlier} is in use again"
        ));
        // Whoever looks after it finds out which one there is now.
        inner.codex.ask_again();
    }
    Ok(())
}

/// Ends its service unless somebody uses it. Whether nothing of it runs any more.
pub(crate) async fn rest(inner: &Arc<Inner>) -> Result<bool> {
    let machine = inner.ready_machine()?;
    let client = machine.connected_client().await?;
    let work = async move { service::rest(&client).await };
    while_running(inner, &machine, inner.codex.in_turn(work)).await
}

/// Asks for one more try after a failure.
async fn installed(codex: &Codex) -> Result<()> {
    let mut wanted = codex.wanted();
    let mut install = codex.install();
    let mut has_asked = false;
    loop {
        if !*wanted.borrow_and_update() {
            return Err(CodexError::NotInstalled("the account has no Codex".into()).into());
        }
        let now = install.borrow_and_update().clone();
        match now {
            CodexInstall::Ready { .. } => return Ok(()),
            CodexInstall::Failed { detail } if has_asked => {
                return Err(CodexError::NotInstalled(detail).into());
            }
            CodexInstall::Failed { .. } => {
                has_asked = true;
                codex.ask_again();
            }
            CodexInstall::Waiting | CodexInstall::Installing { .. } => {}
        }
        tokio::select! {
            changed = install.changed() => changed.map_err(|_| InstanceError::ShutDown)?,
            changed = wanted.changed() => changed.map_err(|_| InstanceError::ShutDown)?,
        }
    }
}

/// Takes it out, an installation under way included. It does not come back by itself.
pub(crate) async fn remove(inner: &Arc<Inner>, deletes_records: bool) -> Result<()> {
    let machine = inner.ready_machine()?;
    let client = machine.connected_client().await?;
    inner.codex.give_up();
    let work = {
        let inner = Arc::clone(inner);
        let user = machine.user.clone();
        async move {
            let delivery = inner.codex.delivery();
            let _delivery = delivery.lock().await;
            install::stop(&client).await?;
            let removed = removal::remove(&client, &user, deletes_records).await;
            // Heard only if it is wanted again meanwhile, when it may just have been found there.
            inner.codex.ask_again();
            removed
        }
    };
    while_running(inner, &machine, inner.codex.in_turn(work)).await
}

pub(super) async fn while_running<T>(
    inner: &Inner,
    machine: &Machine,
    work: impl Future<Output = Result<T>>,
) -> Result<T> {
    tokio::select! {
        () = inner.shutdown.cancelled() => Err(InstanceError::ShutDown),
        () = machine.tasks.cancelled() => Err(InstanceError::NotRunning),
        result = work => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failed(why: &str) -> CodexInstall {
        CodexInstall::Failed { detail: why.into() }
    }

    fn refusal(result: Result<()>) -> String {
        match result {
            Err(InstanceError::Codex(CodexError::NotInstalled(why))) => why,
            other => panic!("{other:?}"),
        }
    }

    fn waiting(codex: &Arc<Codex>) -> tokio::task::JoinHandle<Result<()>> {
        let codex = Arc::clone(codex);
        tokio::spawn(async move { installed(&codex).await })
    }

    #[tokio::test]
    async fn a_failure_is_tried_once_more_and_then_told() {
        let codex = Arc::new(Codex::new(true));
        codex.publish(1, failed("offline"));
        let mut asked = codex.asked();
        let waits = waiting(&codex);
        asked.changed().await.unwrap();
        // It may end with the very same words, and nothing in between.
        codex.publish(1, failed("offline"));
        assert_eq!(refusal(waits.await.unwrap()), "offline");
    }

    #[tokio::test]
    async fn taking_it_out_ends_the_wait() {
        let codex = Arc::new(Codex::new(true));
        let waits = waiting(&codex);
        tokio::task::yield_now().await;
        assert!(!waits.is_finished());
        codex.give_up();
        assert_eq!(refusal(waits.await.unwrap()), "the account has no Codex");
    }
}
