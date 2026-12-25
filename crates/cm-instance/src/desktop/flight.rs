//! One installation at a time per account and desktop app. Each caller's run waits for its turn
//! in its own task, so a caller that gives up never cuts apt short, and whoever waits sees the
//! progress of the run ahead of it. A run that finds everything in place returns at once.
//! Runs that need apt also take the account's apt turn (`Inner::apt_turn`), after first-time
//! setup is over, so that the two apps' apt never meet. Updates run apart (`updates`).

use std::future::Future;
use std::sync::Arc;

use cm_model::DesktopApp;
use tokio::sync::watch;

use super::install::{self, Job, Target};
use super::updates::{self, Opening};
use super::{DesktopAssets, DesktopError, DesktopProgress, script, status};
use crate::claude_code;
use crate::error::{InstanceError, Result};
use crate::runtime::Inner;
use crate::state::{InstanceState, Provisioning};

pub(crate) struct Flights {
    turn: Arc<tokio::sync::Mutex<()>>,
    /// The current run's download, `None` between runs.
    pub(super) progress: Arc<watch::Sender<Option<DesktopProgress>>>,
}

impl Default for Flights {
    fn default() -> Self {
        Self {
            turn: Arc::default(),
            progress: Arc::new(watch::Sender::new(None)),
        }
    }
}

impl Flights {
    /// Runs `work` once every earlier run is over, passing on the progress of any run until
    /// this one ends.
    async fn run<F>(
        &self,
        work: F,
        progress: &mut (dyn FnMut(DesktopProgress) + Send),
    ) -> Result<()>
    where
        F: Future<Output = Result<()>> + Send + 'static,
    {
        let turn = Arc::clone(&self.turn);
        let published = Arc::clone(&self.progress);
        let mut watching = self.progress.subscribe();
        let task = tokio::spawn(async move {
            let _turn = turn.lock_owned().await;
            let result = work.await;
            published.send_replace(None);
            result
        });
        tokio::pin!(task);
        if let Some(now) = *watching.borrow_and_update() {
            progress(now);
        }
        loop {
            tokio::select! {
                joined = &mut task => {
                    return joined.map_err(InstanceError::join("installing a desktop app"))?;
                }
                Ok(()) = watching.changed() => {
                    if let Some(now) = *watching.borrow_and_update() {
                        progress(now);
                    }
                }
            }
        }
    }
}

pub(super) async fn join(
    inner: &Arc<Inner>,
    assets: &DesktopAssets,
    progress: &mut (dyn FnMut(DesktopProgress) + Send),
) -> Result<()> {
    let work = {
        let inner = Arc::clone(inner);
        let assets = assets.clone();
        async move {
            tokio::select! {
                result = prepare(&inner, &assets) => result,
                // What it leaves running in its scope, whoever takes Claude Desktop out ends.
                () = claude_code::taken_away(inner.has_claude.subscribe()) => {
                    Err(InstanceError::NoClaude)
                }
            }
        }
    };
    run_held(inner, &inner.desktop, work, progress).await
}

/// `work` as the next run of `flights`: Linux stays up while apt works, sessions or not, and
/// the runtime shutting down ends it.
pub(super) async fn run_held<F>(
    inner: &Arc<Inner>,
    flights: &Flights,
    work: F,
    progress: &mut (dyn FnMut(DesktopProgress) + Send),
) -> Result<()>
where
    F: Future<Output = Result<()>> + Send + 'static,
{
    let held = {
        let inner = Arc::clone(inner);
        async move {
            let _hold = inner.activity.hold();
            tokio::select! {
                () = inner.shutdown.cancelled() => Err(InstanceError::ShutDown),
                result = work => result,
            }
        }
    };
    flights.run(held, progress).await
}

/// Installs what is missing and our current files; never looks for a newer Claude Desktop,
/// which the window would wait for (`update_when_due`).
async fn prepare(inner: &Arc<Inner>, assets: &DesktopAssets) -> Result<()> {
    let payload = assets.load_blocking().await?;
    let found = status::read(inner).await?;
    if !found.is_supported() {
        return Err(DesktopError::Unsupported(found.architecture).into());
    }
    if found.is_current(&payload.hashes) {
        return Ok(());
    }
    let needs_apt = !found.has_packages();
    // An update in the background gives way: its scope, or apt, is this run's.
    let _opening = Opening::begin(inner, DesktopApp::Claude, needs_apt);
    if needs_apt {
        // Shown as installing from now on, also while first-time setup finishes.
        inner.desktop.progress.send_replace(Some(DesktopProgress {
            received: 0,
            total: None,
        }));
        wait_for_provisioning(inner).await?;
    }
    let script = script::install("", &payload.hashes);
    let job = Job::Install {
        announce: needs_apt,
    };
    let _apt = match needs_apt {
        true => Some(inner.apt_turn.lock().await),
        false => None,
    };
    install::run(inner, Target::Claude, &script, payload.display, job).await?;
    tracing::info!(instance = %inner.spec.id, "Claude Desktop is installed");
    Ok(())
}

/// Once a day, a newer Claude Desktop where it is installed, after a boot of a Linux that is
/// set up or once first-time setup is done (`updates`).
pub(super) async fn update_when_due(inner: &Arc<Inner>) -> Result<()> {
    if updates::failed_lately(inner, DesktopApp::Claude) {
        return Ok(());
    }
    let found = status::read(inner).await?;
    if !found.has_packages() || !found.is_update_due() {
        return Ok(());
    }
    updates::run(inner, DesktopApp::Claude, &script::update("")).await
}

/// apt must not race the first-time setup's own apt: `apt-get update` does not wait for the
/// lists lock.
pub(super) async fn wait_for_provisioning(inner: &Inner) -> Result<()> {
    let mut state = inner.state.subscribe();
    loop {
        let is_busy = match &*state.borrow_and_update() {
            InstanceState::Ready {
                provisioning: Provisioning::Pending | Provisioning::Running(_),
            } => true,
            InstanceState::Ready { .. } => false,
            _ => return Err(InstanceError::NotRunning),
        };
        if !is_busy {
            return Ok(());
        }
        tokio::select! {
            () = inner.shutdown.cancelled() => return Err(InstanceError::ShutDown),
            changed = state.changed() => changed.map_err(|_| InstanceError::ShutDown)?,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::time::Duration;

    use super::*;

    /// An installation that takes a while and publishes how far it is.
    fn installing(
        flights: &Flights,
        installed: &Arc<AtomicBool>,
        runs: &Arc<AtomicU32>,
    ) -> impl Future<Output = Result<()>> + Send + 'static {
        let (installed, runs) = (Arc::clone(installed), Arc::clone(runs));
        let progress = Arc::clone(&flights.progress);
        async move {
            if installed.load(Ordering::SeqCst) {
                return Ok(());
            }
            runs.fetch_add(1, Ordering::SeqCst);
            for received in [1_000, 2_000] {
                progress.send_replace(Some(DesktopProgress {
                    received,
                    total: Some(2_000),
                }));
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            installed.store(true, Ordering::SeqCst);
            Ok(())
        }
    }

    #[tokio::test(start_paused = true)]
    async fn two_windows_at_once_run_one_installation_and_both_see_it() {
        let flights = Arc::new(Flights::default());
        let (installed, runs) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicU32::new(0)),
        );
        let first_work = installing(&flights, &installed, &runs);
        let second_work = installing(&flights, &installed, &runs);
        let (mut first_seen, mut second_seen) = (Vec::new(), Vec::new());
        let mut first_sink = |progress: DesktopProgress| first_seen.push(progress.received);
        let first = flights.run(first_work, &mut first_sink);
        let second = async {
            // Asks while the first is under way.
            tokio::time::sleep(Duration::from_millis(500)).await;
            let mut sink = |progress: DesktopProgress| second_seen.push(progress.received);
            flights.run(second_work, &mut sink).await
        };
        let (first, second) = tokio::join!(first, second);
        first.unwrap();
        second.unwrap();
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        assert_eq!(first_seen, [1_000, 2_000]);
        assert_eq!(
            second_seen,
            [1_000, 2_000],
            "the second caller saw the first run"
        );
        assert_eq!(*flights.progress.borrow(), None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_caller_that_gives_up_leaves_the_run_going() {
        let flights = Arc::new(Flights::default());
        let (installed, runs) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicU32::new(0)),
        );
        let work = installing(&flights, &installed, &runs);
        let gave_up =
            tokio::time::timeout(Duration::from_millis(500), flights.run(work, &mut |_| {})).await;
        assert!(gave_up.is_err());
        let again = installing(&flights, &installed, &runs);
        flights.run(again, &mut |_| {}).await.unwrap();
        assert!(installed.load(Ordering::SeqCst));
        assert_eq!(
            runs.load(Ordering::SeqCst),
            1,
            "the second run waited and found it done"
        );
    }
}
