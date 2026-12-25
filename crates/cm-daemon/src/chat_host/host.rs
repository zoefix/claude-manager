//! One held chat tab: its record, its two roles, and what decides when it ends. Everything
//! that changes is behind one lock, held only briefly and never across an await.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use cm_model::{ChatEngine, InstanceId, Preferences, Provider};
use cm_proto::chat::ChatRef;
use cm_proto::{
    ChatHost, ChatHostEndedBy, ChatHostRecovery, ChatHostRole, ChatHostState, ChatRecord,
    ChatRecoveryState, Event,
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
    /// Nothing was ever sent in that conversation, a new one, and no message waits in it.
    pub(crate) is_blank: bool,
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
    /// A plugin whose program runs started what runs here, and the person has not taken it over.
    pub(crate) runs_for_plugin: bool,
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

    /// Whether the host is on its way out: removed, or its programs told to end and not all of
    /// them gone. What its conversation took in now would go with it. One that ended is not: it
    /// stays to be read.
    pub(crate) fn is_leaving(&self) -> bool {
        self.is_removed || (self.ended.is_none() && self.ending.is_some())
    }

    /// Whether the daemon takes its conversation up again after a break and it is not back yet.
    /// Nobody asked for that: it starts no account that somebody stopped meanwhile.
    pub(crate) fn is_rebuilding(&self) -> bool {
        self.recovery
            .as_ref()
            .is_some_and(|recovery| recovery.state == ChatRecoveryState::Rebuilding)
    }

    /// Whether a window ended its `claude`, which has yet to go.
    pub(crate) fn is_claude_closing(&self) -> bool {
        self.is_closed && self.terminal.as_ref().is_some_and(Role::is_active)
    }

    /// Whether the app's record says that its tab closed (`isClosing`, `terminal/hostEnd.ts`):
    /// the app ends the host once the tab's worktree is removed or let go, which still goes
    /// through the conversation.
    pub(crate) fn is_tab_closing(&self) -> bool {
        let is_marked = || self.record.0.get("tab")?.get("isClosing")?.as_bool();
        self.is_live() && is_marked() == Some(true)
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

    /// Whether conversation `session` is the one that runs here, or ran last, on either engine.
    pub(crate) fn is_of(&self, session: &str) -> bool {
        let daemons = self.chat.as_ref().map(|chat| chat.session.as_str());
        daemons == Some(session) || self.app_session() == Some(session)
    }

    /// Whether the app's own `claude` starts or runs here now.
    pub(crate) fn is_app_terminal_running(&self) -> bool {
        !self.is_daemons() && self.terminal.as_ref().is_some_and(Role::is_active)
    }

    /// Whether a plugin has the conversation, which no tab of the app holds either: it ends with
    /// the plugin's program or by its word (`crate::chat::plugin_chats`), not for being idle.
    fn is_kept_by_plugin(&self) -> bool {
        self.runs_for_plugin && crate::chat::plugin_chats::is_plugins(&self.record)
    }

    /// Takes the record a client wrote, kept as `saved`: a tab takes a plugin's conversation by
    /// it, or gives it back.
    pub(crate) fn take_record(&mut self, saved: Saved) {
        self.record = saved.record;
        self.revision = saved.revision;
        self.touched_at = saved.touched_at;
        self.refresh_idle();
    }

    /// Starts or stops the idle clock as windows and work come and go.
    pub(crate) fn refresh_idle(&mut self) {
        let is_idle = self.is_live()
            && self.ending.is_none()
            && self.holds == 0
            && !self.has_viewer()
            && !self.is_kept_by_plugin()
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
    /// Whom its conversation is with, for good.
    pub(crate) provider: Provider,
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

/// Why a host ended, as its record keeps it: Claude Desktop may not have the conversation any
/// more after a restart, so one that went there ended as any other.
fn kept_end(ended: ChatHostEndedBy) -> Option<ChatHostEndedBy> {
    match ended {
        ChatHostEndedBy::DaemonRestarted => None,
        ChatHostEndedBy::ClaudeDesktop => Some(ChatHostEndedBy::Exited),
        ended => Some(ended),
    }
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
            provider,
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
            is_blank: false,
            chat_viewers: 0,
            holds: 0,
            recovery: None,
            launched: None,
            parked: None,
            is_relaunching: false,
            is_closed: false,
            phone_terminals: Vec::new(),
            fit: Fit::default(),
            runs_for_plugin: false,
        };
        state.refresh_idle();
        Self {
            id,
            instance,
            provider,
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

    /// The same of its bridge. It opens first, so what keeps the account's Linux from starting
    /// ends the conversation before it has a terminal.
    pub(crate) fn bridge_failure(&self) -> Option<cm_proto::ApiError> {
        match &self.lock().bridge.as_ref()?.state {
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

    /// Whether its conversation runs for the plugin that started it: from that start
    /// (`crate::chat::start`) until the person takes it over or it ends (`crate::chat::monitor`).
    pub(crate) fn set_runs_for_plugin(&self, runs: bool) {
        let mut state = self.lock();
        if state.runs_for_plugin == runs {
            return;
        }
        state.runs_for_plugin = runs;
        state.refresh_idle();
        // The supervisor counts from now on, or no longer.
        self.changed.notify_one();
    }

    pub(crate) fn view(&self) -> ChatHost {
        self.view_of(&self.lock())
    }

    pub(crate) fn view_of(&self, state: &HostState) -> ChatHost {
        ChatHost {
            id: self.id.clone(),
            instance: self.instance,
            provider: self.provider,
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
            is_blank: false,
            recovery: state.recovery.clone(),
            phone_terminals: state
                .phone_terminals
                .iter()
                .map(|opening| opening.terminal.clone())
                .collect(),
            terminal_fit: state.terminal_fit(),
            next: None,
        }
    }

    /// Whether it ended with nothing ever sent in its conversation, a new one, nor waiting there.
    pub(crate) fn is_blank(&self) -> bool {
        let state = self.lock();
        state.is_blank && state.ended.is_some()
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
        saved.provider = self.provider;
        saved.revision = state.revision;
        saved.created_at = self.created_at;
        saved.touched_at = state.touched_at;
        saved.ended_at = state.ended_at;
        saved.ended_by = state.ended.and_then(kept_end);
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

#[cfg(test)]
mod tests {
    use cm_proto::{ApiError, ChatHostRole, ChatRecord, ErrorCode};
    use serde_json::json;

    use super::super::lifecycle::Outcome;
    use super::super::tap::fixture;

    #[tokio::test]
    async fn a_bridge_that_did_not_open_says_why_though_there_is_no_terminal() {
        let fixture = fixture::host();
        let host = &fixture.host;
        let bridge = fixture::bridge(host);
        assert_eq!(host.bridge_failure(), None, "it runs");
        let error = ApiError::new(ErrorCode::DiskMissing, "why");
        let failed = Outcome::Failed(error.clone());
        host.session_ended(ChatHostRole::Bridge, bridge, failed, None);
        assert_eq!(host.bridge_failure(), Some(error));
        assert_eq!(host.terminal_failure(), None);
    }

    #[tokio::test]
    async fn a_host_told_to_end_is_leaving_until_its_programs_are_gone() {
        let fixture = fixture::host();
        let host = &fixture.host;
        let claude = fixture::terminal(host, 80, 24);
        assert!(!host.lock().is_leaving(), "it runs");
        host.end_for_desktop();
        assert!(host.lock().is_leaving());
        host.claude_left(claude);
        assert!(!host.lock().is_leaving(), "it ended and stays to be read");
        host.remove();
        assert!(host.lock().is_leaving());
    }

    #[tokio::test]
    async fn a_tab_that_says_it_closes_is_closing_while_its_host_lives() {
        let fixture = fixture::host();
        let host = &fixture.host;
        fixture::terminal(host, 80, 24);
        assert!(!host.lock().is_tab_closing());
        host.lock().record = ChatRecord(json!({"v": 2, "tab": {"id": "t1", "isClosing": true}}));
        assert!(host.lock().is_tab_closing());
        assert!(!host.lock().is_leaving(), "its worktree goes through it");
        host.remove();
        assert!(!host.lock().is_tab_closing());
    }

    #[tokio::test]
    async fn a_claude_its_window_ended_is_closing_until_it_is_gone() {
        let fixture = fixture::host();
        let host = &fixture.host;
        fixture::bridge(host);
        let claude = fixture::terminal(host, 80, 24);
        assert!(!host.lock().is_claude_closing());
        host.close_claude();
        assert!(host.lock().is_claude_closing());
        host.claude_left(claude);
        assert!(!host.lock().is_claude_closing());
    }
}
