//! One held chat tab: its record, its two roles, and what decides when it ends. Everything
//! that changes is behind one lock, held only briefly and never across an await.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use cm_model::{ChatEngine, InstanceId, Preferences};
use cm_proto::chat::ChatRef;
use cm_proto::{
    ChatHost, ChatHostEndedBy, ChatHostRecovery, ChatHostRole, ChatHostState, ChatRecord, Event,
};
use jiff::Timestamp;
use tokio::sync::{Notify, watch};
use tokio::time::Instant;

use super::fit::Fit;
use super::handover::Parked;
use super::images::StoredImage;
use super::roles::Role;
use super::signals::Signals;
use super::sizes::Sizes;
use super::store::Saved;
use super::tap::Tap;
use super::turns::Turns;
use crate::events::EventBus;

pub(crate) struct HostState {
    pub(crate) record: ChatRecord,
    pub(crate) revision: u32,
    pub(crate) touched_at: Timestamp,
    /// When the host ended, kept across restarts.
    pub(crate) ended_at: Option<Timestamp>,
    /// `None` while live.
    pub(crate) ended: Option<ChatHostEndedBy>,
    /// Why the daemon is ending the programs, once it decided to.
    pub(crate) ending: Option<ChatHostEndedBy>,
    /// Gone for good: `chatHost.end`, its account deleted, or kept too long.
    pub(crate) is_removed: bool,
    pub(crate) terminal: Option<Role>,
    pub(crate) bridge: Option<Role>,
    pub(crate) next_generation: u64,
    pub(crate) turns: Turns,
    /// Since when nothing keeps the conversation going: no window, no work.
    pub(crate) idle_since: Option<Instant>,
    /// When `claude` ended with no window watching; the bridge follows after a while.
    pub(crate) terminal_exited_at: Option<Instant>,
    pub(crate) images: Vec<StoredImage>,
    /// Which engine runs the conversation: the daemon's once a runner took the host.
    pub(crate) engine: ChatEngine,
    /// The conversation the daemon runs here, the latest after a `/clear`.
    pub(crate) chat: Option<ChatRef>,
    /// Viewers of the daemon's conversation, who count as watching for the idle rule.
    pub(crate) chat_viewers: usize,
    /// The daemon rebuilds the conversation: the host stays while none of its roles runs.
    pub(crate) holds: usize,
    /// How a rebuild of the daemon's conversation goes, or that it was given up.
    pub(crate) recovery: Option<ChatHostRecovery>,
    /// The session the app's own engine started `claude` to take up (`--resume`,
    /// `--session-id`), known before its plugin names one.
    pub(crate) launched: Option<String>,
    /// The window that watched the terminal of the daemon's conversation, kept past its
    /// `claude` for the one that follows (`handover.rs`).
    pub(crate) parked: Option<Parked>,
    /// The daemon starts the conversation's `claude` again.
    pub(crate) is_relaunching: bool,
    /// The person ended the `claude` of the daemon's conversation from its window (`engine.rs`).
    pub(crate) is_closed: bool,
    /// Paired phones that follow the terminal (`phones.rs`), in the order they opened it.
    pub(crate) phone_terminals: Vec<super::phones::PhoneOpening>,
    /// Whose size the terminal has (`fit.rs`).
    pub(crate) fit: Fit,
}

impl HostState {
    pub(crate) fn slot(&mut self, role: ChatHostRole) -> &mut Option<Role> {
        match role {
            ChatHostRole::Terminal => &mut self.terminal,
            ChatHostRole::Bridge => &mut self.bridge,
        }
    }

    /// The role while `generation` fills it.
    pub(crate) fn session(&mut self, role: ChatHostRole, generation: u64) -> Option<&mut Role> {
        self.slot(role)
            .as_mut()
            .filter(|filled| filled.generation == generation)
    }

    pub(crate) fn roles(&self) -> impl Iterator<Item = &Role> {
        self.terminal.iter().chain(self.bridge.iter())
    }

    pub(crate) fn roles_mut(&mut self) -> impl Iterator<Item = &mut Role> {
        self.terminal.iter_mut().chain(self.bridge.iter_mut())
    }

    pub(crate) fn is_live(&self) -> bool {
        self.ended.is_none() && !self.is_removed
    }

    pub(crate) fn has_viewer(&self) -> bool {
        self.chat_viewers > 0 || self.has_window()
    }

    /// Whether a window of the app watches the terminal.
    pub(crate) fn has_window(&self) -> bool {
        self.parked.is_some() || self.roles().any(|role| role.viewer.is_some())
    }

    pub(crate) fn is_daemons(&self) -> bool {
        self.engine == ChatEngine::Daemon
    }

    /// The session a tab on the app's own engine runs here: its plugin's word, else the one its
    /// `claude` was started to take up.
    pub(crate) fn app_session(&self) -> Option<&str> {
        if self.is_daemons() {
            return None;
        }
        self.turns.session().or(self.launched.as_deref())
    }

    /// Whether the app's own `claude` starts or runs here now.
    pub(crate) fn is_app_terminal_running(&self) -> bool {
        !self.is_daemons() && self.terminal.as_ref().is_some_and(Role::is_active)
    }

    /// Starts or stops the idle clock as windows and work come and go.
    pub(crate) fn refresh_idle(&mut self) {
        let is_idle = self.is_live()
            && self.ending.is_none()
            && self.holds == 0
            && !self.has_viewer()
            && !self.turns.is_busy();
        match (is_idle, self.idle_since) {
            (true, None) => self.idle_since = Some(Instant::now()),
            (false, Some(_)) => self.idle_since = None,
            _ => {}
        }
    }
}

pub(crate) struct Host {
    pub(crate) id: String,
    pub(crate) instance: InstanceId,
    pub(crate) cwd: String,
    pub(crate) app_version: String,
    pub(crate) created_at: Timestamp,
    /// `<data>/chats/<id>`: the record and images.
    pub(crate) folder: PathBuf,
    /// `<run>/chats/<id>`: the bridge's line log.
    pub(crate) run_folder: PathBuf,
    pub(crate) events: EventBus,
    pub(crate) preferences: watch::Receiver<Preferences>,
    state: Mutex<HostState>,
    /// Held while `record.json` is written, so writes land in the order of the changes.
    pub(crate) saving: tokio::sync::Mutex<()>,
    /// Wakes the host's supervisor when something its clocks depend on changed.
    pub(crate) changed: Notify,
    /// What the daemon's runner of the conversation follows.
    pub(crate) tap: Tap,
    /// The usage and the work it tells the rest of the daemon of.
    pub(crate) signals: Signals,
    /// The terminal's size as its window and the phones ask for it (`sizes.rs`).
    pub(crate) sizes: Sizes,
    /// Its `claude` works with the account's second sign-in (`docs/engines.md`), whose usage is
    /// not what the account's readings say.
    is_second_sign_in: std::sync::atomic::AtomicBool,
}

/// Where a host's files are, and what it tells.
pub(crate) struct Surroundings {
    pub(crate) folder: PathBuf,
    pub(crate) run_folder: PathBuf,
    pub(crate) events: EventBus,
    pub(crate) preferences: watch::Receiver<Preferences>,
    pub(crate) signals: Signals,
}

impl Host {
    pub(crate) fn new(
        saved: Saved,
        ended: Option<ChatHostEndedBy>,
        images: Vec<StoredImage>,
        surroundings: Surroundings,
    ) -> Self {
        let Saved {
            id,
            instance,
            cwd,
            app_version,
            record,
            revision,
            created_at,
            touched_at,
            ended_at,
            engine,
            chat,
            ..
        } = saved;
        let ended_at = ended_at.or_else(|| ended.map(|_| Timestamp::now()));
        let mut state = HostState {
            record,
            revision,
            touched_at,
            ended_at,
            ended,
            ending: None,
            is_removed: false,
            terminal: None,
            bridge: None,
            next_generation: 1,
            turns: Turns::default(),
            idle_since: None,
            terminal_exited_at: None,
            images,
            engine,
            chat,
            chat_viewers: 0,
            holds: 0,
            recovery: None,
            launched: None,
            parked: None,
            is_relaunching: false,
            is_closed: false,
            phone_terminals: Vec::new(),
            fit: Fit::default(),
        };
        state.refresh_idle();
        Self {
            id,
            instance,
            cwd,
            app_version,
            created_at,
            folder: surroundings.folder,
            run_folder: surroundings.run_folder,
            events: surroundings.events,
            preferences: surroundings.preferences,
            state: Mutex::new(state),
            saving: tokio::sync::Mutex::new(()),
            changed: Notify::new(),
            tap: Tap::default(),
            signals: surroundings.signals,
            sizes: Sizes::default(),
            is_second_sign_in: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// Why its terminal's program could not start, or broke.
    pub(crate) fn terminal_failure(&self) -> Option<cm_proto::ApiError> {
        match &self.lock().terminal.as_ref()?.state {
            cm_proto::ChatHostRoleState::Failed { error } => Some(error.clone()),
            _ => None,
        }
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, HostState> {
        // Every change leaves the state whole before anything could panic.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn set_second_sign_in(&self, is_second: bool) {
        self.is_second_sign_in
            .store(is_second, std::sync::atomic::Ordering::Release);
    }

    pub(crate) fn is_second_sign_in(&self) -> bool {
        self.is_second_sign_in
            .load(std::sync::atomic::Ordering::Acquire)
    }

    pub(crate) fn view(&self) -> ChatHost {
        self.view_of(&self.lock())
    }

    pub(crate) fn view_of(&self, state: &HostState) -> ChatHost {
        ChatHost {
            id: self.id.clone(),
            instance: self.instance,
            cwd: self.cwd.clone(),
            record: state.record.clone(),
            revision: state.revision,
            app_version: self.app_version.clone(),
            state: state
                .ended
                .map_or(ChatHostState::Live, |ended_by| ChatHostState::Ended {
                    ended_by,
                }),
            terminal: state.terminal.as_ref().map(Role::status),
            bridge: state.bridge.as_ref().map(Role::status),
            engine: state.engine,
            chat: state.chat.clone(),
            recovery: state.recovery.clone(),
            phone_terminals: state
                .phone_terminals
                .iter()
                .map(|opening| opening.terminal.clone())
                .collect(),
            terminal_fit: state.terminal_fit(),
        }
    }

    /// What `record.json` should hold now.
    pub(crate) fn saved(&self, state: &HostState) -> Saved {
        let mut saved = Saved::new(
            self.id.clone(),
            self.instance,
            self.cwd.clone(),
            self.app_version.clone(),
            state.record.clone(),
        );
        saved.revision = state.revision;
        saved.created_at = self.created_at;
        saved.touched_at = state.touched_at;
        saved.ended_at = state.ended_at;
        saved.engine = state.engine;
        saved.chat.clone_from(&state.chat);
        saved
    }

    /// Since when nobody had a use for an ended host.
    pub(crate) fn unused_since(state: &HostState) -> Option<Timestamp> {
        state.ended?;
        Some(
            state
                .ended_at
                .map_or(state.touched_at, |ended_at| ended_at.max(state.touched_at)),
        )
    }

    /// Tells clients the host changed, and its supervisor to look again.
    pub(crate) fn publish(&self, state: &HostState) {
        self.changed.notify_one();
        if !state.is_removed && !super::team_owned::is_teams(&state.record) {
            self.events
                .publish(Event::ChatHostChanged(Box::new(self.view_of(state))));
        }
    }
}
