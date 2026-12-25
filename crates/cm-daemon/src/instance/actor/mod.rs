mod boot;
mod moving;
mod runtime;

use std::collections::HashSet;
use std::ops::ControlFlow;
use std::sync::Arc;

use cm_model::{Instance, Preferences, Provider, SessionId};
use cm_proto::{
    ApiError, DiskMissing, ErrorCode, Event, InstanceState, InstanceStatus, Notice, NoticeCode,
    SessionClosed, SessionInfo, SessionKind, SetupState, StatusChanged, provider,
};
use jiff::Timestamp;
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use self::boot::Boot;
use super::activity::{Activity, ActivityGuard};
use super::command::{Command, Reply};
use super::providers::SharedProviders;
use super::registry::{ActorContext, OpenedSession, SessionOpen};
use super::running_stop::RunningStop;
use super::sessions::Sessions;
use crate::engines::standing::SharedSetting;
use crate::runtime::{Account, Machine};

pub(super) struct Actor {
    instance: Instance,
    context: Arc<ActorContext>,
    /// How this account runs; `None` when this daemon cannot run accounts.
    account: Option<Account>,
    status: watch::Sender<InstanceStatus>,
    commands: mpsc::UnboundedReceiver<Command>,
    myself: mpsc::WeakUnboundedSender<Command>,
    preferences: watch::Receiver<Preferences>,
    boot: Option<Boot>,
    generation: u64,
    machine: Option<Machine>,
    sessions: Sessions,
    /// Holds that keep the account from stopping when idle, such as a forwarded port in use.
    holds: HashSet<u64>,
    next_hold: u64,
    idle_deadline: Option<Instant>,
    /// Why the account has no usable proxy, as the runtime reported: nothing leaves its
    /// network until it has one again.
    lost_proxy: Option<ApiError>,
    running_stop: RunningStop,
    engine_setting: SharedSetting,
    providers: SharedProviders,
}

/// What an actor starts with.
pub(super) struct ActorParts {
    pub(super) instance: Instance,
    pub(super) context: Arc<ActorContext>,
    pub(super) account: Option<Account>,
    pub(super) status: watch::Sender<InstanceStatus>,
    pub(super) commands: mpsc::UnboundedReceiver<Command>,
    pub(super) myself: mpsc::WeakUnboundedSender<Command>,
    /// Shared with the handles, which force the stop this actor is running.
    pub(super) running_stop: RunningStop,
    /// Shared with the handles, which say it.
    pub(super) engine_setting: SharedSetting,
    /// The same.
    pub(super) providers: SharedProviders,
}

impl Actor {
    pub(super) fn new(parts: ActorParts) -> Self {
        let preferences = parts.context.preferences.clone();
        if let Some(account) = &parts.account {
            account.set_idle_minutes(preferences.borrow().idle_stop_minutes);
        }
        Self {
            instance: parts.instance,
            context: parts.context,
            account: parts.account,
            status: parts.status,
            commands: parts.commands,
            myself: parts.myself,
            preferences,
            boot: None,
            generation: 0,
            machine: None,
            sessions: Sessions::default(),
            holds: HashSet::new(),
            next_hold: 0,
            idle_deadline: None,
            lost_proxy: None,
            running_stop: parts.running_stop,
            engine_setting: parts.engine_setting,
            providers: parts.providers,
        }
    }

    pub(super) async fn run(mut self) {
        let mut preferences_open = true;
        loop {
            let deadline = self.idle_deadline;
            tokio::select! {
                command = self.commands.recv() => {
                    let Some(command) = command else { break };
                    if self.handle(command).await.is_break() {
                        break;
                    }
                }
                () = sleep_until(deadline) => self.idle_expired().await,
                changed = self.preferences.changed(), if preferences_open => match changed {
                    Ok(()) => self.preferences_changed(),
                    Err(_) => preferences_open = false,
                },
            }
        }
        tracing::debug!(instance = %self.instance.id, "account actor finished");
    }

    async fn handle(&mut self, command: Command) -> ControlFlow<()> {
        match command {
            Command::Start { wait, reply } => self.start(wait, reply),
            Command::Stop {
                force,
                reason,
                reply,
            } => {
                let force_token = CancellationToken::new();
                if force {
                    force_token.cancel();
                }
                self.stop(&force_token, reason).await;
                let _ = reply.send(self.snapshot());
            }
            Command::StopIfUnchanged {
                sessions,
                reason,
                checked,
                reply,
            } => {
                // In the same step as the stop: a session opened since the count was taken
                // is either counted here or refused once the account is stopping.
                let open = self.status.borrow().sessions;
                if open != sessions {
                    let _ = checked.send(Err(open));
                    return ControlFlow::Continue(());
                }
                let _ = checked.send(Ok(()));
                self.stop(&CancellationToken::new(), reason).await;
                let _ = reply.send(self.snapshot());
            }
            Command::BeginDelete { reply } => {
                let context = Arc::clone(&self.context);
                let result = if matches!(self.state(), InstanceState::Deleting) {
                    Err(deleting())
                } else if matches!(self.state(), InstanceState::Moving { .. }) {
                    Err(self.is_moving())
                } else if let Ok(_unpaused) = context.lifecycle.try_read() {
                    self.stop(&CancellationToken::new(), NoticeCode::InstanceStopping)
                        .await;
                    self.set_state(InstanceState::Deleting);
                    Ok(())
                } else {
                    Err(restoring())
                };
                let _ = reply.send(result);
            }
            Command::FinishDelete { deleted } => {
                if deleted {
                    return ControlFlow::Break(());
                }
                self.set_state(InstanceState::Stopped);
            }
            Command::BeginMove { moving, reply } => {
                let _ = reply.send(self.begin_move(moving));
            }
            Command::MoveOn(moving) => self.move_on(moving),
            Command::TryDisk { reply } => self.try_disk(reply),
            Command::FinishMove { error, reply } => {
                self.finish_move(error);
                let _ = reply.send(());
            }
            Command::OpenSession { open, reply } => {
                let _ = reply.send(self.open_session(*open));
            }
            Command::Sessions { reply } => {
                let _ = reply.send(self.sessions.infos());
            }
            Command::ConfigChanged {
                instance,
                needs_restart,
            } => {
                let instance = *instance;
                let mut needs_restart = needs_restart;
                if let Some(account) = &self.account {
                    account.config_changed(&instance).await;
                    // After the change is in: a boot that takes it later needs no restart.
                    needs_restart &= account.needs_restart();
                }
                self.engine_setting.set(instance.engine);
                self.providers.follow(&instance);
                let is_claude_news = self.instance.has_claude != instance.has_claude;
                let is_codex_news = self.instance.has_codex != instance.has_codex;
                self.instance = instance;
                if let Some(account) = &self.account {
                    // It goes by what the account had when this daemon met it.
                    if is_claude_news && self.instance.has_claude {
                        account.want_claude();
                    }
                    if is_codex_news && self.instance.has_codex {
                        account.want_codex();
                    }
                }
                let must_restart = needs_restart && self.state().is_active();
                if must_restart || is_claude_news || is_codex_news {
                    let codex = self.instance.has_codex.then(crate::codex::unseen);
                    self.status.send_modify(|status| {
                        status.pending_restart |= must_restart;
                        if is_claude_news {
                            forget_claude(status);
                        }
                        if is_codex_news {
                            status.codex = codex;
                        }
                    });
                    self.publish_status();
                }
            }
            Command::Shutdown { force, reply } => {
                self.abandon_trial(&force).await;
                self.stop(&force, NoticeCode::DaemonStopping).await;
                let _ = reply.send(());
                return ControlFlow::Break(());
            }
            Command::BootProgress {
                generation,
                phase,
                percent,
            } => self.boot_progress(generation, phase, percent),
            Command::BootFinished { generation, result } => {
                self.boot_finished(generation, result).await;
            }
            Command::Hold { reply } => {
                if let Some(guard) = self.hold() {
                    let _ = reply.send(guard);
                }
            }
            Command::ActivityEnded(Activity::Session(id)) => self.session_ended(id),
            Command::ActivityEnded(Activity::Hold(id)) => {
                if self.holds.remove(&id) {
                    self.reschedule_idle();
                }
            }
            Command::Runtime(update) => self.runtime_update(update),
            Command::SetMonitored {
                is_monitored,
                is_desktop_monitored,
            } => {
                let shown = {
                    let status = self.status.borrow();
                    (status.monitored, status.desktop_monitored)
                };
                if shown != (is_monitored, is_desktop_monitored) {
                    self.status.send_modify(|status| {
                        status.monitored = is_monitored;
                        status.desktop_monitored = is_desktop_monitored;
                    });
                    self.publish_status();
                }
            }
            Command::SetRenewal(renewal) => {
                let renewal = renewal.map(|renewal| *renewal);
                if self.status.borrow().renewal != renewal {
                    self.status.send_modify(|status| status.renewal = renewal);
                    self.publish_status();
                }
            }
            Command::SetCopy {
                is_restricted,
                is_blocked,
            } => {
                let current = self.status.borrow();
                let is_changed =
                    current.copy_restricted != is_restricted || current.copy_blocked != is_blocked;
                drop(current);
                if is_changed {
                    self.status.send_modify(|status| {
                        status.copy_restricted = is_restricted;
                        status.copy_blocked = is_blocked;
                    });
                    self.publish_status();
                }
            }
            Command::SetDiskMissing(missing) => {
                self.set_disk_missing(missing.map(|missing| *missing));
            }
            Command::SetReceiverPlugins(plugins) => {
                // Late news about a Linux that has stopped since is not shown.
                let is_shown = plugins.is_empty() || self.state() == InstanceState::Running;
                if is_shown && self.status.borrow().receiver_plugins != plugins {
                    self.status
                        .send_modify(|status| status.receiver_plugins = plugins);
                    self.publish_status();
                }
            }
            Command::SetOldDisk(old) => {
                let old = old.map(|old| *old);
                if self.status.borrow().old_disk != old {
                    self.status.send_modify(|status| status.old_disk = old);
                    self.publish_status();
                }
            }
            Command::SetCodex(codex) => {
                let codex = Some(*codex);
                if self.instance.has_codex && self.status.borrow().codex != codex {
                    self.status.send_modify(|status| status.codex = codex);
                    self.publish_status();
                }
            }
        }
        ControlFlow::Continue(())
    }

    /// Once the disk is back, a start that failed because it was away has nothing left to say.
    fn set_disk_missing(&mut self, missing: Option<DiskMissing>) {
        let is_over = missing.is_none()
            && matches!(
                self.state(),
                InstanceState::Failed { error } if error.code == ErrorCode::DiskMissing
            );
        if self.status.borrow().disk_missing == missing && !is_over {
            return;
        }
        self.status.send_modify(|status| {
            status.disk_missing = missing;
            if is_over {
                status.last_error = None;
            }
        });
        if is_over {
            self.set_state(InstanceState::Stopped);
        } else {
            self.publish_status();
        }
    }

    /// A new hold, which also keeps a Linux VM from stopping on its own when idle.
    fn hold(&mut self) -> Option<ActivityGuard> {
        let commands = self.myself.upgrade()?;
        let id = self.next_hold;
        self.next_hold += 1;
        self.holds.insert(id);
        self.idle_deadline = None;
        let runtime = self.account.as_ref().and_then(Account::hold);
        Some(ActivityGuard::new(Activity::Hold(id), commands).with_runtime(runtime))
    }

    fn start(&mut self, wait: bool, reply: Reply<InstanceStatus>) {
        let result = match self.state() {
            InstanceState::Stopped | InstanceState::Failed { .. } => {
                let Some(account) = self.account.clone() else {
                    let _ = reply.send(Err(self.context.unavailable()));
                    return;
                };
                if let Err(refused) = self.context.auth.permit(&self.instance) {
                    let _ = reply.send(Err(refused));
                    return;
                }
                // A restore rewrites accounts while holding the gate; none may start then.
                let context = Arc::clone(&self.context);
                let Ok(_unpaused) = context.lifecycle.try_read() else {
                    let _ = reply.send(Err(restoring()));
                    return;
                };
                self.begin_boot(account, None);
                Ok(())
            }
            InstanceState::Starting { .. } | InstanceState::Running => Ok(()),
            InstanceState::Stopping => {
                Err(ApiError::new(ErrorCode::Busy, "the account is stopping"))
            }
            InstanceState::Moving { .. } => Err(self.is_moving()),
            InstanceState::Deleting => Err(deleting()),
        };
        match (result, &mut self.boot) {
            (Ok(()), Some(boot)) if wait => boot.waiters.push(reply),
            (Ok(()), _) => {
                let _ = reply.send(Ok(self.snapshot()));
            }
            (Err(error), _) => {
                let _ = reply.send(Err(error));
            }
        }
    }

    /// Stops the account. Gracefully until `force` is cancelled; sessions are told why.
    async fn stop(&mut self, force: &CancellationToken, reason: NoticeCode) {
        match self.state() {
            InstanceState::Stopped | InstanceState::Moving { .. } | InstanceState::Deleting => {
                return;
            }
            InstanceState::Failed { .. } => {
                self.set_state(InstanceState::Stopped);
                return;
            }
            InstanceState::Starting { .. } | InstanceState::Running | InstanceState::Stopping => {}
        }
        if let Some(boot) = self.boot.take() {
            boot.cancel.cancel();
            for waiter in boot.waiters {
                let _ = waiter.send(Err(ApiError::new(
                    ErrorCode::Cancelled,
                    "the account was stopped while starting",
                )));
            }
        }
        self.set_state(InstanceState::Stopping);
        self.end_sessions(reason);
        self.stop_linux(force).await;
        self.settle_stopped();
    }

    /// Stops Linux and waits until it is down, gracefully until `force` is cancelled.
    async fn stop_linux(&mut self, force: &CancellationToken) {
        let (account, machine) = (self.account.clone(), self.machine.take());
        if let Some(account) = account {
            // This account's own deadline: running out forces this account alone, never the
            // others `force` also reaches. A forced stop from a handle cuts it short at once.
            let deadline = force.child_token();
            let _running = self.running_stop.begin(deadline.clone());
            // The time Claude Desktop gets to end comes on top of Linux's own.
            let timeout = self.context.stop_timeout + account.extra_stop_time();
            let timer = {
                let deadline = deadline.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(timeout).await;
                    deadline.cancel();
                })
            };
            account.stop(machine, &deadline).await;
            timer.abort();
        }
    }

    /// Forgets everything that only exists while Linux runs, and shows the account stopped.
    fn settle_stopped(&mut self) {
        self.machine = None;
        self.idle_deadline = None;
        self.status.send_modify(|status| {
            status.pending_restart = false;
            status.sessions = 0;
            status.setup = None;
            status.claude_code = None;
            status.proxy_health = None;
            status.receiver_plugins.clear();
        });
        self.set_state(InstanceState::Stopped);
    }

    fn end_sessions(&mut self, reason: NoticeCode) {
        for id in self.sessions.end_all(reason) {
            self.context
                .events
                .publish(Event::SessionClosed(SessionClosed {
                    instance: self.instance.id,
                    session: id,
                }));
        }
    }

    fn open_session(&mut self, open: SessionOpen) -> Result<OpenedSession, ApiError> {
        if open.kind == SessionKind::Claude {
            provider::require(&self.instance, Provider::Claude)?;
        }
        let (Some(account), Some(machine), InstanceState::Running) =
            (self.account.clone(), self.machine.as_ref(), self.state())
        else {
            return Err(
                ApiError::new(ErrorCode::InstanceNotRunning, "the account is not running")
                    .with_param("account", self.instance.command()),
            );
        };
        let commands = self
            .myself
            .upgrade()
            .ok_or_else(|| ApiError::internal("the account actor is shutting down"))?;
        let io = account.open_session(machine, &self.instance, open.id, &open.request)?;
        let info = SessionInfo {
            id: open.id,
            instance: self.instance.id,
            kind: open.kind,
            provider: open
                .request
                .program
                .provider()
                .filter(|_| open.kind == SessionKind::Shell),
            client: open.client,
            cwd: open.request.cwd.clone(),
            origin: open.origin,
            started_at: Timestamp::now(),
        };
        let ending = self.sessions.add(info.clone(), io.terminate.clone());
        self.idle_deadline = None;
        self.sync_session_count();
        self.context
            .events
            .publish(Event::SessionOpened(info.clone()));
        Ok(OpenedSession {
            activity: ActivityGuard::new(Activity::Session(info.id), commands),
            terminate_on_drop: io.terminate.clone().drop_guard(),
            ending,
            info,
            io,
        })
    }

    fn session_ended(&mut self, id: SessionId) {
        if !self.sessions.remove(id) {
            return;
        }
        self.sync_session_count();
        self.context
            .events
            .publish(Event::SessionClosed(SessionClosed {
                instance: self.instance.id,
                session: id,
            }));
        self.reschedule_idle();
    }

    fn sync_session_count(&mut self) {
        let count = self.sessions.count();
        self.status.send_modify(|status| status.sessions = count);
        self.publish_status();
    }

    fn preferences_changed(&mut self) {
        let minutes = self.preferences.borrow().idle_stop_minutes;
        if let Some(account) = &self.account {
            account.set_idle_minutes(minutes);
        }
        self.reschedule_idle();
    }

    /// Starts the idle countdown when a running account has nothing keeping it busy, unless
    /// the runtime stops idle accounts itself.
    fn reschedule_idle(&mut self) {
        let is_own_job = self
            .account
            .as_ref()
            .is_some_and(|account| !account.stops_when_idle());
        let minutes = self.preferences.borrow().idle_stop_minutes;
        let is_idle = self.state() == InstanceState::Running
            && self.sessions.is_empty()
            && self.holds.is_empty()
            && !self.is_setting_up();
        self.idle_deadline = (is_own_job && is_idle && minutes > 0)
            .then(|| Instant::now() + self.context.idle_unit * minutes);
    }

    /// Claude Code's first-time setup keeps an account busy, as it does a Linux VM.
    fn is_setting_up(&self) -> bool {
        matches!(
            self.status.borrow().setup,
            Some(SetupState::Pending | SetupState::Running { .. })
        )
    }

    async fn idle_expired(&mut self) {
        self.idle_deadline = None;
        if self.state() != InstanceState::Running
            || !self.sessions.is_empty()
            || !self.holds.is_empty()
            || self.is_setting_up()
        {
            return;
        }
        tracing::info!(instance = %self.instance.id, "stopping an idle account");
        self.stop(&CancellationToken::new(), NoticeCode::IdleStopped)
            .await;
        self.context.events.publish(Event::Notice(Notice::new(
            NoticeCode::IdleStopped,
            Some(self.instance.id),
        )));
    }

    fn state(&self) -> InstanceState {
        self.status.borrow().state.clone()
    }

    fn snapshot(&self) -> InstanceStatus {
        self.status.borrow().clone()
    }

    fn set_state(&mut self, state: InstanceState) {
        // What waited for Google Chrome, such as a sign-in Claude Code was listening for, is
        // of no use once Linux goes.
        if !matches!(
            state,
            InstanceState::Starting { .. } | InstanceState::Running
        ) {
            self.context.desktop.forget(self.instance.id);
        }
        self.status.send_modify(|status| {
            status.state = state;
            status.since = Timestamp::now();
        });
        self.publish_status();
    }

    fn publish_status(&self) {
        self.context
            .events
            .publish(Event::InstanceStatus(Box::new(StatusChanged {
                instance: self.instance.id,
                status: self.snapshot(),
            })));
    }
}

/// All the status says about the account's Claude, unknown again.
fn forget_claude(status: &mut InstanceStatus) {
    status.signed_in_as = None;
    status.signed_in_from_desktop = false;
    status.sign_in_ended = false;
    status.engines = None;
    status.claude_code = None;
}

fn deleting() -> ApiError {
    ApiError::new(ErrorCode::Busy, "the account is being deleted")
}

fn restoring() -> ApiError {
    ApiError::new(ErrorCode::Busy, "a backup is being restored")
}

async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}
