//! When the account's Codex is installed, tried again and brought up to date.
//!
//! One task per boot (`spawn`) sees to it, from the moment the account has a Codex until it is
//! taken out or Linux stops. A failure is only told of: neither the boot nor Claude Code waits.
//!
//! Nor does anybody wait for a new release while an earlier one is there that does as well: it
//! goes on being used while the new one comes in beside it (`update`), and until nobody needs it
//! any more (`renew`). Whatever is cut off on the way, the next boot goes on from there.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::Instant;

use super::install::{self, Ended};
use super::renew::{self, Outcome};
use super::{CodexError, CodexInstall, VERSION, files, service, settings, works_with};
use crate::error::{InstanceError, Result, chain};
use crate::install::{INSTALL_DEADLINE, pause_after};
use crate::machine::Machine;
use crate::provision::turned_healthy;
use crate::runtime::Inner;
use crate::state::{InstanceState, ProvisionStep, Provisioning};

/// As many as Claude Code's installer gets.
const MAX_ATTEMPTS: u32 = 6;
/// How long Claude Code's installer has Linux's connection to itself: whether it stalled is told
/// by everything Linux downloads.
const HEAD_START: Duration = Duration::from_secs(3 * 60);
/// Before a service that is in use is looked at again.
const BUSY_PAUSE: Duration = Duration::from_secs(60);
/// Before another round of tries for a new release that nobody waits for.
const UPDATE_PAUSE: Duration = Duration::from_secs(60 * 60);

pub(crate) fn spawn(inner: &Arc<Inner>, machine: &Arc<Machine>) {
    let inner = Arc::clone(inner);
    let machine = Arc::clone(machine);
    tokio::spawn(async move {
        let tasks = machine.tasks.clone();
        tasks.run_until_cancelled(keep(&inner, &machine)).await;
        publish(&inner, &machine, CodexInstall::Waiting);
    });
}

async fn keep(inner: &Arc<Inner>, machine: &Machine) {
    let mut wanted = inner.codex.wanted();
    loop {
        if wanted.wait_for(|is_wanted| *is_wanted).await.is_err() {
            return;
        }
        tokio::select! {
            () = look_after(inner, machine) => {}
            // It is being taken out: whatever runs here lets go.
            _ = wanted.wait_for(|is_wanted| !is_wanted) => {}
        }
        publish(inner, machine, CodexInstall::Waiting);
    }
}

/// Has it installed, however many tries that takes, then keeps its service up to date.
async fn look_after(inner: &Arc<Inner>, machine: &Machine) {
    let mut health = inner.net.health();
    let mut asked = inner.codex.asked();
    let mut outdated = inner.codex.outdated();
    // When to see to its service again: one in use is still to start with what is new.
    let mut renewal = None;
    loop {
        // A proxy that recovers while this round runs still starts the next one.
        health.borrow_and_update();
        match have_it(inner, machine, &mut asked, &mut renewal).await {
            Ok(()) => tokio::select! {
                () = follow(inner, machine, &mut asked, &mut outdated, &mut renewal) => {}
                never = update(inner, machine) => match never {},
            },
            // Linux is stopping, and this with it.
            Err(InstanceError::NotRunning | InstanceError::ShutDown) => {
                std::future::pending::<()>().await;
            }
            Err(error) => {
                let detail = why(&error);
                inner.warn(format!("cannot install Codex: {detail}"));
                asked.borrow_and_update();
                publish(inner, machine, CodexInstall::Failed { detail });
                tokio::select! {
                    () = turned_healthy(&mut health) => {}
                    _ = asked.changed() => {}
                }
            }
        }
    }
}

/// Puts our files in place, and the program unless one that does is there.
async fn have_it(
    inner: &Arc<Inner>,
    machine: &Machine,
    asked: &mut watch::Receiver<u64>,
    renewal: &mut Option<Instant>,
) -> Result<()> {
    let found = put_files(inner, machine).await.unwrap_or_else(|error| {
        // First-time setup may cut it off by restarting sshd: they are put in place once more
        // below, where a failure counts.
        tracing::warn!(instance = %inner.spec.id, error = %chain(&error), "cannot look for Codex");
        None
    });
    let mut version = match &found {
        Some(version) => version.clone(),
        None => bring_in(inner, machine, asked).await?,
    };
    // A new release may wait there since the last boot, and a service that runs be of another
    // one: seen to before anybody is sent to it.
    if found.as_deref() != Some(VERSION)
        && let Some(in_use) = renew_service(inner, machine, renewal).await
    {
        version = in_use;
    }
    publish(inner, machine, CodexInstall::Ready { version });
    Ok(())
}

/// Has the program where none does yet; the release that is in use then.
async fn bring_in(
    inner: &Arc<Inner>,
    machine: &Machine,
    asked: &mut watch::Receiver<u64>,
) -> Result<String> {
    its_turn(inner.state.subscribe(), HEAD_START).await?;
    // Linux must not stop for being idle meanwhile.
    let _hold = inner.activity.hold();
    fetch(inner, machine, Some(asked)).await?;
    // Only now is there something for `codex` in a terminal to start.
    let Some(version) = put_files(inner, machine).await? else {
        let why = "it is gone right after it was installed".into();
        return Err(CodexError::NotInstalled(why).into());
    };
    tracing::info!(instance = %inner.spec.id, %version, "Codex is installed");
    Ok(version)
}

/// Brings the release this app goes with in beside an earlier one that is in use, however many
/// tries that takes. Nobody waits for it, so what keeps it from coming is only noted, and Linux
/// may stop for being idle meanwhile: the next boot goes on where this one stopped.
async fn update(inner: &Arc<Inner>, machine: &Machine) -> Infallible {
    let mut health = inner.net.health();
    while !inner.codex.is_up_to_date() {
        health.borrow_and_update();
        let delivery = async {
            its_turn(inner.state.subscribe(), HEAD_START).await?;
            fetch(inner, machine, None).await
        };
        match delivery.await {
            Ok(()) => {
                inner.codex.has_delivery();
                break;
            }
            // Linux is stopping, and this with it.
            Err(InstanceError::NotRunning | InstanceError::ShutDown) => break,
            Err(error) => {
                let error = chain(&error);
                tracing::warn!(instance = %inner.spec.id, %error, "cannot update Codex");
            }
        }
        tokio::select! {
            () = turned_healthy(&mut health) => {}
            () = tokio::time::sleep(UPDATE_PAUSE) => {}
        }
    }
    std::future::pending().await
}

/// Every file of ours that differs, as every boot checks them; the release in use, if this app
/// works with it.
async fn put_files(inner: &Arc<Inner>, machine: &Machine) -> Result<Option<String>> {
    let client = machine.connected_client().await?;
    let mut ours = settings::files(&machine.user);
    ours.extend(service::files(&machine.user, machine.cpus));
    ours.extend(renew::files(&machine.user));
    let installed = inner
        .codex
        .in_turn(async move { files::write(&client, &ours).await })
        .await?;
    Ok(installed.filter(|version| works_with(version)))
}

/// Its turn comes after the packages, and once Claude Code is installed, was given up or had
/// Linux's connection to itself for `head_start`.
async fn its_turn(mut state: watch::Receiver<InstanceState>, head_start: Duration) -> Result<()> {
    let mut limit = None;
    loop {
        match &*state.borrow_and_update() {
            InstanceState::Ready {
                provisioning: Provisioning::Running(ProvisionStep::ClaudeCode),
            } => {
                limit.get_or_insert_with(|| Instant::now() + head_start);
            }
            InstanceState::Ready { provisioning } if !provisioning.is_settled() => {}
            InstanceState::Ready { .. } => return Ok(()),
            _ => return Err(InstanceError::NotRunning),
        }
        tokio::select! {
            () = at(limit) => return Ok(()),
            changed = state.changed() => changed.map_err(|_| InstanceError::ShutDown)?,
        }
    }
}

/// Downloads and unpacks it, with a few tries, each going on where the last one stopped.
/// `asked`: by whoever waits for it, and is told how far it is; `None` when nobody does.
async fn fetch(
    inner: &Arc<Inner>,
    machine: &Machine,
    mut asked: Option<&mut watch::Receiver<u64>>,
) -> Result<()> {
    let deadline = Instant::now() + INSTALL_DEADLINE;
    let mut attempt = 1;
    loop {
        let tried = attempt_once(inner, machine, deadline, asked.is_some()).await;
        let (why, has_received) = match tried {
            Ok(Ended::Installed) => return Ok(()),
            Ok(Ended::Refused(why)) => return Err(CodexError::NotInstalled(why).into()),
            Ok(Ended::Stopped { why, has_received }) => (why, has_received),
            Ok(Ended::Lost(error)) | Err(error) => match error {
                InstanceError::NotRunning | InstanceError::ShutDown => return Err(error),
                // Linux is there, only the way to it was cut.
                error => (chain(&error), true),
            },
        };
        let pause = pause_after(attempt);
        if attempt >= MAX_ATTEMPTS || Instant::now() + pause >= deadline {
            let detail = format!("{why} (attempt {attempt} of {MAX_ATTEMPTS})");
            return Err(CodexError::NotInstalled(detail).into());
        }
        if let Some(asked) = &mut asked {
            inner.warn(format!(
                "cannot install Codex: {why}; trying again in {} s",
                pause.as_secs()
            ));
            asked.borrow_and_update();
            // Nothing comes in at all: whoever waits hears of it now, not after the last try.
            if !has_received {
                publish(inner, machine, CodexInstall::Failed { detail: why });
            }
            tokio::select! {
                () = tokio::time::sleep(pause) => {}
                _ = asked.changed() => {}
            }
        } else {
            tokio::time::sleep(pause).await;
        }
        attempt += 1;
    }
}

/// Dropped, it gives its turn back at once; what it leaves running in Linux, the next one ends.
/// One that nobody waits for takes no turn: whoever needs Codex meanwhile uses the other release.
async fn attempt_once(
    inner: &Arc<Inner>,
    machine: &Machine,
    deadline: Instant,
    is_awaited: bool,
) -> Result<Ended> {
    let _turn = match is_awaited {
        true => Some(inner.codex.turn().await),
        false => None,
    };
    let delivery = inner.codex.delivery();
    let _delivery = delivery.lock().await;
    // One that goes on where another stopped keeps saying how far that was.
    if is_awaited
        && !matches!(
            *inner.codex.install().borrow(),
            CodexInstall::Installing { .. }
        )
    {
        publish(inner, machine, CodexInstall::Installing { percent: None });
    }
    let client = machine.connected_client().await?;
    install::stop(&client).await?;
    let told = Arc::clone(inner);
    let generation = machine.generation;
    let progress = move |percent| {
        if is_awaited {
            let percent = Some(percent);
            told.codex
                .publish(generation, CodexInstall::Installing { percent });
        }
    };
    Ok(install::attempt(&client, deadline, progress).await)
}

/// Changes to a release that came in, and has a running service start again once what it started
/// with is out of date. Ends when somebody wants everything looked at again.
async fn follow(
    inner: &Arc<Inner>,
    machine: &Machine,
    asked: &mut watch::Receiver<u64>,
    outdated: &mut watch::Receiver<u64>,
    renewal: &mut Option<Instant>,
) {
    loop {
        tokio::select! {
            () = at(*renewal) => {}
            _ = outdated.changed() => {}
            _ = asked.changed() => return,
        }
        if let Some(version) = renew_service(inner, machine, renewal).await {
            publish(inner, machine, CodexInstall::Ready { version });
        }
    }
}

/// The release in use after it. `renewal`: when to see to it again, as somebody needs what runs
/// now.
async fn renew_service(
    inner: &Arc<Inner>,
    machine: &Machine,
    renewal: &mut Option<Instant>,
) -> Option<String> {
    let work = async {
        let client = machine.connected_client().await?;
        let work = async move { renew::renew(&client).await };
        inner.codex.in_turn(work).await
    };
    *renewal = None;
    match work.await {
        Ok(renewed) => {
            match renewed.outcome {
                Outcome::Busy => *renewal = Some(Instant::now() + BUSY_PAUSE),
                Outcome::Refused => inner.warn(format!("Codex {VERSION} does not start here")),
                Outcome::Current | Outcome::Renewed => {}
            }
            renewed.version
        }
        Err(InstanceError::NotRunning | InstanceError::ShutDown) => None,
        Err(error) => {
            inner.warn(format!(
                "cannot restart the Codex service: {}",
                chain(&error)
            ));
            None
        }
    }
}

/// Resolves at `time`, or never.
async fn at(time: Option<Instant>) {
    match time {
        Some(time) => tokio::time::sleep_until(time).await,
        None => std::future::pending().await,
    }
}

fn publish(inner: &Inner, machine: &Machine, install: CodexInstall) {
    inner.codex.publish(machine.generation, install);
}

/// The reason alone: whoever reads it knows that it is about installing Codex.
fn why(error: &InstanceError) -> String {
    match error {
        InstanceError::Codex(CodexError::NotInstalled(why)) => why.clone(),
        error => chain(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready_with(provisioning: Provisioning) -> InstanceState {
        InstanceState::Ready { provisioning }
    }

    #[tokio::test(start_paused = true)]
    async fn claude_code_gets_a_head_start_and_no_more() {
        let state = watch::Sender::new(ready_with(Provisioning::Pending));
        let turn = tokio::spawn(its_turn(state.subscribe(), HEAD_START));
        // The packages may take as long as they need.
        tokio::time::sleep(HEAD_START * 3).await;
        state.send_replace(ready_with(Provisioning::Running(ProvisionStep::Packages)));
        tokio::time::sleep(HEAD_START * 3).await;
        assert!(!turn.is_finished());
        let began = Instant::now();
        state.send_replace(ready_with(Provisioning::Running(ProvisionStep::ClaudeCode)));
        turn.await.unwrap().unwrap();
        assert_eq!(began.elapsed().as_secs(), HEAD_START.as_secs());
    }

    #[tokio::test(start_paused = true)]
    async fn it_goes_as_soon_as_claude_code_is_done_or_given_up() {
        for settled in [
            Provisioning::Done,
            Provisioning::Failed("offline".to_owned()),
        ] {
            let claude = ready_with(Provisioning::Running(ProvisionStep::ClaudeCode));
            let state = watch::Sender::new(claude);
            let turn = tokio::spawn(its_turn(state.subscribe(), HEAD_START));
            tokio::time::sleep(Duration::from_secs(1)).await;
            assert!(!turn.is_finished());
            let began = Instant::now();
            state.send_replace(ready_with(settled));
            turn.await.unwrap().unwrap();
            assert!(began.elapsed() < Duration::from_secs(1));
        }
    }

    #[tokio::test]
    async fn its_turn_never_comes_once_linux_stops() {
        let state = watch::Sender::new(ready_with(Provisioning::Pending));
        let turn = tokio::spawn(its_turn(state.subscribe(), HEAD_START));
        state.send_replace(InstanceState::Stopping);
        assert!(matches!(
            turn.await.unwrap(),
            Err(InstanceError::NotRunning)
        ));
    }
}
