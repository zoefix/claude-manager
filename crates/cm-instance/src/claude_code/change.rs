//! An account gets Claude, or loses it, while its Linux runs.

use std::sync::Arc;

use cm_model::DesktopApp;

use super::removal::Removal;
use crate::desktop::{self, DESKTOP_END_LIMIT};
use crate::error::{InstanceError, Result, chain};
use crate::machine::{Machine, SetUp};
use crate::runtime::Inner;
use crate::{prepare, shares};

/// A running Linux gets Claude Code at once (`provision::spawn`), a stopped one at its next
/// start. When the account has Claude already, that tries once more what failed to be installed.
pub(crate) fn want(inner: &Arc<Inner>) {
    // Whoever waits for a change hears of the same value too.
    if inner.has_claude.send_replace(true) {
        return;
    }
    // Before SSH is up, the boot's preparation mounts the conversations.
    let Some(machine) = inner.machine().filter(|it| it.client().is_some()) else {
        return;
    };
    let inner = Arc::clone(inner);
    tokio::spawn(async move {
        prepare::apply_shares_or_warn(&inner, &machine, shares::VIEW_LIVE_LIMIT).await;
    });
}

/// Takes Claude Code and Claude Desktop out, whatever is installed or runs of them included.
/// What they keep in the home folder, conversations and sign-ins, goes only with
/// `deletes_records`. After a failure some of it may be gone: [`want`] puts it back.
pub(crate) async fn remove(inner: &Arc<Inner>, deletes_records: bool) -> Result<()> {
    let machine = inner.ready_machine()?;
    // While nothing has changed yet.
    machine.connected_client().await?;
    // From here on nothing new of it starts.
    inner.has_claude.send_replace(false);
    // To its end even when whoever asked gives up.
    let work = tokio::spawn({
        let inner = Arc::clone(inner);
        let machine = Arc::clone(&machine);
        async move { take_out(&inner, &machine, deletes_records).await }
    });
    tokio::select! {
        () = inner.shutdown.cancelled() => Err(InstanceError::ShutDown),
        () = machine.tasks.cancelled() => Err(InstanceError::NotRunning),
        done = work => done.map_err(InstanceError::join("removing Claude"))?,
    }
}

async fn take_out(inner: &Arc<Inner>, machine: &Arc<Machine>, deletes_records: bool) -> Result<()> {
    // As closing its windows does. Linux stays up meanwhile.
    let _hold = inner.activity.hold();
    machine
        .desktops
        .end_app(DesktopApp::Claude, DESKTOP_END_LIMIT)
        .await;
    // An installation ends by itself once the account has no Claude, and gives its turn back.
    let _turn = inner.claude_turn.lock().await;
    let removal = Removal {
        machine,
        deletes_records,
    };
    removal.end_programs().await?;
    super::forget(inner);
    if machine.set_up() == SetUp::Whole {
        machine.note_set_up(SetUp::WithoutClaude);
    }
    // The conversations are this computer's: they leave before anything in Linux is deleted.
    prepare::apply_shares_or_warn(inner, machine, shares::VIEW_LIVE_LIMIT).await;
    super::apply_pin(&machine.connected_client().await?, None).await?;
    removal.take_out().await?;
    if let Err(error) = desktop::remove_claude_desktop(inner).await {
        // Nobody can open it any more, and it comes back with Claude.
        inner.warn(format!("cannot remove Claude Desktop: {}", chain(&error)));
    }
    tracing::info!(instance = %inner.spec.id, deletes_records, "Claude is removed");
    Ok(())
}
