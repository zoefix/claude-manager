use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cm_model::{Instance, InstanceId, Preferences, Provider, SessionId};
use cm_proto::{
    ApiError, ClientKind, Event, InstanceState, InstanceStatus, InstanceView, NoticeCode,
    SessionInfo, SessionKind, StatusChanged,
};
use jiff::Timestamp;
use tokio::sync::{RwLock, RwLockWriteGuard, mpsc, oneshot, watch};
use tokio_util::sync::{CancellationToken, DropGuard};

use super::activity::ActivityGuard;
use super::actor::{Actor, ActorParts};
use super::command::{Command, Moving, Reply};
use super::providers::SharedProviders;
use super::running_stop::RunningStop;
use crate::events::EventBus;
use crate::runtime::{Account, NoRuntime, ReportFn, Runtime, SessionIo, SessionRequest};

/// How long a change waits at most for its account to take it in.
const CATCH_UP: Duration = Duration::from_secs(1);

/// What every account actor shares.
pub(crate) struct ActorContext {
    pub(crate) events: EventBus,
    /// Whether an account may start: the Claude Manager sign-in.
    pub(crate) auth: Arc<crate::auth::Auth>,
    pub(crate) runtime: Result<Arc<Runtime>, NoRuntime>,
    pub(crate) preferences: watch::Receiver<Preferences>,
    /// What one minute of the idle-stop preference lasts.
    pub(crate) idle_unit: Duration,
    /// How long a graceful stop may take before it is forced.
    pub(crate) stop_timeout: Duration,
    /// Starting or deleting an account reads this; a restore holds it for writing while it
    /// rewrites accounts, and those requests are refused meanwhile.
    pub(crate) lifecycle: RwLock<()>,
    /// What waits for each account's Google Chrome, dropped when its Linux stops.
    pub(crate) desktop: crate::streams::desktop::DesktopSessions,
    /// Settles the time zone of an account before it starts.
    pub(crate) regions: Arc<crate::region::Regions>,
}

impl ActorContext {
    /// Why an account cannot start: there is no runtime.
    pub(crate) fn unavailable(&self) -> ApiError {
        self.runtime
            .as_ref()
            .err()
            .unwrap_or(&NoRuntime::Failed)
            .error()
    }
}

/// What an earlier daemon last saw of an account, shown until its Linux says it anew.
#[derive(Default)]
pub(crate) struct LastSeen {
    pub(crate) engines: Option<cm_proto::ClaudeEngines>,
    /// Shown only where the account still has Codex.
    pub(crate) codex: Option<cm_proto::CodexStatus>,
}

/// A request to open a session in a running account.
pub(crate) struct SessionOpen {
    pub(crate) id: SessionId,
    pub(crate) request: SessionRequest,
    pub(crate) kind: SessionKind,
    pub(crate) client: ClientKind,
    pub(crate) origin: String,
}

/// A session that just opened. Dropping it ends the program and releases the activity.
pub(crate) struct OpenedSession {
    pub(crate) info: SessionInfo,
    pub(crate) io: SessionIo,
    /// Fires when the account stops, saying why.
    pub(crate) ending: oneshot::Receiver<NoticeCode>,
    pub(crate) activity: ActivityGuard,
    pub(crate) terminate_on_drop: DropGuard,
}

#[cfg(test)]
impl OpenedSession {
    /// One whose account said `why` it stops and whose program then ended, both before anyone
    /// looked.
    pub(crate) fn ended_with_its_account(instance: InstanceId, why: NoticeCode) -> Self {
        let (input, _) = mpsc::channel(1);
        let (printed, output) = mpsc::channel(1);
        let exit = crate::runtime::SessionOutput::Exit(cm_proto::ExitStatus::Code(0));
        assert!(printed.try_send(exit).is_ok());
        let (told, ending) = oneshot::channel();
        assert!(told.send(why).is_ok());
        let terminate = CancellationToken::new();
        let id = SessionId::generate();
        Self {
            info: SessionInfo {
                id,
                instance,
                kind: SessionKind::Claude,
                provider: None,
                client: ClientKind::Gui,
                cwd: "/Users/someone/app".into(),
                origin: "app".into(),
                started_at: Timestamp::now(),
            },
            io: SessionIo {
                input,
                output,
                terminate: terminate.clone(),
                ready: None,
            },
            ending,
            activity: ActivityGuard::new(
                super::activity::Activity::Session(id),
                mpsc::unbounded_channel().0,
            ),
            terminate_on_drop: terminate.drop_guard(),
        }
    }
}

/// Talks to one account's actor.
#[derive(Clone)]
pub(crate) struct InstanceHandle {
    commands: mpsc::UnboundedSender<Command>,
    status: watch::Receiver<InstanceStatus>,
    account: Option<Account>,
    running_stop: RunningStop,
    engine_setting: crate::engines::standing::SharedSetting,
    providers: SharedProviders,
}

impl InstanceHandle {
    /// Whether the account has `provider` now.
    pub(crate) fn has(&self, provider: Provider) -> bool {
        self.providers.has(provider)
    }

    /// Returns once a change of that ([`Self::config_changed`]) reached the account, or the account
    /// is gone.
    pub(crate) async fn until_has(&self, provider: Provider, has: bool) {
        tokio::select! {
            () = self.providers.until(provider, has) => {}
            () = self.commands.closed() => {}
        }
    }

    /// Which engine the account's conversations take when they choose none.
    pub(crate) fn engine_setting(&self) -> cm_model::ClaudeEngineSetting {
        self.engine_setting.get()
    }

    pub(crate) fn status(&self) -> InstanceStatus {
        self.status.borrow().clone()
    }

    /// How the account runs, for changes that apply while it runs.
    pub(crate) fn account(&self) -> Option<&Account> {
        self.account.as_ref()
    }

    /// Reads the status in place, without copying it.
    pub(crate) fn with_status<T>(&self, read: impl FnOnce(&InstanceStatus) -> T) -> T {
        read(&self.status.borrow())
    }

    pub(crate) fn watch_status(&self) -> watch::Receiver<InstanceStatus> {
        self.status.clone()
    }

    /// With `wait`, answers once the account is running or has failed to start. Never wait
    /// while holding the account's update lock: a start may take it.
    pub(crate) async fn start(&self, wait: bool) -> Result<InstanceStatus, ApiError> {
        self.begin_start(wait)?.await
    }

    /// Asks for the start at once; what comes back only waits for the answer of
    /// [`Self::start`].
    pub(crate) fn begin_start(
        &self,
        wait: bool,
    ) -> Result<impl Future<Output = Result<InstanceStatus, ApiError>> + use<>, ApiError> {
        let (reply, answer) = oneshot::channel();
        self.send(Command::Start { wait, reply })?;
        Ok(async move { answer.await.unwrap_or(Err(gone())) })
    }

    pub(crate) async fn stop(&self, force: bool) -> Result<InstanceStatus, ApiError> {
        self.stop_because(force, NoticeCode::InstanceStopping).await
    }

    /// Cuts short the graceful part of a stop the account's actor is busy with, which would
    /// otherwise run its course before a forced stop is even looked at.
    pub(crate) fn force_running_stop(&self) {
        self.running_stop.force();
    }

    /// Stops the account, telling its sessions `reason`.
    pub(crate) async fn stop_because(
        &self,
        force: bool,
        reason: NoticeCode,
    ) -> Result<InstanceStatus, ApiError> {
        if force {
            self.force_running_stop();
        }
        let (reply, answer) = oneshot::channel();
        self.send(Command::Stop {
            force,
            reason,
            reply,
        })?;
        answer.await.or(Err(gone()))
    }

    /// Stops the account only while `sessions` sessions are open in it: the check and the stop
    /// are one step of the account's actor. `Ok(Err(open))` when it holds another number and
    /// nothing stopped; otherwise the stop goes on and the receiver hears once it is done.
    pub(crate) async fn stop_if_sessions(
        &self,
        sessions: u32,
        reason: NoticeCode,
    ) -> Result<Result<oneshot::Receiver<InstanceStatus>, u32>, ApiError> {
        let (checked, check) = oneshot::channel();
        let (reply, done) = oneshot::channel();
        self.send(Command::StopIfUnchanged {
            sessions,
            reason,
            checked,
            reply,
        })?;
        match check.await {
            Ok(Ok(())) => Ok(Ok(done)),
            Ok(Err(open)) => Ok(Err(open)),
            Err(_) => Err(gone()),
        }
    }

    /// Stops the account and marks it as being deleted.
    pub(crate) async fn begin_delete(&self) -> Result<(), ApiError> {
        self.ask(|reply| Command::BeginDelete { reply }).await
    }

    /// Ends the actor if the account was deleted, or makes it usable again if not.
    pub(crate) fn finish_delete(&self, deleted: bool) {
        let _ = self.send(Command::FinishDelete { deleted });
    }

    /// Marks a stopped account as being moved ([`crate::disk_move`]): nothing else starts,
    /// moves or deletes it until [`Self::finish_move`].
    pub(crate) async fn begin_move(&self, moving: Moving) -> Result<(), ApiError> {
        self.ask(|reply| Command::BeginMove { moving, reply }).await
    }

    pub(crate) fn move_on(&self, moving: Moving) {
        let _ = self.send(Command::MoveOn(moving));
    }

    /// Starts Linux once and stops it again while the account shows that it moves. Never wait
    /// while holding the account's update lock: a start may take it.
    pub(crate) async fn try_disk(&self) -> Result<(), ApiError> {
        self.ask(|reply| Command::TryDisk { reply }).await
    }

    /// Makes the account usable again and waits until it shows; `error` is why it does not
    /// start since.
    pub(crate) async fn finish_move(&self, error: Option<ApiError>) {
        let (reply, done) = oneshot::channel();
        if self.send(Command::FinishMove { error, reply }).is_ok() {
            let _ = done.await;
        }
    }

    pub(crate) async fn open_session(&self, open: SessionOpen) -> Result<OpenedSession, ApiError> {
        self.ask(|reply| Command::OpenSession {
            open: Box::new(open),
            reply,
        })
        .await
    }

    /// Keeps the account from stopping when idle until the guard drops.
    pub(crate) async fn hold(&self) -> Result<ActivityGuard, ApiError> {
        let (reply, answer) = oneshot::channel();
        self.send(Command::Hold { reply })?;
        answer.await.or(Err(gone()))
    }

    pub(crate) async fn sessions(&self) -> Result<Vec<SessionInfo>, ApiError> {
        let (reply, answer) = oneshot::channel();
        self.send(Command::Sessions { reply })?;
        answer.await.or(Err(gone()))
    }

    /// Shows clients whether the account's seat is reported to its provider, or only a seat's
    /// conversations in Claude Desktop.
    pub(crate) fn set_monitored(&self, is_monitored: bool, is_desktop_monitored: bool) {
        let _ = self.send(Command::SetMonitored {
            is_monitored,
            is_desktop_monitored,
        });
    }

    /// Shows clients that the seat's mailbox is due for renewal, or no longer.
    pub(crate) fn set_renewal(&self, renewal: Option<cm_proto::MailboxRenewal>) {
        let _ = self.send(Command::SetRenewal(renewal.map(Box::new)));
    }

    /// Shows clients whether the account may not be copied and whether it is a blocked copy
    /// (`crate::seat_copies`).
    pub(crate) fn set_copy(&self, is_restricted: bool, is_blocked: bool) {
        let _ = self.send(Command::SetCopy {
            is_restricted,
            is_blocked,
        });
    }

    /// Shows clients why the account's Linux disk can't be reached, or that it is back
    /// (`crate::disk_locations`).
    pub(crate) fn set_disk_missing(&self, missing: Option<cm_proto::DiskMissing>) {
        let _ = self.send(Command::SetDiskMissing(missing.map(Box::new)));
    }

    /// Shows clients the receiver plugins in the account's Linux; only while it runs.
    pub(crate) fn set_receiver_plugins(&self, plugins: Vec<cm_proto::ReceiverPluginStatus>) {
        let _ = self.send(Command::SetReceiverPlugins(plugins));
    }

    /// Shows clients what the last move of the account's disk left where the disk was.
    pub(crate) fn set_old_disk(&self, old: Option<cm_proto::OldDisk>) {
        let _ = self.send(Command::SetOldDisk(old.map(Box::new)));
    }

    /// Shows clients how the account's Codex is, while it has one.
    pub(crate) fn set_codex(&self, codex: cm_proto::CodexStatus) {
        let _ = self.send(Command::SetCodex(Box::new(codex)));
    }

    pub(crate) fn config_changed(&self, instance: Instance, needs_restart: bool) {
        let _ = self.send(Command::ConfigChanged {
            instance: Box::new(instance),
            needs_restart,
        });
    }

    /// Waits until the account's status shows what it was told before, such as a change of its
    /// settings; for [`CATCH_UP`] at most, and not at all while the account stops.
    pub(crate) async fn caught_up(&self) {
        if self.with_status(|status| status.state == InstanceState::Stopping) {
            return;
        }
        // Commands are carried out in turn: the answer to any of them says so.
        let _ = tokio::time::timeout(CATCH_UP, self.sessions()).await;
    }

    async fn shutdown(&self, force: CancellationToken) {
        let (reply, answer) = oneshot::channel();
        if self.send(Command::Shutdown { force, reply }).is_ok() {
            let _ = answer.await;
        }
    }

    async fn ask<T>(&self, command: impl FnOnce(Reply<T>) -> Command) -> Result<T, ApiError> {
        let (reply, answer) = oneshot::channel();
        self.send(command(reply))?;
        answer.await.unwrap_or(Err(gone()))
    }

    fn send(&self, command: Command) -> Result<(), ApiError> {
        if self.commands.send(command).is_err() {
            return Err(gone());
        }
        Ok(())
    }
}

fn gone() -> ApiError {
    ApiError::new(
        cm_proto::ErrorCode::NotFound,
        "the account no longer exists",
    )
}

/// The actors of all accounts.
pub(crate) struct InstanceRegistry {
    context: Arc<ActorContext>,
    handles: Mutex<BTreeMap<InstanceId, InstanceHandle>>,
}

impl InstanceRegistry {
    pub(crate) fn new(context: ActorContext) -> Self {
        Self {
            context: Arc::new(context),
            handles: Mutex::new(BTreeMap::new()),
        }
    }

    /// Starts the actor for an account, initially stopped.
    pub(crate) fn spawn(&self, instance: Instance) -> InstanceHandle {
        self.spawn_seen(instance, LastSeen::default())
    }

    /// [`Self::spawn`] with the account as an earlier daemon last saw it.
    pub(crate) fn spawn_seen(&self, instance: Instance, seen: LastSeen) -> InstanceHandle {
        let LastSeen { engines, codex } = seen;
        let id = instance.id;
        let (commands, receiver) = mpsc::unbounded_channel();
        if let Some(engines) = &engines {
            self.context
                .auth
                .copies()
                .observe_second(id, engines.second_email.as_deref());
        }
        let mut stopped = InstanceStatus::stopped(Timestamp::now());
        stopped.engines = engines.filter(|_| instance.has_claude).map(Box::new);
        stopped.codex = instance
            .has_codex
            .then(|| codex.unwrap_or_else(crate::codex::unseen));
        let (status, status_receiver) = watch::channel(stopped);
        let myself = commands.downgrade();
        let report: ReportFn = {
            let actor = myself.clone();
            Box::new(move |update| {
                if let Some(actor) = actor.upgrade() {
                    let _ = actor.send(Command::Runtime(update));
                }
            })
        };
        let account = self
            .context
            .runtime
            .as_ref()
            .ok()
            .map(|runtime| runtime.account(&instance, report));
        let running_stop = RunningStop::default();
        let engine_setting = crate::engines::standing::SharedSetting::default();
        engine_setting.set(instance.engine);
        let providers = SharedProviders::of(&instance);
        let actor = Actor::new(ActorParts {
            instance,
            context: Arc::clone(&self.context),
            account: account.clone(),
            status,
            commands: receiver,
            myself,
            running_stop: running_stop.clone(),
            engine_setting: engine_setting.clone(),
            providers: providers.clone(),
        });
        tokio::spawn(actor.run());
        let handle = InstanceHandle {
            commands,
            status: status_receiver,
            account,
            running_stop,
            engine_setting,
            providers,
        };
        self.handles().insert(id, handle.clone());
        handle
    }

    /// What one minute of the idle-stop preference lasts.
    pub(crate) fn idle_unit(&self) -> Duration {
        self.context.idle_unit
    }

    pub(crate) fn get(&self, id: InstanceId) -> Option<InstanceHandle> {
        self.handles().get(&id).cloned()
    }

    pub(crate) fn remove(&self, id: InstanceId) {
        self.handles().remove(&id);
    }

    pub(crate) fn all(&self) -> Vec<InstanceHandle> {
        self.handles().values().cloned().collect()
    }

    pub(crate) fn all_with_ids(&self) -> Vec<(InstanceId, InstanceHandle)> {
        self.handles()
            .iter()
            .map(|(id, handle)| (*id, handle.clone()))
            .collect()
    }

    /// Keeps every account from starting or being deleted until the guard is dropped. Waits
    /// for a start or delete that is under way to get past its first step.
    pub(crate) async fn pause_lifecycle(&self) -> RwLockWriteGuard<'_, ()> {
        self.context.lifecycle.write().await
    }

    /// Waits until nothing holds [`Self::pause_lifecycle`].
    pub(crate) async fn until_unpaused(&self) {
        drop(self.context.lifecycle.read().await);
    }

    pub(crate) fn status(&self, id: InstanceId) -> InstanceStatus {
        self.get(id).map_or_else(
            || InstanceStatus::stopped(Timestamp::now()),
            |handle| handle.status(),
        )
    }

    /// Tells clients about a changed account. Its status may have changed since `view` was read
    /// and that news be out already: the newest is then said once more, as the last word.
    pub(crate) fn tell_changed(&self, view: &InstanceView) {
        let id = view.instance.id;
        let events = &self.context.events;
        events.publish(Event::InstanceChanged(Box::new(view.clone())));
        let Some(handle) = self.get(id) else { return };
        let mut said = view.status.clone();
        while let Some(status) = handle.with_status(|now| (*now != said).then(|| now.clone())) {
            said = status.clone();
            let changed = StatusChanged {
                instance: id,
                status,
            };
            events.publish(Event::InstanceStatus(Box::new(changed)));
        }
    }

    /// Stops every account in parallel: gracefully at first, forcibly after `grace` and the
    /// time Claude Desktop gets to end where it is open.
    pub(crate) async fn shutdown_all(&self, grace: Duration) {
        let force = CancellationToken::new();
        let handles = self.all();
        let grace = grace
            + handles
                .iter()
                .filter_map(InstanceHandle::account)
                .map(Account::extra_stop_time)
                .max()
                .unwrap_or_default();
        let stops =
            futures::future::join_all(handles.iter().map(|handle| handle.shutdown(force.clone())));
        let timer = {
            let force = force.clone();
            tokio::spawn(async move {
                tokio::time::sleep(grace).await;
                tracing::warn!("accounts did not stop in time; forcing them");
                force.cancel();
            })
        };
        stops.await;
        timer.abort();
        self.handles().clear();
    }

    fn handles(&self) -> std::sync::MutexGuard<'_, BTreeMap<InstanceId, InstanceHandle>> {
        // The map is consistent even if a holder panicked.
        self.handles.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
#[cfg(all(feature = "fake", unix))]
#[path = "change_tests.rs"]
mod change_tests;

#[cfg(test)]
#[cfg(all(feature = "fake", unix))]
#[path = "stop_tests.rs"]
mod stop_tests;

#[cfg(test)]
#[cfg(all(feature = "fake", unix))]
pub(crate) mod tests {
    use cm_model::{Color, Environment, InstanceName, Locale, ProxyId, Resources, Slot, Timezone};
    use cm_proto::{CodexSetup, CodexStatus, ErrorCode, InstanceState};

    use super::*;
    use crate::children::ChildRegistry;
    use crate::options::Timing;

    pub(crate) fn instance() -> Instance {
        Instance {
            id: InstanceId::generate(),
            slot: Slot::FIRST,
            name: InstanceName::parse("Work").unwrap(),
            color: Color::Blue,
            proxy_id: Some(ProxyId::generate()),
            environment: Environment {
                timezone: Timezone::utc(),
                locale: Locale::parse("en_US.UTF-8").unwrap(),
            },
            resources: Resources::DEFAULT,
            proxy_location_override: None,
            follow_proxy_region: Some(false),
            is_timezone_settled: true,
            hardware: cm_model::HardwareProfile::default(),
            share_sessions: true,
            sync_host_sessions: false,
            lan_access: false,
            claude_options: Vec::new(),
            task_limit: None,
            build_place: Default::default(),
            engine: Default::default(),
            has_claude: true,
            has_codex: false,
            claude_version: None,
            avatar: None,
            disk_location: None,
            sort_order: 0,
            created_at: Timestamp::UNIX_EPOCH,
            updated_at: Timestamp::UNIX_EPOCH,
        }
    }

    /// Simulated accounts, which may all start.
    pub(crate) fn registry(dir: &std::path::Path) -> InstanceRegistry {
        let timing = Timing::default();
        let children = ChildRegistry::new(dir.to_owned());
        InstanceRegistry::new(ActorContext {
            events: EventBus::new(),
            auth: crate::auth::Auth::unchecked(),
            runtime: Ok(Arc::new(Runtime::simulated(timing.fake_step, children))),
            preferences: watch::channel(Preferences::default()).1,
            idle_unit: timing.idle_unit,
            stop_timeout: timing.stop_timeout,
            lifecycle: RwLock::default(),
            desktop: Default::default(),
            regions: crate::region::Regions::new(timing.region),
        })
    }

    #[tokio::test]
    async fn accounts_neither_start_nor_get_deleted_while_paused() {
        let dir = tempfile::TempDir::new().unwrap();
        let registry = registry(dir.path());
        let handle = registry.spawn(instance());

        let paused = registry.pause_lifecycle().await;
        let refused = handle.start(false).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::Busy);
        let refused = handle.begin_delete().await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::Busy);
        assert_eq!(handle.status().state, InstanceState::Stopped);

        drop(paused);
        let status = handle.start(false).await.unwrap();
        assert!(matches!(status.state, InstanceState::Starting { .. }));
        registry.shutdown_all(Timing::default().stop_timeout).await;
    }

    /// An installed Codex.
    fn codex() -> CodexStatus {
        CodexStatus {
            setup: CodexSetup::Ready,
            version: Some("0.180.0".into()),
            ..crate::codex::unseen()
        }
    }

    #[tokio::test]
    async fn an_account_shows_its_codex_exactly_while_it_has_one() {
        let dir = tempfile::TempDir::new().unwrap();
        let registry = registry(dir.path());
        let seen = || LastSeen {
            codex: Some(codex()),
            ..LastSeen::default()
        };
        let mut account = instance();
        let without = registry.spawn_seen(account.clone(), seen());
        assert_eq!(without.status().codex, None);

        (account.id, account.has_codex) = (InstanceId::generate(), true);
        let handle = registry.spawn_seen(account.clone(), seen());
        assert_eq!(handle.status().codex, Some(codex()));

        // Its actor answers one thing after the other.
        let now = async || {
            handle.sessions().await.unwrap();
            handle.status().codex
        };
        account.has_codex = false;
        handle.config_changed(account.clone(), false);
        assert_eq!(now().await, None);
        handle.set_codex(codex());
        assert_eq!(now().await, None, "late news of what is gone");
        account.has_codex = true;
        handle.config_changed(account.clone(), false);
        assert_eq!(now().await, Some(crate::codex::unseen()));
        handle.set_codex(codex());
        assert_eq!(now().await, Some(codex()));
        handle.config_changed(account, false);
        assert_eq!(now().await, Some(codex()), "another change leaves it");
    }
}
