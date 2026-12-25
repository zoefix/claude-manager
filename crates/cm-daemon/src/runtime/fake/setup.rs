//! Claude Code's first-time setup, simulated: the steps a real account reports (packages
//! from the app's own copies, so without a download), with the installer's download progress
//! once a second, then done for good. Google Chrome, the account's browser, comes once setup
//! is done, as after a later boot: here at once. An account without Claude is done after the
//! packages, and takes Claude Code's own step when it gets Claude.

use std::sync::Arc;
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{DesktopApp, SetupProgress, SetupState, SetupStep};
use tokio::sync::watch;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::claude::taken_away;
use super::{FakeRuntime, lock};
use crate::runtime::{ReportFn, RuntimeUpdate};

/// About what Claude Code's installer downloads: the compressed binary, by its manifest.
const INSTALLER_BYTES: u64 = 102_117_787;
/// How often the installer's progress is reported, as for a real account.
const PROGRESS_INTERVAL: Duration = Duration::from_secs(1);

pub(super) struct Simulation {
    pub(super) runtime: Arc<FakeRuntime>,
    pub(super) id: InstanceId,
    pub(super) report: Arc<ReportFn>,
    pub(super) setup: watch::Sender<Option<SetupState>>,
    pub(super) has_claude: watch::Receiver<bool>,
    /// Before the first step.
    pub(super) pause: Duration,
    /// How long each step takes.
    pub(super) step: Duration,
}

impl Simulation {
    /// Whether Linux has all that the account is to have.
    pub(super) fn is_complete(&self) -> bool {
        let has_claude_code = lock(&self.runtime.claude_code).contains(&self.id);
        self.is_set_up() && (has_claude_code || !*self.has_claude.borrow())
    }

    fn is_set_up(&self) -> bool {
        lock(&self.runtime.provisioned).contains(&self.id)
    }

    fn set(&self, state: SetupState) {
        (self.report)(RuntimeUpdate::Setup(state.clone()));
        self.setup.send_replace(Some(state));
    }
}

/// Sees to the setup, whenever something is missing, until `ended` (the account stopped) is
/// cancelled.
pub(super) async fn run(simulation: Simulation, ended: CancellationToken) {
    let mut has_claude = simulation.has_claude.clone();
    let keeping = async {
        loop {
            has_claude.borrow_and_update();
            if !simulation.is_complete() {
                simulate(&simulation).await;
            }
            if has_claude.changed().await.is_err() {
                return;
            }
        }
    };
    tokio::select! {
        () = keeping => {}
        () = ended.cancelled() => {}
    }
}

async fn simulate(simulation: &Simulation) {
    if !simulation.is_set_up() {
        tokio::time::sleep(simulation.pause).await;
        for step in [SetupStep::System, SetupStep::Packages] {
            simulation.set(SetupState::Running {
                step,
                progress: None,
            });
            tokio::time::sleep(simulation.step).await;
        }
    }
    tokio::select! {
        biased;
        () = taken_away(simulation.has_claude.clone()) => {}
        () = install_claude_code(simulation) => {
            lock(&simulation.runtime.claude_code).insert(simulation.id);
        }
    }
    // A Chrome that cannot be installed holds nothing back.
    if !lock(&simulation.runtime.no_chrome).contains(&simulation.id) {
        lock(&simulation.runtime.desktops).insert((simulation.id, DesktopApp::Chrome));
    }
    lock(&simulation.runtime.provisioned).insert(simulation.id);
    simulation.set(SetupState::Done);
}

async fn install_claude_code(simulation: &Simulation) {
    let started = Instant::now();
    let seconds = simulation.step.as_secs_f64().max(0.001);
    loop {
        let elapsed = started.elapsed();
        if elapsed >= simulation.step {
            break;
        }
        let share = elapsed.as_secs_f64() / seconds;
        let is_first = elapsed.is_zero();
        simulation.set(SetupState::Running {
            step: SetupStep::ClaudeCode,
            progress: Some(SetupProgress {
                attempt: 1,
                bytes: whole(INSTALLER_BYTES as f64 * share),
                bytes_per_second: if is_first {
                    0
                } else {
                    whole(INSTALLER_BYTES as f64 / seconds)
                },
                retry_in_seconds: None,
                done: Some(whole(INSTALLER_BYTES as f64 * share)),
                total: Some(whole(INSTALLER_BYTES as f64)),
            }),
        });
        tokio::time::sleep(PROGRESS_INTERVAL.min(simulation.step - elapsed)).await;
    }
}

fn whole(value: f64) -> u32 {
    // Saturates; the simulated sizes stay far below.
    value as u32
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::children::ChildRegistry;

    fn simulation(step: Duration) -> (Simulation, Arc<Mutex<Vec<SetupState>>>) {
        simulation_with(step, watch::Sender::new(true).subscribe())
    }

    fn simulation_with(
        step: Duration,
        has_claude: watch::Receiver<bool>,
    ) -> (Simulation, Arc<Mutex<Vec<SetupState>>>) {
        let reports = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&reports);
        let report: ReportFn = Box::new(move |update| {
            if let RuntimeUpdate::Setup(state) = update {
                seen.lock().unwrap().push(state);
            }
        });
        let runtime = Arc::new(FakeRuntime::new(
            Duration::from_millis(100),
            ChildRegistry::new(std::env::temp_dir().join("cm-fake-setup-unused")),
        ));
        let simulation = Simulation {
            runtime,
            id: InstanceId::generate(),
            report: Arc::new(report),
            setup: watch::Sender::new(Some(SetupState::Pending)),
            has_claude,
            pause: Duration::from_millis(100),
            step,
        };
        (simulation, reports)
    }

    #[tokio::test(start_paused = true)]
    async fn an_account_takes_claude_codes_step_only_while_it_has_claude() {
        let has_claude = watch::Sender::new(false);
        let (simulation, reports) = simulation_with(Duration::from_secs(3), has_claude.subscribe());
        let runtime = Arc::clone(&simulation.runtime);
        let id = simulation.id;
        let ended = CancellationToken::new();
        let running = tokio::spawn(run(simulation, ended.clone()));
        let steps = || {
            let mut steps: Vec<Option<SetupStep>> = Vec::new();
            for state in reports.lock().unwrap().drain(..) {
                let step = match state {
                    SetupState::Running { step, .. } => Some(step),
                    _ => None,
                };
                if steps.last() != Some(&step) {
                    steps.push(step);
                }
            }
            steps
        };
        let (system, packages) = (Some(SetupStep::System), Some(SetupStep::Packages));
        let claude_code = Some(SetupStep::ClaudeCode);
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_eq!(steps(), [system, packages, None]);
        assert!(!lock(&runtime.claude_code).contains(&id));

        // Taken away again while it is installed: that ends at once.
        has_claude.send_replace(true);
        tokio::time::sleep(Duration::from_secs(1)).await;
        has_claude.send_replace(false);
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_eq!(steps(), [claude_code, None]);
        assert!(!lock(&runtime.claude_code).contains(&id));

        has_claude.send_replace(true);
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_eq!(steps(), [claude_code, None]);
        assert!(lock(&runtime.claude_code).contains(&id));
        ended.cancel();
        running.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn steps_follow_the_real_order_with_download_progress() {
        let (simulation, reports) = simulation(Duration::from_secs(3));
        let started = Instant::now();
        simulate(&simulation).await;
        assert_eq!(started.elapsed(), Duration::from_millis(9_100));
        let reports = reports.lock().unwrap().clone();
        let steps: Vec<SetupState> = reports
            .iter()
            .map(|state| match state {
                SetupState::Running { step, .. } => SetupState::Running {
                    step: *step,
                    progress: None,
                },
                other => other.clone(),
            })
            .collect();
        let running = |step| SetupState::Running {
            step,
            progress: None,
        };
        assert_eq!(
            steps,
            [
                running(SetupStep::System),
                running(SetupStep::Packages),
                running(SetupStep::ClaudeCode),
                running(SetupStep::ClaudeCode),
                running(SetupStep::ClaudeCode),
                SetupState::Done,
            ]
        );
        let downloaded: Vec<_> = reports
            .iter()
            .filter_map(|state| match state {
                SetupState::Running {
                    progress: Some(progress),
                    ..
                } => Some((
                    progress.bytes,
                    progress.bytes_per_second,
                    progress.done,
                    progress.total,
                )),
                _ => None,
            })
            .collect();
        // A third of the compressed binary a second, with its size known.
        let total = Some(102_117_787);
        assert_eq!(
            downloaded,
            [
                (0, 0, Some(0), total),
                (34_039_262, 34_039_262, Some(34_039_262), total),
                (68_078_524, 34_039_262, Some(68_078_524), total)
            ]
        );
        assert_eq!(*simulation.setup.borrow(), Some(SetupState::Done));
        assert!(lock(&simulation.runtime.provisioned).contains(&simulation.id));
    }

    #[tokio::test(start_paused = true)]
    async fn stopping_ends_the_setup_unfinished() {
        let (simulation, reports) = simulation(Duration::from_secs(3));
        let ended = CancellationToken::new();
        let stop = ended.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(4)).await;
            stop.cancel();
        });
        let runtime = Arc::clone(&simulation.runtime);
        let id = simulation.id;
        run(simulation, ended).await;
        assert!(!lock(&runtime.provisioned).contains(&id));
        assert!(!reports.lock().unwrap().contains(&SetupState::Done));
    }
}
