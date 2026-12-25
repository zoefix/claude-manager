//! The daemon's side of one account's hub: reads what the hub asks, checks every request,
//! and carries each accepted connection over an `attach` program of its own.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bytes::Bytes;
use cm_instance::MCP_BRIDGE;
use cm_model::InstanceId;
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot, watch};
use tokio_util::sync::CancellationToken;

use super::codex::ConversationToken;
use super::connection::splice;
use super::host_process::HostProcess;
use super::limits::{Limits, Place, Refusal};
use super::pipe::{GuestPipe, Launcher, ToGuest};
use super::protocol::{FromHub, LineSplitter, ListenFor, ToHub};
use super::{JobOwner, McpHost, Target};
use crate::errors::Chain;

/// Lines waiting for the hub; more means the hub stopped reading.
const OUTBOX: usize = 256;
/// Unreadable lines a hub may send before it counts as broken.
const MAX_BAD_LINES: u32 = 64;
const CONNECT_LIMIT: Duration = Duration::from_secs(10);
/// How long a connection may take to be checked and prepared while it holds one of the
/// account's places. Linux gives up on an unclaimed connection after 30 seconds.
const PREPARE_LIMIT: Duration = Duration::from_secs(15);
const LISTEN_LIMIT: Duration = Duration::from_secs(5);
const REFRESH_EVERY: Duration = Duration::from_secs(20);

/// One account's bridge, kept across hub restarts.
pub(crate) struct AccountBridge {
    pub(crate) instance: InstanceId,
    limits: Limits,
    /// Forwarded servers' ports inside Linux, by server id.
    ports: Mutex<BTreeMap<String, u16>>,
    ready: watch::Sender<bool>,
    requests: mpsc::Sender<ListenRequest>,
    queue: tokio::sync::Mutex<mpsc::Receiver<ListenRequest>>,
    /// Serializes writing the registration into Linux; holds the number of the settings read
    /// last written.
    pub(super) registration: tokio::sync::Mutex<u64>,
    /// Numbers settings reads for the registration in the order they started.
    pub(super) registration_reads: AtomicU64,
    /// The registration the current hub run last wrote, while Linux's files are as it left
    /// them: writing it again would change nothing.
    applied: Mutex<Option<Applied>>,
    /// The number of the settings (`McpHost::changes`) this hub run last registered.
    registered: watch::Sender<Option<u64>>,
    /// What the hub listens for: the forwarded MCP servers last asked for, then the SSH
    /// forwards. Held across each request so the last list sent is the latest.
    listening: tokio::sync::Mutex<Listening>,
    /// Counts hub runs, so what one hub confirmed is never taken for the next one's.
    runs: AtomicU64,
    /// Whether the account has Claude, whose own settings the registration is written into.
    has_claude: watch::Sender<bool>,
}

#[derive(Default)]
struct Listening {
    mcp: Vec<ListenFor>,
    ssh: Vec<ListenFor>,
    /// The list a hub run listens for in full, and which run that is.
    confirmed: Option<(u64, Vec<ListenFor>)>,
}

/// A registration Linux holds: the snapshot written, and how its files were left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Applied {
    pub(super) snapshot: [u8; 32],
    pub(super) files: String,
}

struct ListenRequest {
    listen: Vec<ListenFor>,
    reply: oneshot::Sender<BTreeMap<String, u16>>,
}

/// How a hub run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ended {
    Exited,
    Broken(&'static str),
}

impl AccountBridge {
    pub(crate) fn new(instance: InstanceId) -> Arc<Self> {
        let (requests, queue) = mpsc::channel(8);
        Arc::new(Self {
            instance,
            limits: Limits::new(),
            ports: Mutex::default(),
            ready: watch::Sender::new(false),
            requests,
            queue: tokio::sync::Mutex::new(queue),
            registration: tokio::sync::Mutex::new(0),
            registration_reads: AtomicU64::new(0),
            applied: Mutex::default(),
            registered: watch::Sender::new(None),
            listening: tokio::sync::Mutex::default(),
            runs: AtomicU64::new(0),
            has_claude: watch::Sender::new(true),
        })
    }

    /// Claude's own settings are left alone from here on, or written again at once.
    pub(crate) fn set_has_claude(&self, has_claude: bool) {
        self.has_claude.send_if_modified(|current| {
            let is_changed = *current != has_claude;
            *current = has_claude;
            is_changed
        });
    }

    pub(super) fn has_claude(&self) -> bool {
        *self.has_claude.borrow()
    }

    /// Returns once nothing is being written into Claude's settings.
    pub(crate) async fn until_registered(&self) {
        drop(self.registration.lock().await);
    }

    /// How the account's places for connections stand.
    #[cfg(test)]
    #[cfg(unix)]
    pub(super) fn taken(&self) -> super::limits::Taken {
        self.limits.taken()
    }

    /// The connections the account holds open now, of all its conversations together.
    pub(crate) fn open_connections(&self) -> usize {
        self.limits.taken().open
    }

    /// Whether a hub runs in the account's Linux.
    pub(super) fn hub_runs(&self) -> watch::Receiver<bool> {
        self.ready.subscribe()
    }

    pub(super) fn applied(&self) -> Option<Applied> {
        self.applied
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(super) fn set_applied(&self, applied: Option<Applied>) {
        *self.applied.lock().unwrap_or_else(PoisonError::into_inner) = applied;
    }

    pub(super) fn set_registered(&self, revision: Option<u64>) {
        self.registered.send_replace(revision);
    }

    /// Waits until Linux holds no registration older than the settings numbered `revision`.
    pub(super) async fn registers(&self, revision: u64) {
        let mut registered = self.registered.subscribe();
        let _ = registered.wait_for(|held| *held >= Some(revision)).await;
    }

    /// Has the hub listen for exactly `listen` (and the SSH forwards) and returns their
    /// ports inside Linux. Waits a moment for a hub that is starting; empty when there is
    /// none.
    pub(crate) async fn listen(&self, listen: Vec<ListenFor>) -> BTreeMap<String, u16> {
        let mut listening = self.listening.lock().await;
        listening.mcp = listen;
        self.send_listen(&mut listening).await
    }

    /// Replaces the SSH forwards the hub listens for, keeping the MCP servers'. `forwards`
    /// is read in turn, so the last list sent is always the latest.
    pub(crate) async fn listen_ssh(
        &self,
        forwards: impl FnOnce() -> Vec<ListenFor>,
    ) -> BTreeMap<String, u16> {
        let mut listening = self.listening.lock().await;
        listening.ssh = forwards();
        self.send_listen(&mut listening).await
    }

    /// Both lists share the account's places, MCP servers first. A list the hub already
    /// listens for in full is not sent again: its listeners stay for as long as it runs.
    async fn send_listen(&self, listening: &mut Listening) -> BTreeMap<String, u16> {
        let listen: Vec<ListenFor> = listening
            .mcp
            .iter()
            .chain(&listening.ssh)
            .take(super::MAX_FORWARDED)
            .cloned()
            .collect();
        let run = self.runs.load(Ordering::SeqCst);
        if *self.ready.borrow()
            && listening
                .confirmed
                .as_ref()
                .is_some_and(|(confirmed_run, confirmed)| {
                    *confirmed_run == run && *confirmed == listen
                })
        {
            return self
                .ports
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
        }
        listening.confirmed = None;
        let mut ready = self.ready.subscribe();
        let asked = async {
            ready.wait_for(|ready| *ready).await.ok()?;
            let (reply, answer) = oneshot::channel();
            self.requests
                .send(ListenRequest {
                    listen: listen.clone(),
                    reply,
                })
                .await
                .ok()?;
            answer.await.ok()
        };
        let ports = tokio::time::timeout(LISTEN_LIMIT, asked)
            .await
            .ok()
            .flatten()
            .unwrap_or_default();
        if listen
            .iter()
            .all(|wanted| ports.contains_key(&wanted.server))
            && self.runs.load(Ordering::SeqCst) == run
        {
            listening.confirmed = Some((run, listen));
        }
        ports
    }

    fn set_ports(&self, ports: BTreeMap<String, u16>) {
        *self.ports.lock().unwrap_or_else(PoisonError::into_inner) = ports;
    }
}

struct HubRun(Arc<AccountBridge>);

impl Drop for HubRun {
    fn drop(&mut self) {
        self.0.ready.send_replace(false);
        self.0.runs.fetch_add(1, Ordering::SeqCst);
        self.0.set_ports(BTreeMap::new());
        self.0.set_applied(None);
        self.0.set_registered(None);
    }
}

/// Serves one hub until it exits or misbehaves. Connections it opens live on, until they end
/// or `connections` is cancelled (when Linux stops).
pub(crate) async fn serve(
    hub: GuestPipe,
    bridge: Arc<AccountBridge>,
    host: Arc<McpHost>,
    launcher: Arc<dyn Launcher>,
    connections: CancellationToken,
) -> Ended {
    let _run = HubRun(Arc::clone(&bridge));
    let updating = connections.child_token();
    let _updating = updating.clone().drop_guard();
    let GuestPipe { input, mut output } = hub;
    let (outbox, mut outgoing) = mpsc::channel::<ToHub>(OUTBOX);
    let mut queue = bridge.queue.lock().await;
    let mut waiting: VecDeque<oneshot::Sender<BTreeMap<String, u16>>> = VecDeque::new();
    let mut splitter = LineSplitter::default();
    let mut bad_lines = 0;
    let mut is_ready = false;
    let mut _vm_binding = None;
    loop {
        tokio::select! {
            () = connections.cancelled() => break Ended::Exited,
            chunk = output.recv() => {
                let Some(chunk) = chunk else { break Ended::Exited };
                let Ok(lines) = splitter.push(&chunk) else { break Ended::Broken("a line too long") };
                for line in lines {
                    match FromHub::parse(&line) {
                        Some(FromHub::Ready) if !is_ready => {
                            is_ready = true;
                            bridge.runs.fetch_add(1, Ordering::SeqCst);
                            bridge.set_applied(None);
                            bridge.ready.send_replace(true);
                            _vm_binding = Some(host.bind_vm(
                                Arc::clone(&bridge), Arc::clone(&launcher), updating.child_token(),
                            ));
                            tokio::spawn(update_registration(
                                Arc::clone(&bridge), Arc::clone(&host), Arc::clone(&launcher), updating.clone(),
                            ));
                        }
                        Some(FromHub::Open { conn, nonce, server, cwd, caller }) if is_ready => {
                            let request = Request { conn, nonce, server, cwd, caller };
                            admit(request, &bridge, &host, &launcher, &outbox, &connections);
                        }
                        Some(FromHub::Browse { url }) if is_ready => {
                            host.browse(bridge.instance, url);
                        }
                        Some(FromHub::Listening(ports)) if is_ready => {
                            bridge.set_ports(ports.clone());
                            if let Some(reply) = waiting.pop_front() {
                                let _ = reply.send(ports);
                            }
                        }
                        _ => {
                            bad_lines += 1;
                            tracing::debug!(instance = %bridge.instance, "ignored an unreadable line from the MCP hub");
                        }
                    }
                }
                if bad_lines > MAX_BAD_LINES {
                    break Ended::Broken("too many unreadable lines");
                }
            }
            Some(message) = outgoing.recv() => {
                if input.send(ToGuest::Data(Bytes::from(message.line()))).await.is_err() {
                    break Ended::Exited;
                }
            }
            Some(request) = queue.recv(), if waiting.len() < OUTBOX => {
                let line = ToHub::Listen { listen: request.listen }.line();
                if input.send(ToGuest::Data(Bytes::from(line))).await.is_err() {
                    break Ended::Exited;
                }
                waiting.push_back(request.reply);
            }
        }
    }
}

async fn update_registration(
    bridge: Arc<AccountBridge>,
    host: Arc<McpHost>,
    launcher: Arc<dyn Launcher>,
    cancel: CancellationToken,
) {
    let mut changes = host.changes();
    let mut looked_at = host.vm_watch_started();
    let mut has_claude = bridge.has_claude.subscribe();
    let mut interval =
        tokio::time::interval_at(tokio::time::Instant::now() + REFRESH_EVERY, REFRESH_EVERY);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut is_changed = false;
    loop {
        changes.borrow_and_update();
        looked_at.borrow_and_update();
        if *has_claude.borrow_and_update() {
            update(&bridge, &host, launcher.as_ref(), &cancel, is_changed).await;
        }
        is_changed = tokio::select! {
            () = cancel.cancelled() => return,
            _ = interval.tick() => false,
            result = changes.changed() => if result.is_err() { return } else { true },
            result = looked_at.changed() => if result.is_err() { return } else { false },
            result = has_claude.changed() => if result.is_err() { return } else { false },
        };
    }
}

/// Brings Claude's own settings in line once, unless `cancel` comes first.
async fn update(
    bridge: &AccountBridge,
    host: &McpHost,
    launcher: &dyn Launcher,
    cancel: &CancellationToken,
    is_changed: bool,
) {
    if is_changed {
        // What was just turned off goes before anything else is looked at, which may take
        // long; where nothing of it is this account's, there is nothing to write.
        let files = bridge.applied().map(|applied| applied.files);
        tokio::select! {
            biased;
            () = cancel.cancelled() => return,
            () = register(host, bridge, launcher, files.as_deref()) => {}
        }
    }
    // First how Linux's registration files are, so a registration they still hold is not
    // written again: from the scan while someone looks at the MCP list, else from the much
    // cheaper check alone.
    let files = if host.is_vm_watched() {
        tokio::select! {
            () = cancel.cancelled() => return,
            result = host.refresh_vm(bridge, launcher, cancel) => {
                result.unwrap_or_else(|reason| {
                    tracing::warn!(instance = %bridge.instance, reason, "could not refresh native VM MCP metadata");
                    None
                })
            }
        }
    } else {
        tokio::select! {
            () = cancel.cancelled() => return,
            files = host.vm_files(bridge, launcher, cancel) => files,
        }
    };
    tokio::select! {
        biased;
        () = cancel.cancelled() => {}
        () = register(host, bridge, launcher, files.as_deref()) => {}
    }
}

async fn register(
    host: &McpHost,
    bridge: &AccountBridge,
    launcher: &dyn Launcher,
    files: Option<&str>,
) {
    if let Err(error) = host.sync_registration(bridge, launcher, files).await {
        tracing::warn!(instance = %bridge.instance, %error, "could not synchronize persistent MCP settings");
    }
}

/// A server id as the logs show it: a task's id carries its run's token, which never goes
/// there.
fn shown(server: &str) -> std::borrow::Cow<'_, str> {
    for prefix in [
        crate::crew::TASK_SERVER_PREFIX,
        crate::crew::LEAD_SERVER_PREFIX,
        // What a conversation started before the crew may still ask for, in vain.
        "builtin:team/lead/",
    ] {
        if let Some((name, _)) = server
            .strip_prefix(prefix)
            .and_then(|rest| rest.split_once('/'))
        {
            return std::borrow::Cow::Owned(format!("{prefix}{name}/…"));
        }
    }
    std::borrow::Cow::Borrowed(server)
}

struct Request {
    conn: u64,
    nonce: String,
    server: String,
    cwd: Option<String>,
    caller: Option<super::protocol::HubCaller>,
}

/// Refuses at once what the account's limits do not allow; checks and carries the rest on a
/// task of its own.
fn admit(
    mut request: Request,
    bridge: &Arc<AccountBridge>,
    host: &Arc<McpHost>,
    launcher: &Arc<dyn Launcher>,
    outbox: &mpsc::Sender<ToHub>,
    connections: &CancellationToken,
) {
    let conversation = request
        .caller
        .as_mut()
        .and_then(|caller| host.conversations().recognize(bridge.instance, caller));
    let holder = request.caller.as_ref().map(|caller| match &caller.session {
        Some(session) => session.clone(),
        None => format!("pid {}", caller.pid),
    });
    let place = match bridge.limits.admit(holder) {
        Ok(place) => place,
        Err(refused) => {
            let reason = refused.refusal.reason();
            tracing::info!(
                instance = %bridge.instance,
                limit = refused.refusal.limit(),
                reason,
                open = refused.taken.open,
                callers = refused.taken.callers,
                conversation_open = refused.held,
                "refused an MCP connection"
            );
            let _ = outbox.try_send(ToHub::reject(request.conn, reason));
            return;
        }
    };
    let opening = Opening {
        request,
        conversation,
        bridge: Arc::clone(bridge),
        instance: bridge.instance,
        host: Arc::clone(host),
        launcher: Arc::clone(launcher),
        outbox: outbox.clone(),
        cancel: connections.child_token(),
        _place: place,
    };
    tokio::spawn(opening.run());
}

struct Opening {
    request: Request,
    /// Of a conversation with Codex: what it is known by, for the crew's own servers.
    conversation: Option<ConversationToken>,
    bridge: Arc<AccountBridge>,
    instance: InstanceId,
    host: Arc<McpHost>,
    launcher: Arc<dyn Launcher>,
    outbox: mpsc::Sender<ToHub>,
    cancel: CancellationToken,
    /// Holds this connection's place in the account and its conversation until it ends.
    _place: Place,
}

impl Opening {
    async fn run(self) {
        let Request {
            conn,
            nonce,
            server,
            cwd,
            ..
        } = &self.request;
        let conversation = self.conversation.as_ref();
        let target = tokio::select! {
            biased;
            () = self.cancel.cancelled() => return,
            target = tokio::time::timeout(
                PREPARE_LIMIT,
                self.host
                    .target_of(self.instance, conversation, server, cwd.as_deref()),
            ) => target,
        };
        let target = match target {
            Ok(Ok(target)) => target,
            Ok(Err(reason)) => return self.refuse(&reason),
            Err(_) => {
                tracing::warn!(instance = %self.instance, server = %shown(server), "preparing an MCP connection took too long");
                return self
                    .refuse("Claude Manager took too long to prepare this server; try again");
            }
        };
        // Held until the program has ended, however the connection ends.
        let _program = match target
            .starts_program()
            .then(|| self.host.programs().start())
            .transpose()
        {
            Ok(place) => place,
            Err(running) => return self.refuse_program(running),
        };
        match target {
            Target::Run(mut launch) => {
                let program = launch.program.display().to_string();
                let jobs = if launch.is_host_control {
                    let caller = self.request.caller.as_ref();
                    self.host.host_jobs().open(self.instance, caller).await
                } else {
                    None
                };
                if let Some(jobs) = &jobs {
                    launch.args.extend(jobs.arguments());
                }
                let (process, stdin, stdout) = match HostProcess::start(
                    &launch,
                    self.host.children(),
                ) {
                    Ok(started) => started,
                    Err(error) => {
                        tracing::warn!(instance = %self.instance, server = %shown(server), error = %Chain(&error), "could not start an MCP server");
                        return self.refuse(&format!("{program} could not be started on the host"));
                    }
                };
                let Some(pipe) = self.attach(*conn, nonce).await else {
                    process.stop().await;
                    return;
                };
                tracing::debug!(instance = %self.instance, server = %shown(server), "MCP connection to a program");
                let _connected = launch.is_host_control.then(|| {
                    self.host
                        .host_control()
                        .connected(self.instance, self.cancel.clone())
                });
                splice(pipe, stdout, stdin, &self.cancel).await;
                if self.cancel.is_cancelled() {
                    process.stop().await;
                } else {
                    process.finish().await;
                }
                if let Some(jobs) = jobs {
                    jobs.close().await;
                }
            }
            Target::CrewTask { crew, task, token } => {
                self.note_caller(JobOwner::Member { task: task.clone() })
                    .await;
                let Some(pipe) = self.attach(*conn, nonce).await else {
                    return;
                };
                crate::crew::serve_task(
                    crew,
                    task,
                    token,
                    Some(self.instance),
                    pipe,
                    self.cancel.clone(),
                )
                .await;
            }
            Target::CrewLead { crew, admission } => {
                let goal = admission.goal.clone();
                self.note_caller(JobOwner::Lead { goal }).await;
                let Some(pipe) = self.attach(*conn, nonce).await else {
                    return;
                };
                crate::crew::serve_lead(crew, admission, pipe, self.cancel.clone()).await;
            }
            Target::CrewOwn { crew, run, is_lead } => {
                let tools = crate::crew::OwnTools::new(crew, run, is_lead);
                if let Some(owner) = tools.owner() {
                    self.note_caller(owner).await;
                }
                let Some(pipe) = self.attach(*conn, nonce).await else {
                    return;
                };
                tools.serve(pipe, self.cancel.clone()).await;
            }
            Target::Sessions { chats, run } => {
                let Some(pipe) = self.attach(*conn, nonce).await else {
                    return;
                };
                super::builtin_sessions::serve(chats, run, pipe, self.cancel.clone()).await;
            }
            Target::Ssh { servers, cwd } => {
                let Some(pipe) = self.attach(*conn, nonce).await else {
                    return;
                };
                crate::ssh_servers::serve(crate::ssh_servers::Caller {
                    servers,
                    instance: self.instance,
                    cwd,
                    bridge: Arc::clone(&self.bridge),
                    launcher: Arc::clone(&self.launcher),
                    pipe,
                    cancel: self.cancel.clone(),
                })
                .await;
            }
            Target::Feedback { reports, cwd } => {
                let Some(pipe) = self.attach(*conn, nonce).await else {
                    return;
                };
                crate::feedback::claude::serve(crate::feedback::claude::Caller {
                    reports,
                    instance: self.instance,
                    cwd,
                    launcher: Arc::clone(&self.launcher),
                    pipe,
                    cancel: self.cancel.clone(),
                })
                .await;
            }
            Target::Pages { pages, cwd } => {
                let Some(pipe) = self.attach(*conn, nonce).await else {
                    return;
                };
                crate::share_pages::serve(crate::share_pages::Caller {
                    pages,
                    instance: self.instance,
                    cwd,
                    launcher: Arc::clone(&self.launcher),
                    pipe,
                    cancel: self.cancel.clone(),
                })
                .await;
            }
            Target::Plugin { tools, id, slug } => {
                let Some(pipe) = self.attach(*conn, nonce).await else {
                    return;
                };
                super::builtin_plugin::serve(super::builtin_plugin::Caller {
                    tools,
                    id,
                    slug,
                    instance: self.instance,
                    pipe,
                    cancel: self.cancel.clone(),
                })
                .await;
            }
            Target::Developer { backing, cwd } => {
                let Some(pipe) = self.attach(*conn, nonce).await else {
                    return;
                };
                super::builtin_developer::serve(super::builtin_developer::Caller {
                    backing,
                    instance: self.instance,
                    cwd,
                    pipe,
                    cancel: self.cancel.clone(),
                })
                .await;
            }
            Target::SshForward(forwarded) => {
                let connecting = forwarded.connect();
                let connected = tokio::select! {
                    biased;
                    () = self.cancel.cancelled() => return,
                    result = tokio::time::timeout(CONNECT_LIMIT, connecting) => result,
                };
                let stream = match connected {
                    Ok(Ok(stream)) => stream,
                    Ok(Err(reason)) => return self.refuse(&reason),
                    Err(_) => {
                        return self
                            .refuse("the server did not open the forwarded connection in time");
                    }
                };
                let Some(pipe) = self.attach(*conn, nonce).await else {
                    return;
                };
                let _counted = forwarded.counted();
                let cancel = forwarded.ended().child_token();
                let (reader, writer) = tokio::io::split(stream);
                tokio::select! {
                    () = splice(pipe, reader, writer, &cancel) => {}
                    () = self.cancel.cancelled() => cancel.cancel(),
                }
            }
            Target::Connect { host, port } => {
                let connecting = TcpStream::connect((host.as_str(), port));
                let connected = tokio::select! {
                    biased;
                    () = self.cancel.cancelled() => return,
                    result = tokio::time::timeout(CONNECT_LIMIT, connecting) => result,
                };
                let stream = match connected {
                    Ok(Ok(stream)) => stream,
                    Ok(Err(error)) => {
                        tracing::debug!(instance = %self.instance, server = %shown(server), error = %Chain(&error), "could not reach a forwarded MCP server");
                        return self.refuse("the server is not reachable from the host");
                    }
                    Err(_) => return self.refuse("the server did not answer on the host"),
                };
                let Some(pipe) = self.attach(*conn, nonce).await else {
                    return;
                };
                tracing::debug!(instance = %self.instance, server = %shown(server), "MCP connection forwarded");
                let (reader, writer) = stream.into_split();
                splice(pipe, reader, writer, &self.cancel).await;
            }
        }
    }

    /// Notes which crew conversation connects, to tell whose its host jobs are.
    async fn note_caller(&self, owner: JobOwner) {
        if let Some(caller) = &self.request.caller {
            let jobs = self.host.host_jobs();
            jobs.note_caller(self.instance, caller, owner).await;
        }
    }

    /// `cm-mcp attach` for this connection; the hub hands it the waiting connection.
    async fn attach(&self, conn: u64, nonce: &str) -> Option<GuestPipe> {
        let argv = vec![
            MCP_BRIDGE.to_owned(),
            "attach".to_owned(),
            conn.to_string(),
            nonce.to_owned(),
        ];
        let opened = tokio::select! {
            biased;
            () = self.cancel.cancelled() => return None,
            result = tokio::time::timeout(CONNECT_LIMIT, self.launcher.launch(argv)) => result,
        };
        match opened {
            Ok(Ok(pipe)) => Some(pipe),
            Ok(Err(error)) => {
                // The hub gives up on the connection by itself after a while.
                tracing::warn!(instance = %self.instance, %error, "could not start an MCP attach program");
                None
            }
            Err(_) => {
                tracing::warn!(instance = %self.instance, "starting an MCP attach program took too long");
                None
            }
        }
    }

    /// Refuses a program this computer has no place for. Unlike the account's limits, this is
    /// known only once the connection is prepared, so what it spent of the rate stays spent.
    fn refuse_program(&self, programs: usize) {
        let refusal = Refusal::ComputerFull;
        let taken = self.bridge.limits.taken();
        tracing::info!(
            instance = %self.instance,
            server = %shown(&self.request.server),
            limit = refusal.limit(),
            reason = refusal.reason(),
            open = taken.open,
            callers = taken.callers,
            programs,
            "refused an MCP connection"
        );
        let _ = self
            .outbox
            .try_send(ToHub::reject(self.request.conn, refusal.reason()));
    }

    fn refuse(&self, reason: &str) {
        tracing::info!(instance = %self.instance, server = %shown(&self.request.server), reason, "refused an MCP connection");
        let _ = self
            .outbox
            .try_send(ToHub::reject(self.request.conn, reason));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn logs_leave_a_tasks_token_out() {
        assert_eq!(
            super::shown("builtin:task/j1/0123456789abcdef"),
            "builtin:task/j1/…"
        );
        assert_eq!(
            super::shown("builtin:team/lead/gabc12/l0123"),
            "builtin:team/lead/gabc12/…"
        );
        assert_eq!(
            super::shown("builtin:crew/lead/oabc12/k0123"),
            "builtin:crew/lead/oabc12/…"
        );
        assert_eq!(
            super::shown("builtin:team/lead/gabc12"),
            "builtin:team/lead/gabc12"
        );
        assert_eq!(super::shown("manual:notes"), "manual:notes");
    }
}
