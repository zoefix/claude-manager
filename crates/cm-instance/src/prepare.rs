//! Every boot, before sessions: helper scripts, shared folders, clock, time
//! zone and locale, the Claude Code release Linux is held to, and whether provisioning still
//! has to run.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use cm_guest::{GuestClient, RunOpts};
use cm_vm::{ShareKey, ShareSet};

use crate::claude_code::{self, ClaudeCodeState};
use crate::clock;
use crate::conversation_move;
use crate::conversation_status::{self, ConversationMount};
use crate::environment;
use crate::error::{InstanceError, Result, chain, excerpt};
use crate::folder_checks;
use crate::machine::{Machine, SetUp};
use crate::own_conversations;
use crate::provision;
use crate::runtime::Inner;
use crate::shares::{self, SharePlan};
use crate::state::{Failure, FailureKind, Provisioning};

pub(crate) async fn run(
    inner: &Arc<Inner>,
    machine: &Arc<Machine>,
    client: &GuestClient,
) -> Result<Provisioning, Failure> {
    let guest_failure = |error: InstanceError| Failure::new(FailureKind::Guest, chain(&error));
    // Sessions cannot start without the launcher, so this one is fatal.
    let is_installed = cm_guest::assets::ensure_assets(client)
        .await
        .map_err(|error| guest_failure(error.into()))?;
    if is_installed {
        tracing::info!(instance = %inner.spec.id, "installed the helper scripts");
    }
    // Before any session and before provisioning runs apt, so that nothing there can take
    // another browser for its default.
    crate::guest_browser::wire(inner, machine, client).await;
    apply_shares_or_warn(inner, machine, shares::VIEW_BOOT_LIMIT).await;
    if let Err(error) = push_clock(client).await {
        inner.warn(format!("cannot set the Linux clock: {}", chain(&error)));
    }
    if let Err(error) = crate::hostname::ensure(inner, machine, client).await {
        inner.warn(format!("cannot name this Linux machine: {}", chain(&error)));
    }
    if let Err(error) = environment::apply_current(inner, machine).await {
        inner.warn(format!(
            "cannot set the time zone and locale: {}",
            chain(&error)
        ));
    }
    if let Err(error) = crate::builds::apply_current(inner, machine).await {
        inner.warn(format!(
            "cannot put the build guard in place: {}",
            chain(&error)
        ));
    }
    crate::shared_git::keep(inner, machine).await;
    if !inner.has_claude() {
        let is_set_up = provision::is_recorded(client, machine, SetUp::WithoutClaude)
            .await
            .map_err(guest_failure)?;
        return Ok(if is_set_up {
            Provisioning::Done
        } else {
            Provisioning::Pending
        });
    }
    let pinned = claude_code::begin_boot(inner);
    let is_recorded = match claude_code::apply_pin(client, pinned).await {
        Ok(()) => true,
        Err(error) => {
            // Provisioning records it again, or says why it cannot.
            tracing::warn!(instance = %inner.spec.id, error = %chain(&error), "cannot record the Claude Code version");
            false
        }
    };
    let is_set_up = provision::is_recorded(client, machine, SetUp::Whole)
        .await
        .map_err(guest_failure)?;
    if !is_set_up || !is_recorded {
        return Ok(Provisioning::Pending);
    }
    if pinned.is_none() {
        return Ok(Provisioning::Done);
    }
    // Held to a release: what runs has to be it, before any `claude` session starts. Not
    // knowing leaves it to provisioning, which checks again.
    let version = claude_code::installed_version(client)
        .await
        .inspect_err(|error| {
            tracing::warn!(instance = %inner.spec.id, error = %chain(error), "cannot read the Claude Code version");
        })
        .unwrap_or_default();
    claude_code::publish_version(inner, version);
    let is_as_pinned = inner
        .claude_code
        .borrow()
        .as_ref()
        .is_some_and(ClaudeCodeState::is_as_pinned);
    Ok(if is_as_pinned {
        Provisioning::Done
    } else {
        Provisioning::Pending
    })
}

/// Brings the helper's shares and Linux's mounts in line with the settings.
///
/// 1. Withdraw what the settings no longer list. The keys come from the
///    settings alone, so nothing here waits on a folder (a dead network volume
///    cannot delay or block a removal); if the helper refuses even that, the VM
///    is killed: a folder the user stopped sharing must not stay reachable.
/// 2. Check every folder (each with a time limit, `view_limit` for those of the
///    conversations unless they are mounted), withdraw those that fail (gone,
///    replaced, now refused) the same way, then add the new ones; before that, copy
///    the conversations the library's project folders are about to cover.
/// 3. Linux binds what the helper exposes and unmounts the rest.
///
/// What the last update already said about a folder it left out is not said again.
pub(crate) async fn apply_shares(
    inner: &Arc<Inner>,
    machine: &Arc<Machine>,
    view_limit: Duration,
) -> Result<()> {
    let _shares = inner.shares_lock.lock().await;
    let mut inputs = inner.share_inputs();
    inputs.hidden = Some(machine.hidden.clone());
    inputs.guest_home = Some(machine.user.home.clone());
    let had_host_sessions = machine
        .applied_shares()
        .0
        .keys()
        .any(|key| key.as_str() == "sessions-projects");
    let stopped = |error: InstanceError| {
        let view = conversation_status::not_applied(&inputs, &error);
        conversation_move::record(inner, machine, view);
        error
    };
    withdraw(inner, machine, &shares::wanted_keys(&inputs))
        .await
        .map_err(stopped)?;

    let view_limit = match machine.conversations() {
        ConversationMount::Mounted(_) => shares::VIEW_MOUNTED_LIMIT,
        _ => view_limit,
    };
    let plan = shares::plan(&inputs, view_limit).await;
    for refusal in machine.new_refusals(plan.refusals()) {
        inner.warn(refusal);
    }
    machine.set_missing_projects(plan.missing.clone());
    withdraw(inner, machine, &plan.set.0.keys().cloned().collect())
        .await
        .map_err(stopped)?;
    // Before the view leads to the library's project folders instead of the account's own.
    own_conversations::before_switch(inner, machine, &plan).await;
    let added = add(machine, &plan.set).await;

    let applied = plan.within(&machine.applied_shares());
    let mounted = mount(machine, &applied).await;
    let view = conversation_status::after_apply(
        machine,
        &inputs,
        &plan,
        &applied,
        added.as_ref().err(),
        mounted.as_ref().err(),
    )
    .await;
    conversation_move::record(inner, machine, view);
    added?;
    if mounted.is_err()
        && (had_host_sessions || matches!(inputs.sharing, crate::SessionSharing::HostProjects(_)))
    {
        machine.kill();
        inner.warn(
            "Linux was stopped because shared conversation mounts could not be updated safely"
                .into(),
        );
    }
    mounted?;
    machine.new_share_failure(None);
    tracing::info!(
        instance = %inner.spec.id,
        folders = plan.binds.len(),
        sessions = plan.sessions_key.is_some(),
        "shared folders applied"
    );
    Ok(())
}

/// [`apply_shares`] where nobody waits for the outcome: says why it failed, unless the last
/// update failed the same way.
pub(crate) async fn apply_shares_or_warn(
    inner: &Arc<Inner>,
    machine: &Arc<Machine>,
    view_limit: Duration,
) {
    let Err(error) = apply_shares(inner, machine, view_limit).await else {
        return;
    };
    let failure = format!("shared folders are not fully mounted: {}", chain(&error));
    if let Some(failure) = machine.new_share_failure(Some(failure)) {
        inner.warn(failure);
    }
}

/// Leaves the helper exposing only shares in `wanted`. When the helper refuses the
/// set (a kept folder may have vanished, e.g. renamed on the Mac), the kept folders
/// are checked and only those still there are kept; if even that fails, the VM is
/// killed.
async fn withdraw(inner: &Inner, machine: &Machine, wanted: &BTreeSet<ShareKey>) -> Result<()> {
    let applied = machine.applied_shares();
    let kept = shares::retain(&applied, wanted);
    if kept == applied {
        return Ok(());
    }
    let error = match machine.shares.apply(&kept).await {
        Ok(()) => {
            machine.set_applied_shares(kept);
            return Ok(());
        }
        Err(error) => error,
    };
    let still_there = folder_checks::still_valid(&kept).await;
    match machine.shares.apply(&still_there).await {
        Ok(()) => {
            tracing::warn!(instance = %inner.spec.id, error = %chain(&error), "withdrew vanished folders as well");
            machine.set_applied_shares(still_there);
            Ok(())
        }
        Err(second) => {
            tracing::error!(
                instance = %inner.spec.id,
                error = %chain(&second),
                "cannot withdraw shared folders; killing the VM"
            );
            inner.warn(
                "Linux was stopped because a folder that is no longer shared could not be withdrawn"
                    .into(),
            );
            machine.kill();
            Err(error.into())
        }
    }
}

/// Exposes everything in `target` (which only adds to what is exposed now).
async fn add(machine: &Machine, target: &ShareSet) -> Result<()> {
    if machine.applied_shares() == *target {
        return Ok(());
    }
    machine.shares.apply(target).await?;
    machine.set_applied_shares(target.clone());
    Ok(())
}

async fn mount(machine: &Machine, plan: &SharePlan) -> Result<()> {
    let desired = shares::desired_mounts(plan, &machine.shares.guest_mounts(), &machine.user);
    let client = machine.connected_client().await?;
    cm_guest::mounts::apply(&client, &desired).await?;
    Ok(())
}

/// Sets the guest clock from the Mac's (it falls behind while the Mac sleeps).
pub(crate) async fn push_clock(client: &GuestClient) -> Result<()> {
    let output = client
        .run(&clock::set_clock_script(SystemTime::now()), RunOpts::sudo())
        .await?;
    if output.status.is_success() {
        Ok(())
    } else {
        Err(InstanceError::GuestCommand {
            action: "setting the clock",
            detail: excerpt(&output.stderr_text()),
        })
    }
}
