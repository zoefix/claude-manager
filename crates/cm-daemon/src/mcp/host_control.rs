//! Who controls this computer through the `host` server right now, the guard process that
//! shows it (menu bar or tray icon, stop shortcut), stopping it all, and the permissions it
//! needs.

mod check;

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::HostControlStatus;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use self::check::Checks;
use crate::children::ChildRegistry;
use crate::errors::Chain;
use crate::store_handle::StoreHandle;

/// How long the guard may take to leave once told to.
const GUARD_EXIT: Duration = Duration::from_secs(2);
/// The build slots' folder in the daemon's `run`, which stays when that is emptied at each start.
pub(crate) const BUILD_SLOTS_DIR: &str = "host-builds";

pub(crate) struct HostControl {
    program: Option<PathBuf>,
    /// The accounts' folders; each account's control state goes in `<id>/hostctl`.
    instances: Option<PathBuf>,
    store: StoreHandle,
    children: ChildRegistry,
    connections: Mutex<Connections>,
    changes: watch::Sender<BTreeSet<InstanceId>>,
    guard_task: OnceLock<()>,
    checks: Checks,
}

#[derive(Default)]
struct Connections {
    next: u64,
    open: HashMap<u64, (InstanceId, CancellationToken)>,
}

/// One open connection; dropping it says the connection ended.
pub(crate) struct Connected {
    id: u64,
    control: Arc<HostControl>,
}

impl Drop for Connected {
    fn drop(&mut self) {
        self.control.forget(self.id);
    }
}

impl HostControl {
    pub(crate) fn new(
        program: Option<PathBuf>,
        instances: Option<PathBuf>,
        store: StoreHandle,
        children: ChildRegistry,
    ) -> Arc<Self> {
        Arc::new(Self {
            program,
            instances,
            store,
            children,
            connections: Mutex::default(),
            changes: watch::Sender::new(BTreeSet::new()),
            guard_task: OnceLock::new(),
            checks: Checks::default(),
        })
    }

    pub(crate) fn program(&self) -> Option<&PathBuf> {
        self.program.as_ref()
    }

    /// Where an account's detached jobs and call log go.
    pub(crate) fn state_dir(&self, instance: InstanceId) -> Option<PathBuf> {
        self.instances
            .as_ref()
            .map(|instances| instances.join(instance.to_string()).join("hostctl"))
    }

    /// The input lease every account's control program shares, in the daemon's `run`
    /// folder next to `instances` (emptied at each start, which is all a lease needs).
    pub(crate) fn input_lease(&self) -> Option<PathBuf> {
        Some(self.run_dir()?.join("host-input.lease"))
    }

    /// The build slots every account's control program shares, in the same `run` folder:
    /// slots are file locks, which their holders give back when they exit.
    pub(crate) fn build_slots(&self) -> Option<PathBuf> {
        Some(self.run_dir()?.join(BUILD_SLOTS_DIR))
    }

    fn run_dir(&self) -> Option<PathBuf> {
        Some(self.instances.as_ref()?.parent()?.join("run"))
    }

    /// Records a connection until the returned value is dropped; `cancel` ends it.
    pub(crate) fn connected(
        self: &Arc<Self>,
        instance: InstanceId,
        cancel: CancellationToken,
    ) -> Connected {
        self.start_guard_task();
        let id = {
            let mut connections = self.lock();
            connections.next += 1;
            let id = connections.next;
            connections.open.insert(id, (instance, cancel));
            id
        };
        self.publish();
        tracing::info!(%instance, "an account started controlling this computer");
        Connected {
            id,
            control: Arc::clone(self),
        }
    }

    fn forget(&self, id: u64) {
        let removed = self.lock().open.remove(&id);
        if let Some((instance, _)) = removed {
            tracing::info!(%instance, "an account stopped controlling this computer");
        }
        self.publish();
    }

    /// Ends every connection; their programs and what they started stop with them.
    pub(crate) fn stop_all(&self) {
        let open: Vec<CancellationToken> = self
            .lock()
            .open
            .values()
            .map(|(_, cancel)| cancel.clone())
            .collect();
        if !open.is_empty() {
            tracing::info!(
                connections = open.len(),
                "stopping all control of this computer"
            );
        }
        for cancel in open {
            cancel.cancel();
        }
    }

    /// Ends every open connection belonging to `instance`.
    pub(crate) fn stop_instance(&self, instance: InstanceId) {
        let open: Vec<CancellationToken> = self
            .lock()
            .open
            .values()
            .filter(|(owner, _)| *owner == instance)
            .map(|(_, cancel)| cancel.clone())
            .collect();
        if !open.is_empty() {
            tracing::info!(
                %instance,
                connections = open.len(),
                "stopping control of this computer for a disabled account"
            );
        }
        for cancel in open {
            cancel.cancel();
        }
    }

    pub(crate) async fn status(&self) -> HostControlStatus {
        let active = self.active().into_iter().collect();
        let Some(program) = &self.program else {
            return HostControlStatus {
                active,
                ..HostControlStatus::default()
            };
        };
        let report = self.checks.run(program).await;
        HostControlStatus {
            available: true,
            screen_recording: report.permissions.and_then(|found| found.screen_recording),
            accessibility: report.permissions.and_then(|found| found.accessibility),
            active,
            check_problem: report.problem,
            is_gui_session_lost: report.is_gui_session_lost,
        }
    }

    fn active(&self) -> BTreeSet<InstanceId> {
        self.lock()
            .open
            .values()
            .map(|(instance, _)| *instance)
            .collect()
    }

    fn publish(&self) {
        let active = self.active();
        self.changes.send_if_modified(|current| {
            let is_changed = *current != active;
            *current = active;
            is_changed
        });
    }

    fn start_guard_task(self: &Arc<Self>) {
        let Some(program) = self.program.clone() else {
            return;
        };
        self.guard_task.get_or_init(|| {
            let control = Arc::downgrade(self);
            let changes = self.changes.subscribe();
            tokio::spawn(run_guard(program, control, changes));
        });
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Connections> {
        self.connections
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// Keeps one guard process while any account is connected, telling it who is.
async fn run_guard(
    program: PathBuf,
    control: Weak<HostControl>,
    mut changes: watch::Receiver<BTreeSet<InstanceId>>,
) {
    let mut guard: Option<Guard> = None;
    loop {
        let active = changes.borrow_and_update().clone();
        let Some(host) = control.upgrade() else {
            break;
        };
        if active.is_empty() {
            if let Some(guard) = guard.take() {
                guard.close().await;
            }
        } else {
            if guard.is_none() {
                guard = start_guard(&program, &control, &host.children);
            }
            if let Some(stdin) = guard.as_mut().and_then(|guard| guard.stdin.as_mut()) {
                let names = names(&host.store, &active).await;
                let line = format!("{}\n", serde_json::json!({ "accounts": names }));
                if stdin.write_all(line.as_bytes()).await.is_err() {
                    guard = None;
                }
            }
        }
        drop(host);
        if changes.changed().await.is_err() {
            break;
        }
    }
    if let (Some(guard), Some(_host)) = (guard, control.upgrade()) {
        guard.close().await;
    }
}

/// The running guard process; dropping it stops the process and forgets its record.
struct Guard {
    child: Child,
    stdin: Option<ChildStdin>,
    /// Taken at the start: `Child::id` answers `None` once the process was waited for.
    pid: Option<u32>,
    children: ChildRegistry,
}

impl Guard {
    /// Closes its input so it leaves, and stops it if it lingers.
    async fn close(mut self) {
        drop(self.stdin.take());
        if tokio::time::timeout(GUARD_EXIT, self.child.wait())
            .await
            .is_err()
        {
            let _ = self.child.start_kill();
            let _ = self.child.wait().await;
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
        if let Some(pid) = self.pid {
            self.children.forget(pid);
        }
    }
}

fn start_guard(
    program: &PathBuf,
    control: &Weak<HostControl>,
    children: &ChildRegistry,
) -> Option<Guard> {
    let mut command = tokio::process::Command::new(program);
    command
        .arg("guard")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = match cm_platform::spawn_child(&mut command) {
        Ok(child) => child,
        Err(error) => {
            tracing::warn!(error = %Chain(&error), "could not start the control guard");
            return None;
        }
    };
    let pid = child.id();
    if let Some(pid) = pid {
        children.record(pid);
    }
    let stdout = child.stdout.take();
    let guard = Guard {
        stdin: child.stdin.take(),
        child,
        pid,
        children: children.clone(),
    };
    let (Some(_), Some(stdout)) = (&guard.stdin, stdout) else {
        return None;
    };
    let control = control.clone();
    tokio::spawn(async move {
        let mut lines = BufReader::new(stdout).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if line.trim() == "stop"
                && let Some(control) = control.upgrade()
            {
                control.stop_all();
            }
        }
    });
    Some(guard)
}

async fn names(store: &StoreHandle, active: &BTreeSet<InstanceId>) -> Vec<String> {
    let ids: Vec<InstanceId> = active.iter().copied().collect();
    store
        .call(move |store| {
            Ok(ids
                .iter()
                .map(|id| {
                    store
                        .instance(*id)
                        .ok()
                        .flatten()
                        .map_or_else(|| id.to_string(), |instance| instance.name.to_string())
                })
                .collect())
        })
        .await
        .unwrap_or_default()
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    use cm_proto::HostCheckProblem;
    use cm_store::Store;

    use super::*;

    fn answer(program: &Path, body: &str) {
        std::fs::write(program, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[tokio::test]
    async fn status_explains_a_check_that_keeps_failing_until_one_works() {
        let dir = tempfile::TempDir::new().unwrap();
        let program = dir.path().join("cm-hostctl");
        answer(&program, "echo 'not json'");
        let control = HostControl::new(
            Some(program.clone()),
            None,
            StoreHandle::new(Store::open_in_memory().unwrap()),
            ChildRegistry::new(dir.path().join("pids")),
        );

        let first = control.status().await;
        assert!(first.available);
        assert_eq!(first.check_problem, None, "one failure is not reported");
        assert_eq!((first.screen_recording, first.accessibility), (None, None));
        let second = control.status().await;
        assert_eq!(second.check_problem, Some(HostCheckProblem::Unreadable));
        assert_eq!(
            (second.screen_recording, second.accessibility),
            (None, None)
        );

        answer(
            &program,
            r#"printf '{"screenRecording":false,"accessibility":true}\n'"#,
        );
        let fixed = control.status().await;
        assert_eq!(fixed.check_problem, None);
        assert_eq!(
            (fixed.screen_recording, fixed.accessibility),
            (Some(false), Some(true))
        );

        answer(&program, "exit 1");
        let blip = control.status().await;
        assert_eq!(
            blip.check_problem, None,
            "one failure keeps the last answer"
        );
        assert_eq!(
            (blip.screen_recording, blip.accessibility),
            (Some(false), Some(true))
        );
        let failing = control.status().await;
        assert_eq!(failing.check_problem, Some(HostCheckProblem::Unreadable));
        assert_eq!(
            (failing.screen_recording, failing.accessibility),
            (None, None)
        );
        assert!(!failing.is_gui_session_lost);
    }

    fn records(pids: &Path) -> Vec<u32> {
        std::fs::read_dir(pids)
            .unwrap()
            .filter_map(|entry| entry.ok()?.path().file_stem()?.to_str()?.parse().ok())
            .collect()
    }

    async fn eventually(mut done: impl FnMut() -> bool) -> bool {
        for _ in 0..400 {
            if done() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        false
    }

    fn guarded(dir: &Path, script: &str) -> (Arc<HostControl>, PathBuf) {
        let program = dir.join("cm-hostctl");
        answer(&program, script);
        let pids = dir.join("pids");
        std::fs::create_dir(&pids).unwrap();
        let control = HostControl::new(
            Some(program),
            None,
            StoreHandle::new(Store::open_in_memory().unwrap()),
            ChildRegistry::new(pids.clone()),
        );
        (control, pids)
    }

    #[tokio::test]
    async fn every_guard_that_ended_leaves_no_record_behind() {
        let dir = tempfile::TempDir::new().unwrap();
        let (control, pids) = guarded(dir.path(), "exec cat >/dev/null");
        let mut guards = Vec::new();
        for _ in 0..3 {
            let connection = control.connected(InstanceId::generate(), CancellationToken::new());
            let mut started = None;
            assert!(
                eventually(|| {
                    started = records(&pids).into_iter().find(|pid| !guards.contains(pid));
                    started.is_some()
                })
                .await,
                "the guard never started"
            );
            let guard = started.unwrap();
            guards.push(guard);
            drop(connection);
            assert!(
                eventually(|| cm_platform::ProcessIdentity::of(guard).unwrap().is_none()).await,
                "guard {guard} outlived its last connection"
            );
        }
        assert!(
            eventually(|| records(&pids).is_empty()).await,
            "records left by the guards {guards:?}: {:?}",
            records(&pids)
        );
    }

    #[tokio::test]
    async fn a_guard_that_stopped_reading_leaves_no_record_behind() {
        let dir = tempfile::TempDir::new().unwrap();
        let closed = dir.path().join("closed");
        let script = format!(
            "read -r line; exec 0<&-; : > '{}'; exec sleep 30",
            closed.display()
        );
        let (control, pids) = guarded(dir.path(), &script);
        let _first = control.connected(InstanceId::generate(), CancellationToken::new());
        assert!(eventually(|| closed.exists()).await, "the guard never read");
        let guard = records(&pids)[0];
        // Telling it about a second account fails: the guard is given up.
        let _second = control.connected(InstanceId::generate(), CancellationToken::new());
        assert!(
            eventually(|| cm_platform::ProcessIdentity::of(guard).unwrap().is_none()).await,
            "the guard that stopped reading still runs"
        );
        assert!(
            eventually(|| !records(&pids).contains(&guard)).await,
            "the record of guard {guard} stayed"
        );
    }

    #[tokio::test]
    async fn status_says_when_the_daemon_outlived_its_login() {
        let dir = tempfile::TempDir::new().unwrap();
        let program = dir.path().join("cm-hostctl");
        answer(&program, r#"printf '{"guiSession":"lost"}\n'"#);
        let control = HostControl::new(
            Some(program.clone()),
            None,
            StoreHandle::new(Store::open_in_memory().unwrap()),
            ChildRegistry::new(dir.path().join("pids")),
        );
        let lost = control.status().await;
        assert!(lost.available && lost.is_gui_session_lost);
        assert_eq!(lost.check_problem, None);
        assert_eq!((lost.screen_recording, lost.accessibility), (None, None));

        answer(
            &program,
            r#"printf '{"guiSession":"active","screenRecording":true,"accessibility":true}\n'"#,
        );
        let restarted = control.status().await;
        assert!(!restarted.is_gui_session_lost);
        assert_eq!(
            (restarted.screen_recording, restarted.accessibility),
            (Some(true), Some(true))
        );
    }
}
