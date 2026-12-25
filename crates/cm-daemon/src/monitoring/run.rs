//! The monitoring loop: which accounts are monitored, what to report about them, and talking
//! to the server. Network calls run on tasks of their own and report back here, so the loop
//! is the only one that changes anything.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use cm_instance::{ClaudeSignIn, FollowOutput};
use cm_model::{InstanceId, Provider, SessionId};
use cm_proto::{
    ApiError, ErrorCode, Event, InstanceState, InstanceStatus, MailboxRenewal, SessionInfo,
    SessionKind, SetupState,
};
use jiff::Timestamp;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::{Instant, MissedTickBehavior};
use uuid::Uuid;

use super::event::{self, EventType, Report, WireEvent};
use super::guest::{self, GuestMessage, GuestNews, GuestStart, GuestTask, Turn};
use super::list::{self, ListAnswer, Mailboxes};
use super::offers::Offer;
use super::owners::Owners;
use super::plans::{self, Plans, WirePlan};
use super::plugins::News as PluginNews;
use super::renewals::{self, Renewals};
use super::saved::{self, Files, Linux, Saved, Seat};
use super::sending::{Carried, Sending};
use super::sessions::Tracker;
use super::versions::{Versions, WireVersion};
use crate::auth::client::Call;
use crate::auth::{Auth, MonitoringIntervals};
use crate::daemon::Daemon;

const HOUSEKEEPING: Duration = Duration::from_secs(1);
const GUEST_ROOM: usize = 1024;
/// How soon to ask again when the server has no list (an older server).
const NO_LIST_REFRESH: Duration = Duration::from_secs(5 * 60);
/// The state (with up to 10 000 events) is written at most this often; the cleanup list
/// and the last save before the daemon stops don't wait.
const SAVE_EVERY: Duration = Duration::from_secs(5);

/// What a task the loop started came back with.
enum Done {
    Listed(Result<Mailboxes, ApiError>),
    Sent {
        carried: Carried,
        ids: Vec<Uuid>,
        usage: Vec<Uuid>,
        /// The seat addresses the request listed.
        present: Vec<String>,
        /// The seat plans it carried.
        plans: Vec<WirePlan>,
        /// The seats' Claude Code versions it carried.
        claude: Vec<WireVersion>,
        result: Result<event::Answer, ApiError>,
        /// The company's proxies the answer had for the seats.
        offers: Vec<Offer>,
        /// Which of the seats are due for renewal; `None` when that can't be read.
        renewals: Option<Renewals>,
    },
    Cleaned {
        instance: InstanceId,
        is_removed: bool,
    },
    /// Making the account company-managed ended (`run/proxies.rs`).
    Managed {
        instance: InstanceId,
        is_done: bool,
    },
    /// Putting the company's proxy for the seat `email` in place ended.
    Offered {
        email: String,
    },
    /// Writing the renewal reminder in the account's Linux ended (`run/reminder.rs`): what
    /// it holds now and the start of Linux it was written in, or `None` when it failed.
    Reminded {
        instance: InstanceId,
        written: Option<(Option<serde_json::Value>, Timestamp)>,
    },
    /// A pass over imported copies ended (`run/copies.rs`); whether everything was saved.
    CopiesCarriedOut {
        is_saved: bool,
    },
}

pub(super) struct Inputs {
    done: mpsc::UnboundedReceiver<Done>,
    guests: mpsc::Receiver<GuestMessage>,
    plugins: mpsc::UnboundedReceiver<PluginNews>,
}

/// An account as the loop follows it, monitored or not.
struct Live {
    /// The sign-in its status showed last; `None` until one was seen.
    signed_in: Option<Option<String>>,
    /// The account of its Claude Desktop beside another's sign-in of Claude Code's, as last looked
    /// at; `None` until Linux was read.
    desktop: Option<Option<String>>,
    /// A seat Linux's own check found replaced by another account while the status still
    /// names it.
    refused: Option<String>,
    /// Linux's own check found nobody signed in, which counts once the status agrees.
    is_signed_out_in_linux: bool,
    tracker: Tracker,
    /// The sessions that count for another seat, or for none.
    owners: Owners,
    guest: Option<GuestTask>,
    /// When Linux's current start finished.
    running_since: Option<Timestamp>,
    /// What the account's status says about being monitored: as a seat's, and for its Claude
    /// Desktop's conversations alone.
    is_shown: (bool, bool),
    /// What the account's status says about its seat's renewal.
    renewal: Option<MailboxRenewal>,
    /// What the account's status says about copying it: restricted, blocked.
    copy: (bool, bool),
    /// The hook is being removed; the next seat's hook waits for that.
    is_cleaning: bool,
    turn: Turn,
}

impl Live {
    fn new(grace: Duration) -> Self {
        Self {
            signed_in: None,
            desktop: None,
            refused: None,
            is_signed_out_in_linux: false,
            tracker: Tracker::new(grace),
            owners: Owners::default(),
            guest: None,
            running_since: None,
            is_shown: (false, false),
            renewal: None,
            copy: (false, false),
            is_cleaning: false,
            turn: Turn::default(),
        }
    }
}

pub(super) struct Monitor {
    daemon: Arc<Daemon>,
    auth: Arc<Auth>,
    intervals: MonitoringIntervals,
    retry: Duration,
    device: String,
    files: Files,
    saved: Saved,
    /// Accounts whose Linux may still hold the hook although they are not monitored.
    cleanup: BTreeSet<InstanceId>,
    /// `None` until the server answered during this sign-in.
    mailboxes: Option<Mailboxes>,
    accounts: HashMap<InstanceId, Live>,
    /// `claude` sessions whose place is not decided yet.
    opening: HashMap<SessionId, SessionInfo>,
    is_signed_in: bool,
    /// The daemon before this one crashed: a Linux it left up stopped unexpectedly.
    is_after_crash: bool,
    next_list: Option<Instant>,
    is_listing: bool,
    sending: Sending,
    /// The seats' plans the server took (`plans.rs`).
    plans: Plans,
    /// The seats' Claude Code versions the server took (`versions.rs`).
    versions: Versions,
    is_dirty: bool,
    is_cleanup_dirty: bool,
    /// The write under way, and when the state was last written.
    saving: Option<JoinHandle<()>>,
    last_saved: Option<Instant>,
    generation: u64,
    done: mpsc::UnboundedSender<Done>,
    guests: mpsc::Sender<GuestMessage>,
    /// Receiver plugins (`run/plugins.rs`).
    plugins: plugins::PluginLoop,
    /// The company's proxies (`run/proxies.rs`).
    proxies: proxies::ProxyLoop,
    /// The renewal reminder in each monitored Linux (`run/reminder.rs`).
    reminders: reminder::ReminderLoop,
    /// Imported copies of seats (`run/copies.rs`).
    copies: copies::CopyLoop,
}

impl Monitor {
    /// `None` without an account server.
    pub(super) fn new(daemon: Arc<Daemon>) -> Option<(Self, Inputs)> {
        let auth = Arc::clone(&daemon.auth);
        let intervals = auth.intervals()?;
        let device = auth.device_id()?;
        let (done, done_receiver) = mpsc::unbounded_channel();
        let (guests, guest_receiver) = mpsc::channel(GUEST_ROOM);
        let (plugins, plugin_news) = plugins::PluginLoop::new(daemon.paths.data_dir());
        let monitor = Self {
            files: Files::new(daemon.paths.data_dir()),
            is_after_crash: daemon.recovered_from_crash,
            daemon,
            auth,
            intervals: intervals.monitoring,
            retry: intervals.retry,
            device,
            saved: Saved::default(),
            cleanup: BTreeSet::new(),
            mailboxes: None,
            accounts: HashMap::new(),
            opening: HashMap::new(),
            is_signed_in: false,
            next_list: None,
            is_listing: false,
            sending: Sending::default(),
            plans: Plans::default(),
            versions: Versions::default(),
            is_dirty: false,
            is_cleanup_dirty: false,
            saving: None,
            last_saved: None,
            generation: 0,
            done,
            guests,
            plugins,
            proxies: proxies::ProxyLoop::default(),
            reminders: reminder::ReminderLoop::default(),
            copies: copies::CopyLoop::default(),
        };
        let inputs = Inputs {
            done: done_receiver,
            guests: guest_receiver,
            plugins: plugin_news,
        };
        Some((monitor, inputs))
    }

    pub(super) async fn run(
        mut self,
        mut inputs: Inputs,
        mut settle: mpsc::UnboundedReceiver<oneshot::Sender<()>>,
    ) {
        let mut events = self.daemon.events.subscribe();
        let mut places = self.daemon.engine_places.watch();
        let Some(mut changes) = self.auth.watch_changes() else {
            return;
        };
        let auth = Arc::clone(&self.auth);
        let mut sends = tokio::time::interval(self.intervals.send);
        sends.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut housekeeping = tokio::time::interval(HOUSEKEEPING);
        housekeeping.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let files = self.files.clone();
        self.cleanup = tokio::task::spawn_blocking(move || files.load_cleanup())
            .await
            .unwrap_or_default();
        self.start_plugins().await;
        self.sign_in_changed().await;
        self.reconcile();
        loop {
            let next_list = self.next_list;
            tokio::select! {
                () = self.daemon.closing.cancelled() => {
                    self.settle_now().await;
                    return;
                }
                Some(done) = settle.recv() => {
                    self.settle_now().await;
                    let _ = done.send(());
                }
                Ok(()) = places.changed() => self.sessions_placed(),
                event = events.recv() => match event {
                    Ok(event) => self.daemon_event(event),
                    Err(RecvError::Lagged(_)) => self.reconcile(),
                    Err(RecvError::Closed) => return,
                },
                changed = changes.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    self.sign_in_changed().await;
                }
                Some(done) = inputs.done.recv() => self.finished(done),
                Some(message) = inputs.guests.recv() => self.guest(message),
                Some(news) = inputs.plugins.recv() => self.plugins_news(news),
                () = sleep_until(next_list) => self.list(),
                () = auth.copies().changed() => self.copies_changed(),
                _ = sends.tick() => self.send(),
                _ = housekeeping.tick() => {
                    self.sign_in_changed().await;
                    self.tick();
                    self.save_soon();
                    self.save_plugin_holders_soon();
                }
            }
        }
    }

    async fn sign_in_changed(&mut self) {
        let is_signed_in = self.auth.is_signed_in();
        if is_signed_in == self.is_signed_in {
            return;
        }
        self.is_signed_in = is_signed_in;
        if !is_signed_in {
            self.signed_out().await;
            return;
        }
        let (files, auth) = (self.files.clone(), Arc::clone(&self.auth));
        self.saved = tokio::task::spawn_blocking(move || files.load(&auth))
            .await
            .unwrap_or_default();
        self.saved.prune(Timestamp::now());
        self.copies_signed_in();
        self.next_list = Some(Instant::now());
        self.sending.reset();
        self.reconcile();
    }

    /// Nobody is signed in to Claude Manager any more: everything stops and is forgotten.
    /// Linux that still holds the hook loses it at its next start.
    async fn signed_out(&mut self) {
        let seats = std::mem::take(&mut self.saved.accounts).into_iter();
        let desktops = std::mem::take(&mut self.saved.desktops).into_iter();
        let hooked: Vec<(InstanceId, bool)> = seats
            .map(|(id, seat)| (id, seat.has_hook))
            .chain(desktops.map(|(id, seat)| (id, seat.has_hook)))
            .collect();
        self.saved = Saved::default();
        self.copies_signed_in();
        self.plans = Plans::default();
        self.versions = Versions::default();
        self.reminders = reminder::ReminderLoop::default();
        self.mailboxes = None;
        self.daemon.monitoring.listed(None);
        self.next_list = None;
        self.is_dirty = false;
        for (id, has_hook) in hooked {
            if has_hook || self.is_running(id) {
                self.cleanup.insert(id);
                self.is_cleanup_dirty = true;
            }
        }
        let grace = self.intervals.hook_grace;
        for live in self.accounts.values_mut() {
            live.guest = None;
            live.tracker = Tracker::new(grace);
            live.owners = Owners::default();
            live.running_since = None;
            live.refused = None;
            live.is_signed_out_in_linux = false;
        }
        self.plugins_signed_out();
        // A write still under way would put the state back.
        if let Some(saving) = self.saving.take() {
            let _ = saving.await;
        }
        self.files.remove_state();
        self.reconcile();
    }

    /// Looks at every account again, as after missed events or a new list.
    fn reconcile(&mut self) {
        let known = self.look_again();
        let gone: Vec<InstanceId> = self
            .saved
            .accounts
            .keys()
            .chain(self.saved.desktops.keys())
            .chain(self.cleanup.iter())
            .chain(self.saved.latest.keys())
            .chain(self.saved.signed_in.keys())
            .filter(|id| !known.contains(id))
            .copied()
            .collect();
        for id in gone {
            self.forget(id);
        }
    }

    /// Evaluates every account the registry has; returns their ids.
    fn look_again(&mut self) -> HashSet<InstanceId> {
        let handles = self.daemon.instances.all_with_ids();
        let known: HashSet<InstanceId> = handles.iter().map(|(id, _)| *id).collect();
        for (id, handle) in handles {
            let status = handle.status();
            self.evaluate(id, &status);
        }
        self.is_after_crash = false;
        known
    }

    fn daemon_event(&mut self, event: Event) {
        match event {
            Event::InstanceStatus(change) => self.evaluate(change.instance, &change.status),
            Event::InstanceRemoved(removed) => self.forget(removed.id),
            Event::SessionOpened(info) if info.kind == SessionKind::Claude => {
                self.opening.insert(info.id, info);
                self.sessions_placed();
            }
            Event::SessionClosed(closed) => {
                self.opening.remove(&closed.session);
                if let Some(live) = self.accounts.get_mut(&closed.instance) {
                    live.tracker.terminal_closed(closed.session, Instant::now());
                }
            }
            _ => {}
        }
    }

    /// Takes on the sessions whose place is known by now. One in Claude Code's second place works
    /// with another sign-in than the seat's: never the seat's terminal (its lines say whose it is).
    fn sessions_placed(&mut self) {
        let places = Arc::clone(&self.daemon.engine_places);
        let placed: Vec<SessionInfo> = self
            .opening
            .extract_if(|id, _| places.is_second(*id).is_some())
            .map(|(_, info)| info)
            .collect();
        for info in placed {
            // With Claude Desktop's sign-in alone, `claude` in a terminal is not signed in and may
            // never start a session.
            if places.is_second(info.id) == Some(false)
                && self.saved.accounts.contains_key(&info.instance)
                && !self.is_signed_in_from_desktop(info.instance)
                && let Some(live) = self.accounts.get_mut(&info.instance)
                && live.guest.is_some()
            {
                live.tracker
                    .terminal_opened(info.id, &info.cwd, Instant::now());
            }
        }
    }

    /// Brings an account in line with its status, the sign-in and the list.
    fn evaluate(&mut self, id: InstanceId, status: &InstanceStatus) {
        let grace = self.intervals.hook_grace;
        let observed = status.signed_in_as.as_deref().map(list::normalize);
        let has_claude = self.has_claude(id);
        self.copies_seen(id);
        let live = self.accounts.entry(id).or_insert_with(|| Live::new(grace));
        let previous = live.signed_in.replace(observed.clone());
        if previous.as_ref() != Some(&observed) {
            live.refused = None;
        }
        let refused = live.refused.clone();
        if self.is_signed_in && !has_claude {
            // Nobody is signed in to Claude there any more, whatever its files still say.
            self.signed_out_of_claude(id);
        } else if self.is_signed_in {
            if let Some(seat) = self.saved.accounts.get(&id) {
                match &observed {
                    Some(now) if *now != seat.email => self.signed_out_of_claude(id),
                    // Signed out if Linux's own check agrees; otherwise it checks now.
                    None if previous == Some(Some(seat.email.clone())) => {
                        if live.is_signed_out_in_linux {
                            self.signed_out_of_claude(id);
                        } else if let Some(guest) = &live.guest {
                            guest.check_now();
                        }
                    }
                    _ => {}
                }
            }
            if let Some(mailboxes) = &self.mailboxes {
                let candidate = observed
                    .filter(|email| refused.as_ref() != Some(email))
                    .or_else(|| self.saved.accounts.get(&id).map(|seat| seat.email.clone()));
                let found = candidate.and_then(|email| mailboxes.find(&email));
                match (self.saved.accounts.contains_key(&id), found) {
                    (false, Some(email)) => self.begin(id, email),
                    (true, None) => self.stop_monitoring(id, false),
                    _ => {}
                }
            }
        }
        self.evaluate_desktop(id);
        if self.saved.accounts.contains_key(&id) {
            self.follow_linux(id, status);
        } else if self.saved.desktops.contains_key(&id) {
            self.follow_desktop_linux(id, status);
        } else if self.cleanup.contains(&id) && status.state == InstanceState::Running {
            self.start_cleaning(id);
        }
        if self.daemon.auth.copies().is_blocked(id) && status.state.is_active() {
            self.carry_out_copies();
        }
        self.show(id);
        self.plugins_follow(id, status);
        self.manage_proxy(id);
    }

    fn begin(&mut self, id: InstanceId, email: String) {
        tracing::info!(instance = %id, "the account's Claude seat is team-managed; reporting its use");
        let hooked = self.end_desktop(id);
        self.saved.accounts.insert(
            id,
            Seat {
                email,
                linux: Linux::Down,
                has_hook: hooked.as_ref().is_some_and(|seat| seat.has_hook),
                installed: hooked.and_then(|seat| seat.installed),
            },
        );
        if self.cleanup.remove(&id) {
            self.is_cleanup_dirty = true;
        }
        self.is_dirty = true;
    }

    /// Stops monitoring the account. Unless it signed out of the seat, its unsent events go
    /// too: the address is no longer listed.
    fn stop_monitoring(&mut self, id: InstanceId, keeps_events: bool) {
        let Some(seat) = self.saved.accounts.remove(&id) else {
            return;
        };
        tracing::info!(instance = %id, "the account's Claude seat is no longer reported");
        if let Some(live) = self.accounts.get_mut(&id) {
            live.guest = None;
            live.tracker = Tracker::new(self.intervals.hook_grace);
            live.owners = Owners::default();
            live.running_since = None;
            live.is_signed_out_in_linux = false;
        }
        let is_shared = self
            .saved
            .accounts
            .values()
            .any(|other| other.email == seat.email);
        if !keeps_events && !is_shared {
            self.saved.keep_listed(|email| email != seat.email);
        }
        if !is_shared {
            self.saved.forget_renewal(&seat.email);
        }
        let is_running = self.is_running(id);
        if seat.has_hook || is_running {
            self.cleanup.insert(id);
            self.is_cleanup_dirty = true;
            if is_running {
                self.start_cleaning(id);
            }
        }
        self.is_dirty = true;
        if let Some(status) = self.daemon.instances.get(id).map(|handle| handle.status()) {
            self.plugins_follow(id, &status);
        }
    }

    /// The account's Linux is no longer signed in to the seat: its sessions end, that is
    /// reported, and monitoring stops.
    fn signed_out_of_claude(&mut self, id: InstanceId) {
        if !self.saved.accounts.contains_key(&id) {
            return;
        }
        let Some(live) = self.accounts.get_mut(&id) else {
            return;
        };
        let mut reports = live.tracker.end_all(wall_ms(), Instant::now());
        reports.push(Report::new(EventType::ClaudeSignedOut));
        for report in reports {
            self.report(id, report);
        }
        self.stop_monitoring(id, true);
    }

    /// Reports Linux going up and down, and keeps the hook's task running while it is up.
    fn follow_linux(&mut self, id: InstanceId, status: &InstanceStatus) {
        let Some(seat) = self.saved.accounts.get(&id) else {
            return;
        };
        let previous = seat.linux;
        let grace = self.intervals.hook_grace;
        let live = self.accounts.entry(id).or_insert_with(|| Live::new(grace));
        match &status.state {
            InstanceState::Running => {
                if previous != Linux::Up || live.running_since.is_none() {
                    live.running_since = Some(status.since);
                }
            }
            InstanceState::Failed { .. } | InstanceState::Stopped => {
                live.guest = None;
                live.running_since = None;
            }
            InstanceState::Starting { .. }
            | InstanceState::Stopping
            | InstanceState::Moving { .. }
            | InstanceState::Deleting => {}
        }
        let (next, reports) =
            linux_reports(previous, status, self.is_after_crash, &mut live.tracker);
        let is_up = next == Linux::Up;
        if next != previous
            && let Some(seat) = self.saved.accounts.get_mut(&id)
        {
            seat.linux = next;
            self.is_dirty = true;
        }
        for report in reports {
            self.report(id, report);
        }
        if is_up {
            self.start_guest(id);
        }
    }

    /// Follows the hook in the account's Linux, once removing an earlier seat's is done.
    fn start_guest(&mut self, id: InstanceId) {
        let Some(account) = self
            .daemon
            .instances
            .get(id)
            .and_then(|handle| handle.account().cloned())
        else {
            return;
        };
        let (Some(live), Some((has_hook, installed))) =
            (self.accounts.get_mut(&id), self.saved.hook(id))
        else {
            return;
        };
        if live.guest.is_some() || live.is_cleaning {
            return;
        }
        self.generation += 1;
        live.guest = Some(guest::spawn(GuestStart {
            instance: id,
            generation: self.generation,
            account,
            has_hook: *has_hook,
            installed: installed.clone(),
            verify: self.intervals.verify,
            turn: Arc::clone(&live.turn),
            messages: self.guests.clone(),
        }));
    }

    fn guest(&mut self, message: GuestMessage) {
        let id = message.instance;
        let Some(live) = self.accounts.get_mut(&id) else {
            return;
        };
        if live.guest.as_ref().map(|task| task.generation) != Some(message.generation) {
            return;
        }
        if !self.saved.is_reported(id) {
            return;
        }
        let seat = self.saved.accounts.get(&id).map(|seat| seat.email.clone());
        match message.news {
            GuestNews::Output(FollowOutput::Line {
                line: Some(line), ..
            }) => self.hook_line(id, &line),
            GuestNews::Output(_) => {}
            GuestNews::Altered => {
                if let Some(report) = live.tracker.interrupted(None) {
                    self.report(id, report);
                }
            }
            GuestNews::Installed {
                version,
                was_altered,
            } => {
                if let Some((has_hook, installed)) = self.saved.hook(id)
                    && (!*has_hook || installed.as_ref() != Some(&version))
                {
                    *has_hook = true;
                    *installed = Some(version);
                    self.is_dirty = true;
                }
                if was_altered && let Some(report) = live.tracker.resumed() {
                    self.report(id, report);
                }
            }
            GuestNews::SignIn(sign_in) if seat.is_none() => self.desktop_sign_in(id, &sign_in),
            GuestNews::SignIn(ClaudeSignIn::SignedIn { email })
                if Some(list::normalize(&email)) == seat =>
            {
                live.is_signed_out_in_linux = false;
            }
            GuestNews::SignIn(ClaudeSignIn::SignedIn { .. }) => {
                live.refused = seat;
                self.signed_out_of_claude(id);
                self.refresh_signed_in(id);
            }
            // A sign-out counts once the status agrees: the file may just be being replaced.
            GuestNews::SignIn(ClaudeSignIn::SignedOut) => {
                if status_names_nobody(&self.daemon, id) {
                    self.signed_out_of_claude(id);
                } else {
                    live.is_signed_out_in_linux = true;
                    self.refresh_signed_in(id);
                }
            }
            GuestNews::SignIn(ClaudeSignIn::Unknown) => {}
        }
    }

    /// Has the account's status read who Linux is signed in as again.
    fn refresh_signed_in(&self, id: InstanceId) {
        if let Some(Some(account)) = self
            .daemon
            .instances
            .get(id)
            .map(|handle| handle.account().cloned())
        {
            account.refresh_signed_in(1);
        }
    }

    fn start_cleaning(&mut self, id: InstanceId) {
        let Some(account) = self
            .daemon
            .instances
            .get(id)
            .and_then(|handle| handle.account().cloned())
        else {
            return;
        };
        let grace = self.intervals.hook_grace;
        let live = self.accounts.entry(id).or_insert_with(|| Live::new(grace));
        if live.is_cleaning {
            return;
        }
        live.is_cleaning = true;
        let (done, turn) = (self.done.clone(), Arc::clone(&live.turn));
        tokio::spawn(async move {
            // After a check or install of the hook under way, never alongside it.
            let _turn = turn.lock().await;
            let result = account.remove_monitor_hooks().await;
            if let Err(error) = &result {
                tracing::warn!(instance = %id, code = %error.code, "could not remove the monitoring hook");
            }
            let _ = done.send(Done::Cleaned {
                instance: id,
                is_removed: result.is_ok(),
            });
        });
    }

    fn forget(&mut self, id: InstanceId) {
        self.copies_forget(id);
        self.plugins_forget(id);
        self.proxies.forget(id);
        self.reminders.forget(id);
        self.accounts.remove(&id);
        let was_reported = self.saved.is_reported(id);
        let seat = self.saved.accounts.remove(&id);
        self.saved.desktops.remove(&id);
        if let Some(seat) = seat
            && !self
                .saved
                .accounts
                .values()
                .any(|other| other.email == seat.email)
        {
            self.saved.forget_renewal(&seat.email);
        }
        let had_events = self.saved.latest.remove(&id).is_some();
        if was_reported || had_events {
            self.is_dirty = true;
        }
        if self.cleanup.remove(&id) {
            self.is_cleanup_dirty = true;
        }
    }

    /// Tells the account's status whether it is monitored, whether its seat is due for
    /// renewal and what holds for copying it, when that changed.
    fn show(&mut self, id: InstanceId) {
        self.daemon.monitoring.evaluated(id);
        let seat = self.saved.accounts.get(&id);
        let is_shown = (seat.is_some(), self.saved.desktops.contains_key(&id));
        let renewal = seat.and_then(|seat| {
            let due = self.saved.renewals.get(&seat.email)?;
            Some(renewals::status(
                &seat.email,
                due,
                self.saved.reminder.as_ref(),
            ))
        });
        self.show_copy(id);
        let Some(live) = self.accounts.get_mut(&id) else {
            return;
        };
        let handle = self.daemon.instances.get(id);
        if live.is_shown != is_shown {
            live.is_shown = is_shown;
            if let Some(handle) = &handle {
                handle.set_monitored(is_shown.0, is_shown.1);
            }
        }
        if live.renewal != renewal {
            live.renewal.clone_from(&renewal);
            if let Some(handle) = &handle {
                handle.set_renewal(renewal);
            }
        }
        self.mirror_reminder(id);
    }

    /// The server said which seats are due for renewal: every account shows what it now is.
    fn renewals(&mut self, present: &[String], renewals: Renewals) {
        if !self.saved.renewed(present, renewals) {
            return;
        }
        self.is_dirty = true;
        let ids: Vec<InstanceId> = self.accounts.keys().copied().collect();
        for id in ids {
            self.show(id);
        }
    }

    fn is_signed_in_from_desktop(&self, id: InstanceId) -> bool {
        self.daemon
            .instances
            .get(id)
            .is_some_and(|handle| handle.with_status(|status| status.signed_in_from_desktop))
    }

    /// One that is no more counts as before: it has nothing to end.
    fn has_claude(&self, id: InstanceId) -> bool {
        let handle = self.daemon.instances.get(id);
        handle.is_none_or(|handle| handle.has(Provider::Claude))
    }

    fn is_running(&self, id: InstanceId) -> bool {
        self.daemon.instances.get(id).is_some_and(|handle| {
            handle.with_status(|status| status.state == InstanceState::Running)
        })
    }

    fn list(&mut self) {
        self.next_list = None;
        if self.is_listing || !self.is_signed_in {
            return;
        }
        self.is_listing = true;
        let (auth, done, floor) = (
            Arc::clone(&self.auth),
            self.done.clone(),
            self.intervals.refresh_floor,
        );
        tokio::spawn(async move {
            let call = Call::get(list::PATH).limit(list::MAX_ANSWER);
            let result = auth.authed::<ListAnswer>(call).await.and_then(|answer| {
                let keys = auth.server_keys().cloned().unwrap_or_default();
                Mailboxes::parse(answer, floor, &keys).map_err(|error| {
                    tracing::warn!(%error, "the server's list of team-managed seats is malformed");
                    ApiError::internal("the list of team-managed seats is malformed")
                })
            });
            let _ = done.send(Done::Listed(result));
        });
    }

    fn send(&mut self) {
        if !self.is_signed_in || self.mailboxes.is_none() {
            return;
        }
        let present = self.present();
        let sends_usage = self.sending.sends_usage();
        let is_due = self.sending.is_due(
            Instant::now(),
            self.saved.is_waiting(sends_usage),
            !present.is_empty(),
            self.intervals.heartbeat,
        );
        if !is_due {
            return;
        }
        let readings = self.saved.usage.iter().filter(|_| sends_usage);
        let known = plans::known(&self.daemon, &self.saved.accounts);
        let due = self.plans.due(&known, Instant::now());
        let versions = if self.sending.sends_claude() {
            self.versions.due(&known, Instant::now())
        } else {
            Vec::new()
        };
        let batch = if self.sending.sends_category() {
            event::batch(&present, &due, &versions, &self.saved.outbox, readings)
        } else {
            let waiting = self.saved.outbox.iter().take(event::MAX_EVENTS);
            let bare: Vec<WireEvent> = waiting.map(WireEvent::without_category).collect();
            event::batch(&present, &due, &versions, &bare, readings)
        };
        let carried = Carried::of(&batch);
        self.sending.begin();
        let (auth, done) = (Arc::clone(&self.auth), self.done.clone());
        tokio::spawn(async move {
            // The answer may hold the company's proxies: its bytes are wiped once read.
            let answer = auth
                .authed_bytes(Call::post(event::PATH, &batch.body))
                .await
                .map(zeroize::Zeroizing::new);
            let (result, offers, renewals) = match answer {
                Ok(bytes) => (
                    event::answer(&bytes),
                    super::offers::offers(&bytes),
                    renewals::renewals(&bytes),
                ),
                Err(error) => (Err(error), Vec::new(), None),
            };
            let _ = done.send(Done::Sent {
                carried,
                ids: batch.ids,
                usage: batch.usage,
                present: batch.present,
                plans: batch.plans,
                claude: batch.claude,
                result,
                offers,
                renewals,
            });
        });
    }

    fn finished(&mut self, done: Done) {
        match done {
            Done::Listed(result) => {
                self.is_listing = false;
                if !self.is_signed_in {
                    return;
                }
                let floor = self.intervals.refresh_floor;
                match result {
                    Ok(mailboxes) => {
                        self.next_list = Some(Instant::now() + mailboxes.refresh);
                        self.listed(mailboxes);
                    }
                    Err(error) if error.code == ErrorCode::NotFound => {
                        self.next_list = Some(Instant::now() + NO_LIST_REFRESH);
                        self.listed(Mailboxes::none(floor));
                    }
                    Err(error) => {
                        tracing::debug!(code = %error.code, "could not get the list of team-managed seats");
                        self.next_list = Some(Instant::now() + self.retry);
                    }
                }
            }
            Done::Sent {
                carried,
                ids,
                usage,
                present,
                plans,
                claude,
                result,
                offers,
                renewals,
            } => {
                let is_delivered =
                    self.sending
                        .answered(&result, carried, Instant::now(), self.intervals.send);
                if is_delivered {
                    self.sent(&ids, &usage);
                    if self.is_signed_in {
                        self.plans.taken(&plans, Instant::now());
                        self.versions.taken(&claude, Instant::now());
                    }
                }
                if result.is_ok()
                    && self.is_signed_in
                    && let Some(renewals) = renewals
                {
                    self.renewals(&present, renewals);
                }
                self.proxy_offers(offers);
            }
            Done::Managed { instance, is_done } => {
                self.proxies.finished_managing(instance, is_done);
            }
            Done::Offered { email } => self.proxies.finished_offer(&email),
            Done::Reminded { instance, written } => self.reminded(instance, written),
            Done::CopiesCarriedOut { is_saved } => self.copies_carried_out(is_saved),
            Done::Cleaned {
                instance,
                is_removed,
            } => {
                if let Some(live) = self.accounts.get_mut(&instance) {
                    live.is_cleaning = false;
                }
                if is_removed && !self.saved.is_reported(instance) && self.cleanup.remove(&instance)
                {
                    self.is_cleanup_dirty = true;
                }
                // A seat that began meanwhile (the Linux signed in to another listed one)
                // waited for the old hook to go.
                if self.saved.is_reported(instance) && self.is_running(instance) {
                    self.start_guest(instance);
                }
            }
        }
    }

    fn sent(&mut self, ids: &[Uuid], usage: &[Uuid]) {
        if !ids.is_empty() || !usage.is_empty() {
            self.saved.remove_sent(ids, usage);
            self.is_dirty = true;
        }
    }

    /// A list arrived: seats no longer on it stop being monitored and their events go.
    fn listed(&mut self, mailboxes: Mailboxes) {
        self.is_dirty |= self
            .saved
            .keep_listed(|email| mailboxes.find(email).is_some());
        self.copies_listed(&mailboxes);
        self.daemon.monitoring.listed(Some(mailboxes.clone()));
        self.mailboxes = Some(mailboxes);
        self.plugins_listed();
        self.reconcile();
        self.adjust_all_plugins();
    }

    /// Hooks that stayed silent, closed terminals, events grown too old.
    fn tick(&mut self) {
        let now = Instant::now();
        let mut reports = Vec::new();
        for id in self.saved.accounts.keys().chain(self.saved.desktops.keys()) {
            let Some(handle) = self.daemon.instances.get(*id) else {
                continue;
            };
            let (is_running, is_setting_up) = handle.with_status(|status| {
                (
                    status.state == InstanceState::Running,
                    matches!(
                        status.setup,
                        Some(SetupState::Pending | SetupState::Running { .. })
                    ),
                )
            });
            if let Some(live) = self.accounts.get_mut(id)
                && is_running
            {
                reports.extend(
                    live.tracker
                        .tick(now, wall_ms(), is_setting_up)
                        .into_iter()
                        .map(|report| (*id, report)),
                );
            }
        }
        for (id, report) in reports {
            self.report(id, report);
        }
        self.is_dirty |= self.saved.prune(Timestamp::now());
        self.retry_reminders();
        self.retry_copies();
        self.desktops_changed();
    }

    /// Starts writing what changed, off the loop and one write at a time: the cleanup list
    /// at once, the state at most every [`SAVE_EVERY`].
    fn save_soon(&mut self) {
        if self
            .saving
            .as_ref()
            .is_some_and(|saving| !saving.is_finished())
        {
            return;
        }
        let now = Instant::now();
        let is_state_due = self.is_dirty
            && self.is_signed_in
            && self
                .last_saved
                .is_none_or(|saved| now >= saved + SAVE_EVERY);
        if !is_state_due && !self.is_cleanup_dirty {
            return;
        }
        let (saved, cleanup) = self.changes(is_state_due);
        if saved.is_some() {
            self.last_saved = Some(now);
        }
        let store = saved::store(self.files.clone(), Arc::clone(&self.auth), saved, cleanup);
        self.saving = Some(tokio::spawn(store));
    }

    /// Waits for a write under way, then writes everything that changed.
    async fn save_now(&mut self) {
        if let Some(saving) = self.saving.take() {
            let _ = saving.await;
        }
        let (saved, cleanup) = self.changes(self.is_dirty && self.is_signed_in);
        if saved.is_none() && cleanup.is_none() {
            return;
        }
        if saved.is_some() {
            self.last_saved = Some(Instant::now());
        }
        saved::store(self.files.clone(), Arc::clone(&self.auth), saved, cleanup).await;
    }

    /// What to write: the state when `is_state_due`, the cleanup list when it changed.
    fn changes(&mut self, is_state_due: bool) -> (Option<Saved>, Option<BTreeSet<InstanceId>>) {
        let saved = is_state_due.then(|| self.saved.clone());
        if is_state_due {
            self.is_dirty = false;
        }
        let cleanup = std::mem::take(&mut self.is_cleanup_dirty).then(|| self.cleanup.clone());
        (saved, cleanup)
    }

    /// The accounts stopped (the daemon is on its way out): report it and save. The registry
    /// may be empty by now, which forgets nobody: the seats carry over to the next start.
    async fn settle_now(&mut self) {
        self.look_again();
        self.save_now().await;
        self.save_plugin_holders_now().await;
    }
}

/// What Linux entering `status` means for an account last reported as `previous`: the state
/// to record and the reports, in order. Linux comes up before its sessions are heard from;
/// when it goes, every open session ends first, as of the failure when it failed.
fn linux_reports(
    previous: Linux,
    status: &InstanceStatus,
    is_after_crash: bool,
    tracker: &mut Tracker,
) -> (Linux, Vec<Report>) {
    let mut reports = Vec::new();
    let next = match &status.state {
        InstanceState::Running => {
            if previous != Linux::Up {
                reports.push(Report::new(EventType::VmStarted));
            }
            Linux::Up
        }
        InstanceState::Failed { .. } => {
            let ended = tracker.end_all(wall_ms(), Instant::now());
            reports.extend(ended.into_iter().map(|report| report.at(status.since)));
            let failed = Linux::Failed {
                since: status.since,
            };
            if previous != failed {
                reports.push(Report::new(EventType::VmFailed).at(status.since));
            }
            failed
        }
        InstanceState::Stopped => {
            reports.extend(tracker.end_all(wall_ms(), Instant::now()));
            if previous == Linux::Up {
                let kind = if is_after_crash {
                    EventType::VmFailed
                } else {
                    EventType::VmStopped
                };
                reports.push(Report::new(kind));
            }
            Linux::Down
        }
        InstanceState::Starting { .. }
        | InstanceState::Stopping
        | InstanceState::Moving { .. }
        | InstanceState::Deleting => previous,
    };
    (next, reports)
}

fn status_names_nobody(daemon: &Daemon, id: InstanceId) -> bool {
    daemon
        .instances
        .get(id)
        .is_some_and(|handle| handle.with_status(|status| status.signed_in_as.is_none()))
}

/// Now by the wall clock, as Linux's clock times the hook's lines.
fn wall_ms() -> i64 {
    Timestamp::now().as_millisecond()
}

async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

mod copies;
mod desktops;
mod lines;
mod plugins;
mod proxies;
mod reminder;
#[cfg(test)]
mod tests;
