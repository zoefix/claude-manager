//! The one window watching each role: `chatHost.attach` takes over from the one before, which
//! is told `taken_over`; one that falls too far behind is told `lagged`. Either way the program
//! goes on. Between two `claude`s of the daemon's conversation the window waits for the next
//! (`handover.rs`).

use cm_proto::{ApiError, ChatHostDetachReason, ChatHostRole, ChatHostRoleState, ErrorCode};
use jiff::Timestamp;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::host::Host;
use super::lifecycle::gone;
use super::outbox::{Item, Outbox};
use super::roles::{RoleLog, Viewer};
use super::watch::{Replaying, Watching};
use crate::streams::attach::clipboard::ClipboardGate;

impl Host {
    /// Watches `role` again from a replay of what it kept after `after`.
    pub(crate) fn watch(
        &self,
        role: ChatHostRole,
        after: Option<u64>,
        viewer_id: u64,
    ) -> Result<Watching, ApiError> {
        let mut state = self.lock();
        if !state.is_live() {
            return Err(gone(&self.id));
        }
        if state.is_daemons() && role == ChatHostRole::Bridge {
            return Err(ApiError::invalid_request(
                "the daemon runs this chat: only its terminal is watched",
            ));
        }
        // Between two `claude`s of the daemon's conversation the viewer waits for the next.
        let keeps_viewer = role == ChatHostRole::Terminal && state.keeps_terminal_viewer();
        let is_relaunching = keeps_viewer && state.is_relaunching;
        if role == ChatHostRole::Terminal && state.slot(role).is_some() {
            state.take_over_parked();
        }
        let Some(filled) = state.slot(role).as_mut() else {
            return Err(ApiError::new(
                ErrorCode::NotFound,
                "the chat host's role has no session",
            ));
        };
        filled.release_viewer(Item::Detached(ChatHostDetachReason::TakenOver));
        let (outbox, items) = Outbox::new();
        let replay = match &filled.log {
            RoleLog::Terminal(log) => Replaying::Terminal(log.replay(after)),
            RoleLog::Bridge { file, first, next } => Replaying::Bridge {
                file: file.clone(),
                after,
                first: *first,
                until: *next,
            },
            RoleLog::Dropped { .. } => return Err(gone(&self.id)),
        };
        let gate = ClipboardGate::new(filled.clipboard, self.preferences.clone());
        let typed = gate.input();
        let (input, stop) = match &filled.controls {
            Some(controls) => (controls.input.clone(), controls.stop.clone()),
            None => (mpsc::channel(1).0, CancellationToken::new()),
        };
        let viewer = Viewer {
            id: viewer_id,
            outbox: outbox.clone(),
            gate,
            is_starter: false,
        };
        let last = match &filled.state {
            ChatHostRoleState::Exited { status } => {
                Some(Item::Exit(status.unwrap_or(cm_proto::ExitStatus::Code(0))))
            }
            ChatHostRoleState::Failed { error } => Some(Item::Error(error.clone())),
            ChatHostRoleState::Starting | ChatHostRoleState::Running => None,
        };
        // The program ended: the replay is followed by how, unless another `claude` follows.
        let parked = match last {
            None => {
                filled.viewer = Some(viewer);
                None
            }
            Some(last) if keeps_viewer => Some((viewer, last)),
            Some(last) => {
                outbox.push(last);
                None
            }
        };
        let watching = Watching {
            role,
            viewer_id,
            items,
            outbox,
            input,
            typed,
            stop,
            is_tty: filled.is_tty,
            accepts_images: filled.accepts_images,
            replay: Some(replay),
        };
        if let Some((viewer, last)) = parked {
            state.park(viewer, last);
        }
        if is_relaunching {
            watching
                .outbox
                .push(Item::Event(cm_proto::StreamEvent::Relaunching {}));
        }
        if role == ChatHostRole::Terminal {
            self.window_attached(&mut state);
        }
        state.terminal_exited_at = None;
        state.touched_at = Timestamp::now();
        state.refresh_idle();
        self.publish(&state);
        Ok(watching)
    }

    /// The viewer went: it detached, its connection closed, or it was let go.
    pub(crate) fn viewer_left(&self, role: ChatHostRole, viewer_id: u64) {
        let mut state = self.lock();
        if role == ChatHostRole::Terminal && state.forget_parked(viewer_id) {
            self.window_left(&mut state);
            state.refresh_idle();
            self.publish(&state);
            return;
        }
        let Some(filled) = state.slot(role).as_mut() else {
            return;
        };
        if filled
            .viewer
            .as_ref()
            .is_none_or(|viewer| viewer.id != viewer_id)
        {
            return;
        }
        if let Some(viewer) = filled.viewer.take() {
            viewer.outbox.queued().close();
        }
        if role == ChatHostRole::Terminal {
            self.window_left(&mut state);
        }
        state.refresh_idle();
        self.publish(&state);
    }

    /// The viewer fell too far behind: it is let go, to attach again with `after`.
    pub(crate) fn lag(&self, role: ChatHostRole, generation: u64, viewer_id: u64) {
        let mut state = self.lock();
        let Some(filled) = state.session(role, generation) else {
            return;
        };
        if filled
            .viewer
            .as_ref()
            .is_none_or(|viewer| viewer.id != viewer_id)
        {
            return;
        }
        tracing::debug!(host = %self.id, ?role, "a viewer fell behind");
        filled.release_viewer(Item::Detached(ChatHostDetachReason::Lagged));
        if role == ChatHostRole::Terminal {
            state.window_will_return();
        }
        state.refresh_idle();
        self.publish(&state);
    }
}
