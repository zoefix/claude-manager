//! Every host the daemon keeps. Hosts saved by an earlier daemon come back ended, those that ran
//! as it stopped as `daemon_restarted`, the first time anything asks; ended hosts nobody attached
//! to for [`RETENTION`] are removed, as are an account's when it is deleted and all of them on
//! `system.reset`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use cm_model::{InstanceId, Preferences, Provider};
use cm_proto::{
    ApiError, ChatHost, ChatHostEndedBy, ChatRecord, ErrorCode, Event, MAX_CHAT_HOSTS, Removed,
};
use jiff::{SignedDuration, Timestamp};
use tokio::sync::{OnceCell, watch};
use tokio_util::sync::CancellationToken;

use super::host::{Host, HostState, Surroundings};
use super::signals::{HostSignal, Signals};
use super::store::{self, Saved};
use super::supervisor;
use super::team_owned;
use crate::events::EventBus;

/// How long an ended host is kept for a window to come back to it.
pub(crate) const RETENTION: SignedDuration = SignedDuration::from_hours(14 * 24);
/// How often kept hosts are looked over.
const SWEEP_EVERY: Duration = Duration::from_secs(60 * 60);

pub(crate) struct ChatHosts {
    /// `<data>/chats`
    pub(crate) root: PathBuf,
    /// `<run>/chats`
    run_root: PathBuf,
    events: EventBus,
    preferences: watch::Receiver<Preferences>,
    idle_unit: Duration,
    hosts: Mutex<BTreeMap<String, Arc<Host>>>,
    /// Hosts removed while their `claude` ran, as closing a tab does: it ends a moment later.
    leaving: Mutex<Vec<Weak<Host>>>,
    loaded: OnceCell<()>,
    /// Held across changes that check a limit before they make room, such as creating a host or
    /// keeping an image.
    pub(crate) changes: tokio::sync::Mutex<()>,
    next_viewer: AtomicU64,
    signals: Signals,
}

/// What runs in one account, of the conversations held here.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct HostWork {
    pub(crate) conversations: u32,
    pub(crate) working: u32,
    pub(crate) waiting: u32,
}

impl ChatHosts {
    pub(crate) fn new(
        data: &std::path::Path,
        run: &std::path::Path,
        events: EventBus,
        preferences: watch::Receiver<Preferences>,
        idle_unit: Duration,
    ) -> Arc<Self> {
        Arc::new(Self {
            root: data.join("chats"),
            run_root: run.join("chats"),
            events,
            preferences,
            idle_unit,
            hosts: Mutex::new(BTreeMap::new()),
            leaving: Mutex::default(),
            loaded: OnceCell::new(),
            changes: tokio::sync::Mutex::new(()),
            next_viewer: AtomicU64::new(1),
            signals: Signals::new(),
        })
    }

    /// The usage the conversations report and the changes of what runs in each account.
    pub(crate) fn signals(&self) -> tokio::sync::broadcast::Receiver<HostSignal> {
        self.signals.subscribe()
    }

    /// What runs in `instance` now, of the conversations held here: those whose Claude runs, of
    /// them the ones at work (in a turn, waiting on the person, or with background tasks left
    /// running), and of those the ones waiting on the person.
    pub(crate) fn work_of(&self, instance: InstanceId) -> HostWork {
        let hosts: Vec<Arc<Host>> = self.map().values().cloned().collect();
        let mut work = HostWork::default();
        for host in hosts.iter().filter(|host| host.instance == instance) {
            let state = host.lock();
            if !state.is_live() || state.roles().next().is_none() {
                continue;
            }
            work.conversations += 1;
            if state.turns.is_busy() {
                work.working += 1;
            }
            if state.turns.is_waiting() {
                work.waiting += 1;
            }
        }
        work
    }

    /// Loads what an earlier daemon kept, then looks the hosts over now and then.
    pub(crate) fn follow(self: &Arc<Self>, shutdown: CancellationToken) {
        let hosts = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                let Some(strong) = hosts.upgrade() else {
                    return;
                };
                strong.sweep(Timestamp::now()).await;
                drop(strong);
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    () = tokio::time::sleep(SWEEP_EVERY) => {}
                }
            }
        });
    }

    fn map(&self) -> MutexGuard<'_, BTreeMap<String, Arc<Host>>> {
        self.hosts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn ready(&self) {
        self.loaded
            .get_or_init(|| async {
                let root = self.root.clone();
                let loaded = tokio::task::spawn_blocking(move || store::load_all(&root))
                    .await
                    .unwrap_or_default();
                let mut unsaved = Vec::new();
                {
                    let mut map = self.map();
                    for found in loaded {
                        let is_unsaved = found.saved.ended_at.is_none();
                        let ended_by = found.saved.ended_by;
                        let ended = ended_by.unwrap_or(ChatHostEndedBy::DaemonRestarted);
                        let host = Arc::new(self.host(found.saved, Some(ended), found.images));
                        host.lock().is_blank = found.is_blank;
                        if is_unsaved {
                            unsaved.push(host.saved(&host.lock()));
                        }
                        map.insert(host.id.clone(), host);
                    }
                    tracing::info!(hosts = map.len(), "loaded the chat hosts");
                }
                // When they ended counts from now: the daemon that ran them did not say.
                let root = self.root.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    for saved in unsaved {
                        if let Err(error) = store::save(&root, &saved) {
                            tracing::warn!(host = %saved.id, error = %crate::errors::Chain(&error), "could not note when a chat ended");
                        }
                    }
                })
                .await;
            })
            .await;
    }

    fn host(
        &self,
        saved: Saved,
        ended: Option<ChatHostEndedBy>,
        images: Vec<super::images::StoredImage>,
    ) -> Host {
        let surroundings = Surroundings {
            folder: store::folder(&self.root, &saved.id),
            run_folder: self.run_root.join(&saved.id),
            events: self.events.clone(),
            preferences: self.preferences.clone(),
            signals: self.signals.clone(),
        };
        Host::new(saved, ended, images, surroundings)
    }

    pub(crate) fn next_viewer(&self) -> u64 {
        self.next_viewer.fetch_add(1, Ordering::Relaxed)
    }

    /// The account whose live host on the app's own engine runs conversation `session` now, as
    /// its bridge last said or its `claude` was started to: one the daemon reads only from its
    /// record. Any account's: a folder shared with several lists the same conversation under
    /// each of them.
    pub(crate) fn app_runs(&self, session: &str) -> Option<InstanceId> {
        self.app_host_of(session, |state| state.is_live())
    }

    /// Whether the app's own `claude` starts or runs conversation `session` now, under
    /// whichever account: the daemon's engine must not run a second one.
    pub(crate) fn app_runs_claude(&self, session: &str) -> bool {
        self.app_host_of(session, |state| {
            state.is_live() && state.is_app_terminal_running()
        })
        .is_some()
    }

    fn app_host_of(
        &self,
        session: &str,
        holds: impl Fn(&super::host::HostState) -> bool,
    ) -> Option<InstanceId> {
        let hosts: Vec<Arc<Host>> = self.map().values().cloned().collect();
        hosts.into_iter().find_map(|host| {
            let state = host.lock();
            let runs = state.app_session() == Some(session) && holds(&state);
            runs.then_some(host.instance)
        })
    }

    /// The live hosts of conversation `session`, on either engine and under whichever account.
    pub(crate) fn running(&self, session: &str) -> Vec<Arc<Host>> {
        let mut hosts: Vec<Arc<Host>> = self.map().values().cloned().collect();
        hosts.retain(|host| {
            let state = host.lock();
            state.is_live() && state.is_of(session)
        });
        hosts
    }

    /// `instance`'s hosts of conversation `session` that were removed and whose `claude` is still
    /// on its way out: its account's Linux says for that long that it is open there.
    pub(crate) fn leaving(&self, instance: InstanceId, session: &str) -> Vec<Arc<Host>> {
        let leaving = self.leaving.lock().unwrap_or_else(PoisonError::into_inner);
        let mut hosts: Vec<Arc<Host>> = leaving.iter().filter_map(Weak::upgrade).collect();
        drop(leaving);
        hosts.retain(|host| {
            host.instance == instance && host.has_claude() && host.lock().is_of(session)
        });
        hosts
    }

    /// The accounts of live hosts on the app's own engine whose session is not known yet: the
    /// plugin has not said `hello` and its `claude` was not started on a named one (it is
    /// starting a new one, or it never links to the bridge). Such a tab may be taking up any
    /// conversation its account sees.
    pub(crate) fn unnamed_app_tabs(&self) -> Vec<InstanceId> {
        let hosts: Vec<Arc<Host>> = self.map().values().cloned().collect();
        let mut accounts: Vec<InstanceId> = hosts
            .into_iter()
            .filter(|host| {
                let state = host.lock();
                state.is_live() && !state.is_daemons() && state.app_session().is_none()
            })
            .map(|host| host.instance)
            .collect();
        accounts.sort_unstable();
        accounts.dedup();
        accounts
    }

    /// The account of the newest host here that ran conversation `session`: the daemon's last
    /// conversation in it, or the session a tab on the app's engine runs now. Hosts an earlier
    /// daemon kept count too.
    pub(crate) async fn last_ran(&self, session: &str) -> Option<InstanceId> {
        self.ready().await;
        let hosts: Vec<Arc<Host>> = self.map().values().cloned().collect();
        hosts
            .into_iter()
            .filter_map(|host| {
                let state = host.lock();
                let runs_now =
                    state.turns.session() == Some(session) || state.app_session() == Some(session);
                let ran = state
                    .chat
                    .as_ref()
                    .is_some_and(|chat| chat.session == session)
                    || (state.is_live() && runs_now);
                // One that still runs is the newest.
                let at = Host::unused_since(&state).unwrap_or(Timestamp::MAX);
                ran.then_some((at, host.instance))
            })
            .max_by_key(|(at, _)| *at)
            .map(|(_, instance)| instance)
    }

    /// Every host here, those an earlier daemon kept too, as they are: none is removed, whatever
    /// its account, so that it may be read before the accounts are.
    pub(crate) async fn every(&self) -> Vec<Arc<Host>> {
        self.ready().await;
        self.map().values().cloned().collect()
    }

    /// The account's conversations with `provider`, those that ended too.
    pub(crate) async fn with(&self, instance: InstanceId, provider: Provider) -> Vec<Arc<Host>> {
        let mut hosts = self.every().await;
        hosts.retain(|host| host.instance == instance && host.provider == provider);
        hosts
    }

    /// The host named `id`, unless it is unknown or its account is gone.
    pub(crate) async fn get(
        &self,
        id: &str,
        accounts: impl Fn(InstanceId) -> bool,
    ) -> Result<Arc<Host>, ApiError> {
        self.ready().await;
        let host = self.map().get(id).cloned();
        match host {
            Some(host) if accounts(host.instance) => Ok(host),
            Some(host) => {
                self.remove(&host).await;
                Err(unknown(id))
            }
            None => Err(unknown(id)),
        }
    }

    /// Every host, or one account's, oldest first; hosts whose account is gone are removed. All
    /// of them, however much they come to: an answer to a client gives a batch (`batches`).
    pub(crate) async fn list(
        &self,
        instance: Option<InstanceId>,
        accounts: impl Fn(InstanceId) -> bool,
    ) -> Vec<ChatHost> {
        let hosts = self.listed(instance, accounts).await;
        hosts.iter().map(|host| listed_view(host)).collect()
    }

    /// The hosts [`Self::list`] tells of, themselves.
    pub(super) async fn listed(
        &self,
        instance: Option<InstanceId>,
        accounts: impl Fn(InstanceId) -> bool,
    ) -> Vec<Arc<Host>> {
        self.ready().await;
        let hosts: Vec<Arc<Host>> = self.map().values().cloned().collect();
        let mut listed = Vec::new();
        for host in hosts {
            if !accounts(host.instance) {
                self.remove(&host).await;
            } else if instance.is_none_or(|instance| instance == host.instance)
                && !super::team_owned::is_teams(&host.lock().record)
            {
                listed.push(host);
            }
        }
        listed.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));
        listed
    }

    /// A new live host for a conversation with `provider`, saved before it is shown.
    pub(crate) async fn create(
        &self,
        instance: InstanceId,
        provider: Provider,
        cwd: String,
        record: ChatRecord,
        app_version: String,
    ) -> Result<ChatHost, ApiError> {
        self.ready().await;
        let _changing = self.changes.lock().await;
        self.check_room(&record)?;
        let mut saved = Saved::new(super::limits::new_id(), instance, cwd, app_version, record);
        saved.provider = provider;
        let root = self.root.clone();
        let written = saved.clone();
        tokio::task::spawn_blocking(move || store::save(&root, &written))
            .await
            .map_err(|error| crate::errors::internal("could not keep a chat", &error))?
            .map_err(|error| crate::errors::internal("could not keep a chat", &error))?;
        let host = Arc::new(self.host(saved, None, Vec::new()));
        self.map().insert(host.id.clone(), Arc::clone(&host));
        tokio::spawn(supervisor::supervise(
            Arc::clone(&host),
            self.idle_unit,
            self.root.clone(),
        ));
        let view = {
            let state = host.lock();
            host.publish(&state);
            host.view_of(&state)
        };
        tracing::info!(host = %host.id, %instance, "kept a new chat");
        Ok(view)
    }

    /// The person's chats, the crew's members and plugins' conversations are counted apart, so
    /// that none fills up another's room. Of the person's, only the live ones count: an ended
    /// host runs nothing, and keeps its record and pictures for its tab to go on from.
    fn check_room(&self, record: &ChatRecord) -> Result<(), ApiError> {
        let is_plugins = crate::chat::plugin_chats::is_plugins;
        if team_owned::is_members(record) {
            if self.member_room() == 0 {
                return Err(team_owned::members_full());
            }
        } else if is_plugins(record) {
            if self.count(|state| is_plugins(&state.record))
                >= crate::chat::plugin_chats::MAX_PLUGIN_HOSTS
            {
                return Err(ApiError::new(
                    ErrorCode::Busy,
                    "plugins keep as many conversations as they may now",
                ));
            }
        } else if !team_owned::is_teams(record)
            && self.count(|state| {
                state.is_live()
                    && !team_owned::is_teams(&state.record)
                    && !is_plugins(&state.record)
            }) >= MAX_CHAT_HOSTS
        {
            return Err(ApiError::new(
                ErrorCode::ChatLimitReached,
                format!("at most {MAX_CHAT_HOSTS} chats can run at once"),
            )
            .with_param("limit", MAX_CHAT_HOSTS));
        }
        Ok(())
    }

    /// How many more members' conversations could start.
    pub(crate) fn member_room(&self) -> usize {
        team_owned::MAX_MEMBER_HOSTS
            .saturating_sub(self.count(|state| team_owned::is_members(&state.record)))
    }

    fn count(&self, counts: impl Fn(&HostState) -> bool) -> usize {
        // As `team_hosts`: no host is locked while the map is.
        let hosts: Vec<Arc<Host>> = self.map().values().cloned().collect();
        hosts.iter().filter(|host| counts(&host.lock())).count()
    }

    /// Removes a host for good: its programs end, its files go, and clients are told.
    pub(crate) async fn remove(&self, host: &Arc<Host>) {
        // Before it is out of the map, so that whoever looks for its `claude` finds it.
        if host.has_claude() {
            let mut leaving = self.leaving.lock().unwrap_or_else(PoisonError::into_inner);
            leaving.retain(|host| host.strong_count() > 0);
            leaving.push(Arc::downgrade(host));
        }
        let was_kept = self
            .map()
            .remove(&host.id)
            .is_some_and(|kept| Arc::ptr_eq(&kept, host));
        host.until_let_go().await;
        host.remove();
        if !was_kept {
            return;
        }
        let _saving = host.saving.lock().await;
        let folder = host.folder.clone();
        let _ = tokio::task::spawn_blocking(move || store::remove(&folder)).await;
        if !super::team_owned::is_teams(&host.lock().record) {
            self.events.publish(Event::ChatHostRemoved(Removed {
                id: host.id.clone(),
            }));
        }
        tracing::info!(host = %host.id, "removed a chat");
    }

    /// The hosts made for teams' main conversations (`team_owned`), once the hosts were read.
    pub(crate) async fn team_hosts(&self) -> Vec<Arc<Host>> {
        self.ready().await;
        let hosts: Vec<Arc<Host>> = self.map().values().cloned().collect();
        hosts
            .into_iter()
            .filter(|host| super::team_owned::is_teams(&host.lock().record))
            .collect()
    }

    /// The account was deleted: its hosts go with it.
    pub(crate) async fn forget_account(&self, instance: InstanceId) {
        self.ready().await;
        let hosts: Vec<Arc<Host>> = self
            .map()
            .values()
            .filter(|host| host.instance == instance)
            .cloned()
            .collect();
        for host in hosts {
            self.remove(&host).await;
        }
    }

    /// `system.reset`: every host goes, and `chats/` with them.
    pub(crate) async fn forget_all(&self) {
        self.ready().await;
        let hosts: Vec<Arc<Host>> = self.map().values().cloned().collect();
        for host in hosts {
            self.remove(&host).await;
        }
        let root = self.root.clone();
        let _ = tokio::task::spawn_blocking(move || store::remove(&root)).await;
    }

    /// Removes ended hosts nobody came back to for [`RETENTION`].
    pub(crate) async fn sweep(&self, now: Timestamp) {
        self.ready().await;
        let hosts: Vec<Arc<Host>> = self.map().values().cloned().collect();
        for host in hosts {
            let is_stale = Host::unused_since(&host.lock())
                .is_some_and(|since| now.duration_since(since) >= RETENTION);
            if is_stale {
                self.remove(&host).await;
            }
        }
    }

    /// Every host's images, in bytes, for the limit on all of them.
    pub(crate) fn image_bytes(&self) -> u64 {
        let hosts: Vec<Arc<Host>> = self.map().values().cloned().collect();
        hosts
            .iter()
            .map(|host| {
                host.lock()
                    .images
                    .iter()
                    .map(|image| image.bytes)
                    .sum::<u64>()
            })
            .sum()
    }
}

/// `host` as `chatHost.list` tells it.
pub(super) fn listed_view(host: &Host) -> ChatHost {
    ChatHost {
        is_blank: host.is_blank(),
        ..host.view()
    }
}

pub(crate) fn unknown(id: &str) -> ApiError {
    let reference = if super::limits::is_id(id) { id } else { "?" };
    ApiError::not_found("chat host", reference)
}

#[cfg(test)]
#[path = "registry_tests.rs"]
mod tests;
