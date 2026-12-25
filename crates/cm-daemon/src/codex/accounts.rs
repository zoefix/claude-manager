//! Each account's Codex while the account has one: what is known of it (`known`), and its line to
//! Codex's server (`line`). The account's status shows it to clients.

use std::collections::{HashMap, HashSet};
use std::ops::ControlFlow;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};

use async_trait::async_trait;
use cm_instance::CodexInstall;
use cm_model::{Instance, InstanceId, Provider};
use cm_proto::{
    ApiError, BrowserStatus, CodexModels, CodexQuota, CodexSetup, CodexSignInWay, CodexStatus,
    Event, InstanceState, provider,
};
use jiff::{SignedDuration, Timestamp};
use serde_json::Value;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, watch};
use tokio_util::task::AbortOnDropHandle;

use super::kept::Copies;
use super::known::Known;
use super::line::Line;
use super::look::Cause;
use super::pictures::PictureOf;
use super::removal::Removed;
use super::seen::{self, Seen};
use super::{CodexAccounts, keeper, kept, ready};
use crate::daemon::Daemon;
use crate::errors::internal;
use crate::resolve;
use crate::store_handle::StoreHandle;

/// Whoever falls further behind looks at every account again.
const CHANGES_KEPT: usize = 256;
/// Models read longer ago are read again behind whoever asks for them.
const MODELS_AGE: SignedDuration = SignedDuration::from_hours(1);

pub(crate) struct Accounts {
    daemon: OnceLock<Weak<Daemon>>,
    /// Those that have Codex.
    entries: Mutex<HashMap<InstanceId, Entry>>,
    changes: broadcast::Sender<InstanceId>,
    /// What is heard of an account without a line: nothing, ever.
    silence: broadcast::Sender<Arc<Value>>,
}

#[derive(Default)]
struct Entry {
    known: Known,
    /// What of it the database has.
    saved: Arc<tokio::sync::Mutex<Seen>>,
    /// What is kept of its conversations, once it could run.
    copies: Option<Arc<Copies>>,
    /// The conversations that Codex named to those here since the daemon started.
    named: HashSet<String>,
    following: Option<Following>,
}

/// What goes on for an account that can run.
struct Following {
    install: watch::Receiver<CodexInstall>,
    line: Arc<Line>,
    _tasks: [AbortOnDropHandle<()>; 3],
}

impl Drop for Following {
    fn drop(&mut self) {
        self.line.drop_sign_in();
    }
}

impl From<Seen> for Entry {
    fn from(seen: Seen) -> Self {
        Self {
            saved: Arc::new(tokio::sync::Mutex::new(seen.clone())),
            known: Known::as_seen(seen),
            copies: None,
            named: HashSet::new(),
            following: None,
        }
    }
}

impl Accounts {
    /// With what an earlier daemon saw of each of `instances` that has Codex.
    pub(crate) async fn load(store: &StoreHandle, instances: &[Instance]) -> Arc<Self> {
        let mut seen = seen::load(store).await;
        let entries = instances
            .iter()
            .filter(|instance| instance.has_codex)
            .map(|instance| {
                let seen = seen.remove(&instance.id).unwrap_or_default();
                (instance.id, seen.into())
            });
        Arc::new(Self {
            daemon: OnceLock::new(),
            entries: Mutex::new(entries.collect()),
            changes: broadcast::channel(CHANGES_KEPT).0,
            silence: broadcast::channel(1).0,
        })
    }

    pub(crate) fn bind(&self, daemon: &Arc<Daemon>) {
        let _ = self.daemon.set(Arc::downgrade(daemon));
    }

    /// Signs the account's Codex in, instead of whatever sign-in was under way. Starts Linux; how
    /// it goes shows in the account's status.
    pub(crate) async fn sign_in(
        &self,
        account: &Instance,
        way: CodexSignInWay,
    ) -> Result<CodexStatus, ApiError> {
        let line = self.line(account.id)?;
        if !line.is_running() {
            // Whoever may not start it learns so at once.
            self.daemon()?.auth.permit(account)?;
        }
        line.sign_in(way).await?;
        self.shown(account.id)
    }

    /// Shows the page of the sign-in under way once more, in the account's browser.
    pub(crate) fn open_sign_in_page(&self, id: InstanceId) -> Result<BrowserStatus, ApiError> {
        self.line(id)?.show_sign_in_page()?;
        Ok(BrowserStatus::stopped(id))
    }

    pub(crate) async fn cancel_sign_in(&self, id: InstanceId) -> Result<(), ApiError> {
        self.line(id)?.give_up_sign_in().await;
        Ok(())
    }

    pub(crate) async fn sign_out(&self, id: InstanceId) -> Result<CodexStatus, ApiError> {
        self.line(id)?.sign_out().await?;
        self.shown(id)
    }

    /// Reads everything of it now, for which its service starts, once more where it had failed
    /// to. Never starts Linux.
    pub(crate) async fn refresh(&self, id: InstanceId) -> Result<CodexStatus, ApiError> {
        let line = self.line(id)?;
        if !line.is_running() {
            return Err(line.not_running());
        }
        line.lease();
        let looked = if line.is_installed() {
            line.look(Cause::default()).await
        } else {
            Ok(())
        };
        let shown = self.shown(id)?;
        match looked {
            // The status says so itself.
            Err(_) if matches!(shown.setup, CodexSetup::Failed { .. }) => Ok(shown),
            Err(error) => Err(error),
            Ok(()) => Ok(shown),
        }
    }

    /// A window shows the account's list of conversations, which the database has: what its Codex
    /// has by now shows in it soon, where its Linux runs.
    pub(crate) fn look_at_list(&self, id: InstanceId) {
        if let Ok(line) = self.line(id) {
            line.want_threads();
        }
    }

    /// The same on a phone, which may look for hours: Codex's service does not start for it.
    pub(crate) fn look_at_list_on_a_phone(&self, id: InstanceId) {
        if let Ok(line) = self.line(id) {
            line.want_threads_while_open();
        }
    }

    /// The person calls `thread` something else now: its Codex hears of it as soon as it can.
    pub(crate) fn renamed(&self, id: InstanceId, thread: &str) {
        self.doubt_thread(id, thread);
    }

    /// Whether `thread` is one that Codex opened or made here lately: its list may not have it yet.
    pub(crate) fn has_named(&self, id: InstanceId, thread: &str) -> bool {
        let entries = self.entries();
        let entry = entries.get(&id);
        entry.is_some_and(|entry| entry.named.contains(thread))
    }

    /// Whether a turn of `thread` goes on. Its Linux has to run, as for all that changes one.
    pub(crate) async fn is_at_work(&self, id: InstanceId, thread: &str) -> Result<bool, ApiError> {
        self.line(id)?.is_at_work(thread).await
    }

    /// Deletes `thread` there and here, or takes it off the list for as long as others that were
    /// forked from it need it.
    pub(crate) async fn delete_thread(
        &self,
        id: InstanceId,
        thread: &str,
    ) -> Result<Removed, ApiError> {
        self.line(id)?.delete_thread(thread).await
    }

    fn daemon(&self) -> Result<Arc<Daemon>, ApiError> {
        let daemon = self.daemon.get().and_then(Weak::upgrade);
        daemon.ok_or_else(|| ApiError::internal("the daemon is stopping"))
    }

    fn entries(&self) -> MutexGuard<'_, HashMap<InstanceId, Entry>> {
        // Every change leaves an entry whole.
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn line(&self, id: InstanceId) -> Result<Arc<Line>, ApiError> {
        let followed = || {
            let entries = self.entries();
            let following = entries.get(&id)?.following.as_ref()?;
            Some(Arc::clone(&following.line))
        };
        if let Some(line) = followed() {
            return Ok(line);
        }
        // One that got it just now.
        self.track(&self.daemon()?, id);
        followed().ok_or_else(|| provider::missing(Provider::Codex))
    }

    fn shown(&self, id: InstanceId) -> Result<CodexStatus, ApiError> {
        self.status(id)
            .ok_or_else(|| provider::missing(Provider::Codex))
    }

    pub(super) fn seen(&self, id: InstanceId) -> Option<Seen> {
        Some(self.entries().get(&id)?.known.seen.clone())
    }

    /// Follows the account's Codex from now on, or no more, as the account has it now.
    fn track(&self, daemon: &Arc<Daemon>, id: InstanceId) {
        let Some(handle) = daemon.instances.get(id) else {
            return;
        };
        let (shown, is_deleting) = handle.with_status(|status| {
            let is_deleting = status.state == InstanceState::Deleting;
            (status.codex.clone(), is_deleting)
        });
        if is_deleting {
            return;
        }
        let Some(shown) = shown else {
            self.forget(id);
            return;
        };
        let mut entries = self.entries();
        let entry = entries.entry(id).or_default();
        if let Some(account) = handle.account() {
            let install = account.codex_install();
            let is_followed = entry
                .following
                .as_ref()
                .is_some_and(|following| following.install.same_channel(&install));
            if !is_followed {
                let copies = entry
                    .copies
                    .get_or_insert_with(|| Arc::new(Copies::new(&daemon.paths.instance_dir(id))));
                let line = Arc::new(Line::new(
                    id,
                    handle.clone(),
                    account.clone(),
                    daemon,
                    Arc::clone(&entry.saved),
                    Arc::clone(copies),
                ));
                // None gets any further than here before the entry has them.
                let tasks = [
                    tokio::spawn(follow_install(Arc::clone(&line), install.clone())),
                    tokio::spawn(keeper::keep(Arc::clone(&line))),
                    tokio::spawn(kept::follow::follow(Arc::clone(&line))),
                ];
                entry.following = Some(Following {
                    install,
                    line,
                    _tasks: tasks.map(AbortOnDropHandle::new),
                });
            }
        }
        let now = entry.known.status();
        if shown != now {
            handle.set_codex(now);
        }
    }

    fn track_all(&self, daemon: &Arc<Daemon>) {
        let gone: Vec<_> = {
            let entries = self.entries();
            let ids = entries.keys().copied();
            ids.filter(|id| daemon.instances.get(*id).is_none())
                .collect()
        };
        for id in gone {
            self.forget(id);
        }
        for (id, _) in daemon.instances.all_with_ids() {
            self.track(daemon, id);
        }
    }

    /// Deletes all that is kept of the account's conversations, for good.
    pub(super) async fn delete_copies(&self, id: InstanceId) -> Result<(), ApiError> {
        let copies = match self.line(id) {
            Ok(line) => Arc::clone(line.copies()),
            // From when it still had Codex.
            Err(_) => Arc::new(Copies::new(&self.daemon()?.paths.instance_dir(id))),
        };
        tokio::task::spawn_blocking(move || copies.delete_all())
            .await
            .map_err(|error| internal("deleting kept conversations stopped", &error))?
            .map_err(|error| {
                internal(
                    "could not delete what was kept of the conversations",
                    &error,
                )
            })
    }

    /// The account came from a copy just now: what the import saved of its Codex shows at once.
    pub(crate) fn came_in_a_copy(&self, daemon: &Arc<Daemon>, id: InstanceId) {
        self.entries().insert(id, Seen::left_behind().into());
        self.track(daemon, id);
    }

    /// The account has no Codex any more, or is gone itself.
    pub(super) fn forget(&self, id: InstanceId) {
        let forgotten = self.entries().remove(&id);
        if forgotten.is_some() {
            let _ = self.changes.send(id);
        }
    }

    /// Changes what is known of the account's Codex, and tells of what that changes. `None`
    /// where the account has none any more, or another line. What `change` reads of Linux is never
    /// older than what was taken in before: one at a time gets here.
    pub(super) fn change<T>(&self, line: &Line, change: impl FnOnce(&mut Known) -> T) -> Option<T> {
        let mut entries = self.entries();
        let entry = entries.get_mut(&line.id)?;
        let following = entry.following.as_ref()?;
        if !std::ptr::eq(Arc::as_ptr(&following.line), line) {
            return None;
        }
        let before = entry.known.clone();
        let changed = change(&mut entry.known);
        if entry.known != before {
            let now = entry.known.status();
            if now != before.status() {
                line.handle.set_codex(now);
            }
            let _ = self.changes.send(line.id);
        }
        Some(changed)
    }

    /// Takes in whether its service starts, as somebody just found. How far the installation is
    /// comes first: who follows it may not have heard yet.
    pub(super) fn reached(&self, line: &Line, result: &Result<(), ApiError>) {
        let install = line.account.codex_install();
        self.change(line, |known| {
            let install = install.borrow();
            known.take_install(&install, &line.account.command());
            if matches!(*install, CodexInstall::Ready { .. }) {
                known.take_ready(result);
            }
        });
    }

    async fn reach(&self, account: InstanceId, folder: Option<&str>) -> Result<(), ApiError> {
        let (instance, handle, auth) = {
            let daemon = self.daemon()?;
            let (instance, handle) = resolve::handle(&daemon, &account.to_string()).await?;
            self.track(&daemon, account);
            // The wait is long, and must not keep a daemon that stops.
            (instance, handle, Arc::clone(&daemon.auth))
        };
        let result = ready::reach(&instance, &handle, &auth, folder).await;
        if let Ok(line) = self.line(account) {
            self.reached(&line, &result);
            if result.is_ok() {
                line.lease();
            }
        }
        result
    }
}

#[async_trait]
impl CodexAccounts for Accounts {
    fn status(&self, account: InstanceId) -> Option<CodexStatus> {
        if let Some(entry) = self.entries().get(&account) {
            return Some(entry.known.status());
        }
        // One that got it just now.
        let handle = self.daemon().ok()?.instances.get(account)?;
        handle.with_status(|status| status.codex.clone())
    }

    fn models(&self, account: InstanceId) -> CodexModels {
        let models = self.seen(account).and_then(|seen| seen.models);
        let read_at = models.as_ref().and_then(|kept| kept.read_at);
        let is_recent = read_at.is_some_and(|at| Timestamp::now().duration_since(at) < MODELS_AGE);
        if !is_recent && let Ok(line) = self.line(account) {
            line.want_everything();
        }
        let models = models.as_deref().cloned().unwrap_or_default();
        CodexModels {
            instance: account,
            models: models.models,
            default_model: models.default_model,
            read_at,
        }
    }

    fn quota(&self, account: InstanceId) -> Option<CodexQuota> {
        self.seen(account)?.quota
    }

    fn need_quota(&self, account: InstanceId) {
        if let Ok(line) = self.line(account)
            && line.is_running()
        {
            line.lease();
        }
    }

    fn changes(&self) -> broadcast::Receiver<InstanceId> {
        self.changes.subscribe()
    }

    async fn ready(&self, account: InstanceId) -> Result<(), ApiError> {
        self.reach(account, None).await
    }

    async fn ready_in(&self, account: InstanceId, folder: &str) -> Result<(), ApiError> {
        self.reach(account, Some(folder)).await
    }

    async fn call(
        &self,
        account: InstanceId,
        method: &str,
        params: Value,
    ) -> Result<Value, ApiError> {
        self.line(account)?.call(method, params).await
    }

    async fn picture(
        &self,
        account: InstanceId,
        picture: PictureOf,
    ) -> Result<Option<String>, ApiError> {
        self.line(account)?.picture(picture).await
    }

    fn heard(&self, account: InstanceId) -> broadcast::Receiver<Arc<Value>> {
        match self.line(account) {
            Ok(line) => line.hear(),
            Err(_) => self.silence.subscribe(),
        }
    }

    fn doubt_sign_in(&self, account: InstanceId) {
        if let Ok(line) = self.line(account) {
            line.doubt();
        }
    }

    fn doubt_thread(&self, account: InstanceId, thread: &str) {
        if let Ok(line) = self.line(account) {
            line.doubt_thread(thread);
        }
    }

    fn note_thread(&self, account: InstanceId, thread: &str) {
        if let Some(entry) = self.entries().get_mut(&account) {
            entry.named.insert(thread.to_ascii_lowercase());
        }
    }

    async fn bring_back(&self, account: InstanceId, thread: &str) -> Result<(), ApiError> {
        self.line(account)?.bring_back(thread).await
    }

    fn is_up(&self, account: InstanceId) -> bool {
        let handle = self
            .daemon()
            .ok()
            .and_then(|daemon| daemon.instances.get(account));
        handle.is_some_and(|handle| {
            handle.with_status(|status| status.state == InstanceState::Running)
        })
    }
}

/// Hears of each step of the account's installation, and keeps the version it comes to.
async fn follow_install(line: Arc<Line>, mut install: watch::Receiver<CodexInstall>) {
    loop {
        let learned = line.learn(|known| {
            let now = install.borrow_and_update();
            known.take_install(&now, &line.account.command());
        });
        if learned.await.is_none() || install.changed().await.is_err() {
            return;
        }
    }
}

/// Follows the Codex of every account that has it, until the daemon stops.
pub(crate) fn follow(daemon: &Arc<Daemon>) {
    let mut events = daemon.events.subscribe();
    let mut asked = daemon.guest_browser.openai_sign_ins();
    let shutdown = daemon.shutdown.clone();
    daemon.codex.track_all(daemon);
    let daemon = Arc::downgrade(daemon);
    tokio::spawn(async move {
        loop {
            tokio::select! {
                () = shutdown.cancelled() => return,
                event = events.recv() => {
                    let Some(daemon) = daemon.upgrade() else {
                        return;
                    };
                    if daemon.codex.take(&daemon, event).is_break() {
                        return;
                    }
                }
                // A program in the account's Linux opened it, as `codex login` does.
                Ok(id) = asked.recv() => {
                    if let Some(daemon) = daemon.upgrade()
                        && let Ok(line) = daemon.codex.line(id)
                    {
                        line.follow_terminal();
                    }
                }
            }
        }
    });
}

impl Accounts {
    fn take(&self, daemon: &Arc<Daemon>, event: Result<Event, RecvError>) -> ControlFlow<()> {
        let event = match event {
            Ok(event) => event,
            Err(RecvError::Lagged(_)) => {
                self.track_all(daemon);
                self.recount();
                return ControlFlow::Continue(());
            }
            Err(RecvError::Closed) => return ControlFlow::Break(()),
        };
        match event {
            Event::InstanceStatus(changed) => self.track(daemon, changed.instance),
            Event::InstanceChanged(view) => self.track(daemon, view.instance.id),
            // It is still among the accounts for a moment.
            Event::InstanceRemoved(removed) => self.forget(removed.id),
            Event::ChatHostChanged(host) if host.provider == Provider::Codex => {
                if let Ok(line) = self.line(host.instance) {
                    line.recount();
                }
            }
            Event::ChatHostRemoved(_) => self.recount(),
            _ => {}
        }
        ControlFlow::Continue(())
    }

    /// Conversations may have begun or ended anywhere.
    fn recount(&self) {
        let entries = self.entries();
        for following in entries
            .values()
            .filter_map(|entry| entry.following.as_ref())
        {
            following.line.recount();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const THREAD: &str = "01a2a27a-e147-7863-b5d1-9c1962e8cee8";

    #[test]
    fn what_codex_made_here_is_known_for_its_before_any_list_has_it() {
        let (work, other) = (InstanceId::generate(), InstanceId::generate());
        let entries = [work, other].map(|id| (id, Entry::default()));
        let accounts = Accounts {
            daemon: OnceLock::new(),
            entries: Mutex::new(entries.into()),
            changes: broadcast::channel(1).0,
            silence: broadcast::channel(1).0,
        };
        assert!(!accounts.has_named(work, THREAD));
        accounts.note_thread(work, &THREAD.to_ascii_uppercase());
        assert!(accounts.has_named(work, THREAD));
        assert!(!accounts.has_named(other, THREAD));
    }
}
