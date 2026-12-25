//! How a host's sessions start and end, and the host with them: a role is reserved when its
//! `terminal.attach` arrives, runs once the session is ready, and ends with its program. The
//! host ends when no role starts or runs any more, and what it kept goes with it.

use cm_proto::{
    ApiError, BootPhase, ChatHostDetachReason, ChatHostEndedBy, ChatHostRole, ChatHostRoleState,
    ChatHostWait, ErrorCode, ExitStatus, Notice, NoticeCode, StreamEvent,
};
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::host::{Host, HostState};
use super::outbox::{Item, Outbox};
use super::roles::{BridgeFile, Controls, Role, RoleLog, Viewer};
use super::tap::TapRole;
use super::terminal_log::TerminalLog;
use super::watch::Watching;
use crate::runtime::SessionInput;
use crate::streams::attach::clipboard::ClipboardGate;

/// Input waiting for a session, beyond which a viewer's input waits in its socket.
const INPUT_DEPTH: usize = 64;

/// What fills a role reserved for a new session.
pub(crate) enum NewLog {
    Terminal(Box<TerminalLog>),
    Bridge,
}

pub(crate) struct Reservation {
    pub(crate) role: ChatHostRole,
    pub(crate) log: NewLog,
    pub(crate) clipboard: bool,
    pub(crate) accepts_images: bool,
    /// The client watching from the start; none for a role the daemon opens for itself.
    pub(crate) viewer_id: Option<u64>,
}

/// A reserved role, for the task that opens its session.
pub(crate) struct Reserved {
    pub(crate) generation: u64,
    pub(crate) inputs: mpsc::Receiver<SessionInput>,
    /// Where the session's input goes, in order with every viewer's.
    pub(crate) input: mpsc::Sender<SessionInput>,
    pub(crate) stop: CancellationToken,
    pub(crate) bridge: Option<BridgeFile>,
    pub(crate) watching: Option<Watching>,
}

/// How a session ended.
pub(crate) enum Outcome {
    Exited(ExitStatus),
    Failed(ApiError),
}

impl Host {
    /// Takes `role` for a new session; one still there is stopped and its viewer let go. The
    /// daemon's own conversation opens nothing more once its host is ending: nobody would stop it.
    pub(crate) fn reserve(&self, reservation: Reservation) -> Result<Reserved, ApiError> {
        let mut state = self.lock();
        let is_let_go = state.is_daemons() && state.ending.is_some();
        if !state.is_live() || is_let_go {
            return Err(gone(&self.id));
        }
        let generation = state.next_generation;
        state.next_generation += 1;
        // The daemon's conversation goes on in the new terminal: its window follows.
        let is_handed_over =
            reservation.role == ChatHostRole::Terminal && state.keeps_terminal_viewer();
        let slot = state.slot(reservation.role);
        if let Some(mut previous) = slot.take() {
            previous.stop();
            previous.release_viewer(Item::Detached(if is_handed_over {
                ChatHostDetachReason::Relaunched
            } else {
                ChatHostDetachReason::TakenOver
            }));
            if let Some(file) = previous.log.drop_kept() {
                tokio::task::spawn_blocking(move || file.remove());
            }
        }
        let (input, inputs) = mpsc::channel(INPUT_DEPTH);
        let stop = CancellationToken::new();
        let (log, bridge) = match reservation.log {
            NewLog::Terminal(log) => (RoleLog::Terminal(log), None),
            NewLog::Bridge => {
                let file = BridgeFile::default();
                let log = RoleLog::Bridge {
                    file: file.clone(),
                    first: 1,
                    next: 1,
                };
                (log, Some(file))
            }
        };
        let is_tty = matches!(reservation.role, ChatHostRole::Terminal);
        let tap_next = match &log {
            RoleLog::Terminal(log) => log.next(),
            _ => 1,
        };
        let (viewer, watching) = match reservation.viewer_id {
            Some(viewer_id) => {
                let (outbox, items) = Outbox::new();
                let gate = ClipboardGate::new(reservation.clipboard, self.preferences.clone());
                let watching = Watching {
                    role: reservation.role,
                    viewer_id,
                    items,
                    outbox: outbox.clone(),
                    input: input.clone(),
                    typed: gate.input(),
                    stop: stop.clone(),
                    is_tty,
                    accepts_images: reservation.accepts_images,
                    replay: None,
                };
                let viewer = Viewer {
                    id: viewer_id,
                    outbox,
                    gate,
                    is_starter: true,
                };
                (Some(viewer), Some(watching))
            }
            None => (None, None),
        };
        *slot = Some(Role {
            generation,
            state: ChatHostRoleState::Starting,
            waits_for: None,
            log,
            viewer,
            controls: Some(Controls {
                input: input.clone(),
                stop: stop.clone(),
            }),
            clipboard: reservation.clipboard,
            is_tty,
            accepts_images: reservation.accepts_images,
        });
        if is_handed_over {
            state.hand_over();
        }
        state.terminal_exited_at = None;
        state.refresh_idle();
        self.tap
            .role_reserved(reservation.role, generation, tap_next);
        self.publish(&state);
        Ok(Reserved {
            generation,
            inputs,
            input,
            stop,
            bridge,
            watching,
        })
    }

    /// Tells the window that started a session how the account's start goes.
    pub(crate) fn progress(&self, role: ChatHostRole, generation: u64, phase: BootPhase) {
        let mut state = self.lock();
        if let Some(Viewer {
            outbox,
            is_starter: true,
            ..
        }) = state
            .session(role, generation)
            .and_then(|filled| filled.viewer.as_ref())
        {
            outbox.push(Item::Event(StreamEvent::Progress { phase }));
        }
    }

    /// What the session that starts waits for before its program goes on with its conversation.
    pub(crate) fn waits_for(
        &self,
        role: ChatHostRole,
        generation: u64,
        wait: Option<ChatHostWait>,
    ) {
        let mut state = self.lock();
        let Some(filled) = state
            .session(role, generation)
            .filter(|filled| filled.waits_for != wait)
        else {
            return;
        };
        filled.waits_for = wait;
        self.tap.awaits_records(role, generation, wait.is_some());
        self.publish(&state);
    }

    /// The session runs; false when it was replaced or the host ended meanwhile.
    pub(crate) fn running(&self, role: ChatHostRole, generation: u64) -> bool {
        let mut state = self.lock();
        if !state.is_live() {
            return false;
        }
        let Some(filled) = state.session(role, generation) else {
            return false;
        };
        filled.state = ChatHostRoleState::Running;
        if let Some(viewer) = filled.viewer.as_ref().filter(|viewer| viewer.is_starter) {
            viewer.outbox.push(Item::Event(StreamEvent::Ready {}));
        }
        self.tap.role_state(role, generation, TapRole::Running);
        self.publish(&state);
        true
    }

    /// The session ended; `account` says why when its account stopped. Ends the host when
    /// nothing else runs.
    pub(crate) fn session_ended(
        &self,
        role: ChatHostRole,
        generation: u64,
        outcome: Outcome,
        account: Option<NoticeCode>,
    ) {
        let mut state = self.lock();
        if let Some(code) = account {
            state.ending.get_or_insert(ended_by(code));
        }
        let is_watched = state.has_viewer();
        // A conversation the daemon runs may go on in another `claude`: its window waits.
        let keeps_viewer = role == ChatHostRole::Terminal && state.keeps_terminal_viewer();
        let Some(filled) = state.session(role, generation) else {
            return;
        };
        filled.controls = None;
        let (role_state, last, tapped) = match outcome {
            Outcome::Exited(exit) => {
                let status = account.is_none().then_some(exit);
                (
                    ChatHostRoleState::Exited { status },
                    Item::Exit(exit),
                    TapRole::Exited { status },
                )
            }
            Outcome::Failed(error) => {
                let tapped = TapRole::Failed { code: error.code };
                (
                    ChatHostRoleState::Failed {
                        error: error.clone(),
                    },
                    Item::Error(error),
                    tapped,
                )
            }
        };
        self.tap.role_state(role, generation, tapped);
        filled.state = role_state;
        let kept = match filled.viewer.take() {
            Some(viewer) if keeps_viewer => Some((viewer, last)),
            viewer => {
                filled.viewer = viewer;
                filled.release_viewer(last);
                None
            }
        };
        if let Some((viewer, last)) = kept {
            state.park(viewer, last);
        }
        let is_bridge_running = state.bridge.as_ref().is_some_and(Role::is_active);
        if role == ChatHostRole::Terminal
            && state.ending.is_none()
            && !is_watched
            && is_bridge_running
        {
            state.terminal_exited_at = Some(Instant::now());
        }
        self.settle(&mut state);
        state.refresh_idle();
        self.publish(&state);
    }

    /// Ends the host when no role starts or runs, letting go of what it kept. One whose runner
    /// has a seat stays, as one that ran nothing yet does, until something ends it.
    pub(crate) fn settle(&self, state: &mut HostState) {
        if !state.is_live() || state.holds > 0 || state.roles().any(Role::is_active) {
            return;
        }
        let has_started = state.roles().next().is_some();
        if state.ending.is_none() && (!has_started || self.tap.has_seat()) {
            return;
        }
        state.ended = Some(state.ending.unwrap_or(ChatHostEndedBy::Exited));
        state.ended_at = Some(jiff::Timestamp::now());
        let ended = state.ended;
        self.tap.change(|tap| tap.ended = ended);
        // Its conversation does not come back by itself any more.
        if state.is_rebuilding() {
            state.recovery = None;
        }
        state.terminal_exited_at = None;
        state.idle_since = None;
        state.turns = super::turns::Turns::default();
        let files = self.let_go(state);
        remove_folder(self.run_folder.clone(), files);
    }

    /// Lets every viewer go and drops what the roles kept, giving back the bridge's files.
    fn let_go(&self, state: &mut HostState) -> Vec<BridgeFile> {
        state.let_go_parked();
        state
            .roles_mut()
            .filter_map(|filled| {
                filled.release_viewer(Item::Error(gone(&self.id)));
                filled.log.drop_kept()
            })
            .collect()
    }

    /// The account stopped, for a host none of whose programs run in it to say so: one whose
    /// conversation waits to be taken up again, or a scripted runner's of the `fake` build. It
    /// ends as one whose programs ended with the account does.
    pub(crate) fn account_ended(&self, code: NoticeCode) {
        self.tap.change(|tap| tap.is_account_stopping = true);
        let mut state = self.lock();
        if !state.is_live() {
            return;
        }
        state.tell_parked(&Notice::new(code, Some(self.instance)));
        state.ending.get_or_insert(ended_by(code));
        self.settle(&mut state);
        state.refresh_idle();
        self.publish(&state);
    }

    /// The terminal's program was not started, for such a host.
    #[cfg(all(feature = "fake", unix))]
    pub(crate) fn never_started(&self, error: ApiError) {
        let role = ChatHostRole::Terminal;
        let Ok(size) = super::screen::TerminalSize::try_from(super::DEFAULT_SIZE) else {
            return;
        };
        let reserved = self.reserve(Reservation {
            role,
            log: NewLog::Terminal(Box::new(TerminalLog::new(size))),
            clipboard: false,
            accepts_images: false,
            viewer_id: None,
        });
        if let Ok(reserved) = reserved {
            self.session_ended(role, reserved.generation, Outcome::Failed(error), None);
        }
    }

    /// The idle rule: nobody watched and nothing worked for `limit`, the account's idle time.
    pub(crate) fn end_idle(&self, limit: Duration) {
        let mut state = self.lock();
        let is_due = state
            .idle_since
            .is_some_and(|since| since + limit <= Instant::now());
        if !is_due || !state.is_live() || state.has_viewer() || state.turns.is_busy() {
            return;
        }
        tracing::info!(host = %self.id, instance = %self.instance, "ending an idle chat");
        state.ending.get_or_insert(ChatHostEndedBy::Idle);
        state.roles().for_each(Role::stop);
        self.settle(&mut state);
        state.refresh_idle();
        self.publish(&state);
    }

    /// Ends the conversation for good, its `claude` as one its window ended: whoever watches it
    /// sees it end, and nothing of it is started again.
    pub(crate) fn end_for_desktop(&self) {
        let mut state = self.lock();
        if !state.is_live() {
            return;
        }
        state.is_closed = state.is_daemons();
        state.ending.get_or_insert(ChatHostEndedBy::Exited);
        state.recovery = None;
        state.roles().for_each(Role::stop);
        self.tap.change(|tap| tap.is_ending = true);
        self.settle(&mut state);
        state.refresh_idle();
        self.publish(&state);
    }

    /// Resolves once the host ended: none of its programs runs any more.
    pub(crate) async fn until_ended(&self) {
        let mut tap = self.tap.subscribe();
        let _ = tap
            .wait_for(|tap| tap.ended.is_some() || tap.is_removed)
            .await;
    }

    /// Resolves once its `claude` ended, of a host that was removed too.
    pub(crate) async fn until_claude_ended(&self) {
        let mut tap = self.tap.subscribe();
        let _ = tap
            .wait_for(|tap| tap.terminal.is_none_or(|terminal| terminal.state.is_over()))
            .await;
    }

    /// The `claude` of terminal session `generation` left, for a test that plays no program.
    #[cfg(test)]
    pub(crate) fn claude_left(&self, generation: u64) {
        let exited = Outcome::Exited(ExitStatus::Code(0));
        self.session_ended(ChatHostRole::Terminal, generation, exited, None);
    }

    /// Its conversation went on in the account's Claude Desktop: a host that ended says so.
    pub(crate) fn went_to_desktop(&self) {
        let mut state = self.lock();
        if state.ended.is_none() || state.is_removed {
            return;
        }
        state.ended = Some(ChatHostEndedBy::ClaudeDesktop);
        let ended = state.ended;
        self.tap.change(|tap| tap.ended = ended);
        self.publish(&state);
    }

    /// Its `claude` ended because Claude Code has no record of `session`, the conversation it was
    /// to take up: its terminal says so from now on, as one that could not start.
    pub(crate) fn record_is_gone(&self, session: &str) {
        let mut state = self.lock();
        if state.is_removed {
            return;
        }
        let Some(terminal) = state.terminal.as_mut().filter(|role| !role.is_active()) else {
            return;
        };
        terminal.state = ChatHostRoleState::Failed {
            error: ApiError::not_found("conversation", session),
        };
        self.publish(&state);
    }

    /// `claude` ended and nobody came to look: the bridge has nothing left to do.
    pub(crate) fn close_bridge(&self, grace: Duration) {
        let mut state = self.lock();
        let is_due = state
            .terminal_exited_at
            .is_some_and(|exited| exited + grace <= Instant::now());
        if !is_due {
            return;
        }
        state.terminal_exited_at = None;
        if state.is_live()
            && !state.is_closed
            && !state.has_viewer()
            && let Some(bridge) = &state.bridge
        {
            bridge.stop();
        }
    }

    /// `chatHost.end` and every other removal: stops the programs and lets everything go.
    pub(crate) fn remove(&self) {
        let mut state = self.lock();
        if state.is_removed {
            return;
        }
        state.ending.get_or_insert(ChatHostEndedBy::Exited);
        state.roles().for_each(Role::stop);
        let files = self.let_go(&mut state);
        state.is_removed = true;
        state.idle_since = None;
        state.terminal_exited_at = None;
        remove_folder(self.run_folder.clone(), files);
        self.tap.change(|tap| tap.is_removed = true);
        self.changed.notify_one();
    }
}

/// Removes the bridge's files and the host's folder under `run/`, off the async threads.
fn remove_folder(folder: std::path::PathBuf, files: Vec<BridgeFile>) {
    tokio::task::spawn_blocking(move || {
        for file in files {
            file.remove();
        }
        super::store::remove(&folder);
    });
}

fn ended_by(code: NoticeCode) -> ChatHostEndedBy {
    match code {
        NoticeCode::IdleStopped => ChatHostEndedBy::Idle,
        NoticeCode::DaemonStopping => ChatHostEndedBy::DaemonRestarted,
        _ => ChatHostEndedBy::InstanceStopping,
    }
}

pub(crate) fn gone(id: &str) -> ApiError {
    ApiError::new(ErrorCode::NotFound, "the chat host is not running").with_param("reference", id)
}

#[cfg(test)]
#[path = "lifecycle_tests.rs"]
mod tests;
