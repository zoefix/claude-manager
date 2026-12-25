//! The handles of one running VM, and the task that watches it.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use cm_guest::{GuestAuth, GuestClient, RunOpts};
use cm_netstack::LinkHandle;
use cm_vm::{FileShareProvider, GuestChannel, ShareSet, VmControl, VmEvent};
use parking_lot::Mutex;
use tokio::sync::{Notify, mpsc, watch};
use tokio_util::sync::CancellationToken;

use crate::connect;
use crate::conversation_move::View;
use crate::conversation_status::{ConversationMount, ConversationMove};
use crate::desktop::{DESKTOP_END_LIMIT, OpenDesktops};
use crate::error::{InstanceError, Result};
use crate::guest_queries::QueryHelper;
use crate::lifecycle;
use crate::runtime::Inner;
use crate::spec::{Project, StopMode};
use crate::store::UserRecord;

const POWEROFF_SCRIPT: &str = "systemctl --no-block poweroff\n";
/// Opening the channel, sudo and systemctl: a hung guest must not stall the stop.
const POWEROFF_REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const POWEROFF_TIMEOUT: Duration = Duration::from_secs(15);
const ACPI_TIMEOUT: Duration = Duration::from_secs(10);
const FORCE_TIMEOUT: Duration = Duration::from_secs(5);

/// Whether the VM is still there, as reported by the helper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum VmRun {
    Alive,
    GuestStopped,
    Crashed(String),
}

impl VmRun {
    pub(crate) fn has_ended(&self) -> bool {
        !matches!(self, Self::Alive)
    }
}

/// How far first-time setup came in this Linux, as this boot found it recorded there (`provision`)
/// or got it to since.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum SetUp {
    /// Not to its end, or not looked at yet.
    Not,
    /// The system and the packages: all an account without Claude needs.
    WithoutClaude,
    /// Claude Code as well.
    Whole,
}

pub(crate) struct MachineParts {
    pub generation: u64,
    pub cpus: u32,
    pub memory_mib: u64,
    pub control: Box<dyn VmControl>,
    pub guest: Arc<dyn GuestChannel>,
    pub shares: Arc<dyn FileShareProvider>,
    pub link: LinkHandle,
    pub auth: GuestAuth,
    pub user: UserRecord,
    pub applied: ShareSet,
    pub hidden: Vec<PathBuf>,
    /// What was said about the folders the launch left out.
    pub refusals: Vec<String>,
    pub tasks: CancellationToken,
    /// The runtime's shutdown: once cancelled, nothing waits for the guest any more.
    pub shutdown: CancellationToken,
}

pub(crate) struct Machine {
    pub generation: u64,
    /// The processors and memory (MiB) this boot was given.
    pub cpus: u32,
    pub memory_mib: u64,
    /// Dropping the last reference kills the helper, and the VM with it.
    control: Mutex<Option<Arc<dyn VmControl>>>,
    guest: Arc<dyn GuestChannel>,
    pub shares: Arc<dyn FileShareProvider>,
    link: Mutex<Option<LinkHandle>>,
    client: Mutex<Option<GuestClient>>,
    auth: GuestAuth,
    pub user: UserRecord,
    run: watch::Receiver<VmRun>,
    /// What the helper currently exposes.
    applied: Mutex<ShareSet>,
    /// The folders this boot hides inside the shared ones (`VmSpec::hidden`).
    pub hidden: Vec<PathBuf>,
    /// What the last update of the shared folders did with the conversation view, and how moving
    /// conversations into it goes; only `conversation_move` changes it.
    pub view: watch::Sender<View>,
    /// The projects the last update of the shared folders left out because their folder failed
    /// its check (gone, replaced, not answering); `late_folders` looks at them again.
    missing: Mutex<Vec<Project>>,
    /// What the last update of the shared folders said about those it left out, and why it
    /// failed, if it did: updates that `late_folders` repeats do not say the same again.
    refusals: Mutex<Vec<String>>,
    share_failure: Mutex<Option<String>>,
    /// Background work tied to this VM; cancelled when it goes away.
    pub tasks: CancellationToken,
    shutdown: CancellationToken,
    pub retry_provisioning: Notify,
    set_up: Mutex<SetUp>,
    /// This boot wrote the guest browser's wiring (`guest_browser`).
    pub is_browser_wired: AtomicBool,
    /// Answers the frequent conversation questions while this VM runs.
    pub queries: QueryHelper,
    /// Claude Desktop's open sessions, ended before a graceful poweroff.
    pub desktops: OpenDesktops,
}

impl Machine {
    pub(crate) fn new(parts: MachineParts) -> (Arc<Self>, watch::Sender<VmRun>) {
        let (run_sender, run) = watch::channel(VmRun::Alive);
        let machine = Arc::new(Self {
            generation: parts.generation,
            cpus: parts.cpus,
            memory_mib: parts.memory_mib,
            control: Mutex::new(Some(Arc::from(parts.control))),
            guest: parts.guest,
            shares: parts.shares,
            link: Mutex::new(Some(parts.link)),
            client: Mutex::new(None),
            auth: parts.auth,
            user: parts.user,
            run,
            applied: Mutex::new(parts.applied),
            hidden: parts.hidden,
            view: watch::Sender::new(View::new()),
            missing: Mutex::default(),
            refusals: Mutex::new(parts.refusals),
            share_failure: Mutex::default(),
            tasks: parts.tasks,
            shutdown: parts.shutdown,
            retry_provisioning: Notify::new(),
            set_up: Mutex::new(SetUp::Not),
            is_browser_wired: AtomicBool::new(false),
            queries: QueryHelper::new(),
            desktops: OpenDesktops::default(),
        });
        (machine, run_sender)
    }

    pub(crate) fn control(&self) -> Option<Arc<dyn VmControl>> {
        self.control.lock().clone()
    }

    pub(crate) fn guest(&self) -> &dyn GuestChannel {
        self.guest.as_ref()
    }

    pub(crate) fn auth(&self) -> &GuestAuth {
        &self.auth
    }

    /// The SSH connection, if it is up.
    pub(crate) fn client(&self) -> Option<GuestClient> {
        self.client
            .lock()
            .as_ref()
            .filter(|client| !client.is_closed())
            .cloned()
    }

    /// Whether the SSH connection has been up during this boot; it may have dropped since.
    pub(crate) fn has_connected(&self) -> bool {
        self.client.lock().is_some()
    }

    pub(crate) fn set_client(&self, client: GuestClient) {
        *self.client.lock() = Some(client);
    }

    /// The SSH connection, reconnecting once if it dropped (e.g. sshd restarted).
    pub(crate) async fn connected_client(&self) -> Result<GuestClient> {
        if let Some(client) = self.client() {
            return Ok(client);
        }
        if self.ended().is_some() {
            return Err(InstanceError::NotRunning);
        }
        let client = connect::connect_once(self.guest(), &self.auth).await?;
        self.set_client(client.clone());
        Ok(client)
    }

    pub(crate) fn ended(&self) -> Option<VmRun> {
        Some(self.run.borrow().clone()).filter(VmRun::has_ended)
    }

    /// Resolves when the VM has stopped or crashed.
    pub(crate) async fn wait_ended(&self) -> VmRun {
        let mut run = self.run.clone();
        match run.wait_for(VmRun::has_ended).await {
            Ok(run) => run.clone(),
            // The monitor only goes away with the runtime.
            Err(_) => VmRun::Crashed("the runtime is shutting down".into()),
        }
    }

    async fn ended_within(&self, limit: Duration) -> bool {
        tokio::time::timeout(limit, self.wait_ended()).await.is_ok()
    }

    pub(crate) fn set_up(&self) -> SetUp {
        *self.set_up.lock()
    }

    pub(crate) fn note_set_up(&self, set_up: SetUp) {
        *self.set_up.lock() = set_up;
    }

    /// Whether the system and the packages are in place.
    pub(crate) fn is_set_up(&self) -> bool {
        self.set_up() != SetUp::Not
    }

    pub(crate) fn applied_shares(&self) -> ShareSet {
        self.applied.lock().clone()
    }

    pub(crate) fn set_applied_shares(&self, shares: ShareSet) {
        *self.applied.lock() = shares;
    }

    pub(crate) fn missing_projects(&self) -> Vec<Project> {
        self.missing.lock().clone()
    }

    pub(crate) fn set_missing_projects(&self, missing: Vec<Project>) {
        *self.missing.lock() = missing;
    }

    pub(crate) fn conversations(&self) -> ConversationMount {
        self.view.borrow().mount.clone()
    }

    /// `None` unless the conversation view is mounted.
    pub(crate) fn conversation_move(&self) -> Option<ConversationMove> {
        self.view.borrow().progress
    }

    /// Takes over what an update of the shared folders has to say about those it left out, and
    /// answers what of it the last one did not say.
    pub(crate) fn new_refusals(&self, refusals: Vec<String>) -> Vec<String> {
        let mut last = self.refusals.lock();
        let new = refusals
            .iter()
            .filter(|refusal| !last.contains(refusal))
            .cloned()
            .collect();
        *last = refusals;
        new
    }

    /// Takes over why an update of the shared folders failed, `None` when it did not, and
    /// answers it unless the last one failed the same way.
    pub(crate) fn new_share_failure(&self, failure: Option<String>) -> Option<String> {
        let mut last = self.share_failure.lock();
        if *last == failure {
            return None;
        }
        last.clone_from(&failure);
        failure
    }

    /// Graceful: Claude Desktop's sessions end first (at most 10 s), then
    /// `systemctl poweroff` (5 s to take it, 15 s to finish), then ACPI (10 s);
    /// always ends with a forced stop that kills the helper if it takes over 5 s.
    /// `escalate` cuts the graceful part short; the runtime's shutdown skips
    /// all waiting and kills the helper at once.
    pub(crate) async fn shut_down(&self, mode: StopMode, escalate: &CancellationToken) {
        self.tasks.cancel();
        let orderly = async {
            if mode == StopMode::Graceful && self.ended().is_none() {
                let graceful = async {
                    self.end_desktops().await;
                    if self.ended().is_none() {
                        self.power_off().await;
                    }
                };
                tokio::select! {
                    () = graceful => {}
                    () = escalate.cancelled() => {
                        tracing::info!("a forced stop cut the graceful stop short");
                    }
                }
            }
            self.force_stop().await;
        };
        tokio::select! {
            () = orderly => {}
            () = self.shutdown.cancelled() => {}
        }
        // Whatever happened above, the helper dies with our last reference.
        self.control.lock().take();
        let link = self.link.lock().take();
        if let Some(link) = link {
            link.detach().await;
        }
    }

    /// Whether a graceful stop would wait for Claude Desktop first.
    pub(crate) fn has_open_desktop(&self) -> bool {
        self.desktops.has_open()
    }

    /// Ends Claude Desktop the way closing its windows does, so nothing of it is left for the
    /// poweroff to wait on and its windows stop streaming. Without a connection its sessions
    /// are gone already; a VM that goes away meanwhile ends the wait.
    async fn end_desktops(&self) {
        if self.client().is_none() {
            return;
        }
        let started = tokio::time::Instant::now();
        let ended = tokio::select! {
            ended = self.desktops.end_all(DESKTOP_END_LIMIT) => ended,
            ended = self.wait_ended() => {
                tracing::info!(?ended, "Linux ended while Claude Desktop was ending");
                return;
            }
        };
        let Some(ended) = ended else {
            return;
        };
        let elapsed_ms = started.elapsed().as_millis();
        if ended.is_complete {
            tracing::info!(
                sessions = ended.sessions,
                elapsed_ms,
                "Claude Desktop ended before Linux powers off"
            );
        } else {
            tracing::warn!(
                sessions = ended.sessions,
                elapsed_ms,
                "Claude Desktop did not end in time; powering Linux off anyway"
            );
        }
    }

    async fn power_off(&self) {
        if let Some(client) = self.client() {
            let request = client.run(POWEROFF_SCRIPT, RunOpts::sudo());
            // The connection may drop before the answer; the VM event decides.
            match tokio::time::timeout(POWEROFF_REQUEST_TIMEOUT, request).await {
                Ok(Ok(_)) => {}
                Ok(Err(error)) => tracing::debug!(%error, "poweroff request ended early"),
                Err(_) => tracing::warn!("Linux did not take the poweroff request"),
            }
            if self.ended_within(POWEROFF_TIMEOUT).await {
                return;
            }
            tracing::warn!("Linux did not power off; asking through ACPI");
        }
        let Some(control) = self.control() else {
            return;
        };
        match control.request_stop().await {
            Ok(()) if self.ended_within(ACPI_TIMEOUT).await => {}
            Ok(()) => tracing::warn!("Linux ignored the ACPI stop request"),
            Err(error) => tracing::warn!(%error, "ACPI stop request failed"),
        }
    }

    async fn force_stop(&self) {
        let Some(control) = self.control() else {
            return;
        };
        match tokio::time::timeout(FORCE_TIMEOUT, control.force_stop()).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => tracing::warn!(%error, "forced stop failed"),
            Err(_) => tracing::warn!("the VM helper did not stop within 5 s; killing it"),
        }
    }

    /// Immediate teardown without waiting: kills the helper and drops the link.
    pub(crate) fn kill(&self) {
        self.tasks.cancel();
        self.control.lock().take();
        self.link.lock().take();
    }
}

/// Drains the helper's events; on the VM's end hands over to lifecycle cleanup.
pub(crate) async fn monitor(
    inner: Arc<Inner>,
    generation: u64,
    mut events: mpsc::Receiver<VmEvent>,
    run: watch::Sender<VmRun>,
) {
    let ended = loop {
        let event = tokio::select! {
            () = inner.shutdown.cancelled() => return,
            event = events.recv() => event,
        };
        match event {
            Some(VmEvent::Running) => tracing::debug!(instance = %inner.spec.id, "VM running"),
            Some(VmEvent::NicDisconnected(message)) => {
                inner.warn(format!("the network interface disconnected: {message}"));
            }
            Some(VmEvent::GuestStopped) => break VmRun::GuestStopped,
            Some(VmEvent::Crashed(reason)) => break VmRun::Crashed(reason),
            None => break VmRun::Crashed("the VM helper went away".into()),
        }
    };
    tracing::info!(instance = %inner.spec.id, generation, ?ended, "VM ended");
    run.send_if_modified(|current| {
        let is_first = !current.has_ended();
        if is_first {
            *current = ended.clone();
        }
        is_first
    });
    lifecycle::on_vm_ended(&inner, generation, ended).await;
}
