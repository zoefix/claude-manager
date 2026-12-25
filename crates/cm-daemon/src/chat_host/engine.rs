//! A host the daemon's own runner takes (stage2.md, 服務與執行者): which conversation it runs,
//! kept in `record.json` so that the tab goes back the same way after a restart, and the chat
//! viewers that count as watching it for the idle rule.

use std::sync::Arc;

use cm_model::ChatEngine;
use cm_proto::chat::ChatRef;

use super::host::Host;
use super::signals::HostSignal;

impl Host {
    /// The daemon's runner takes the host for `chat`: from now on the daemon opens its roles,
    /// and no client does. Refused once a role was started, and for a host that ended. Kept in
    /// `record.json`, so that the tab goes back the same way after a restart.
    pub(crate) fn adopt(self: &Arc<Self>, chat: ChatRef) -> Result<(), cm_proto::ApiError> {
        let mut state = self.lock();
        if !state.is_live() {
            return Err(super::lifecycle::gone(&self.id));
        }
        if state.is_daemons() || state.roles().next().is_some() {
            return Err(cm_proto::ApiError::new(
                cm_proto::ErrorCode::Conflict,
                "the chat host already runs a conversation",
            ));
        }
        state.engine = ChatEngine::Daemon;
        state.chat = Some(chat);
        self.tap.follow();
        self.publish(&state);
        drop(state);
        self.keep();
        Ok(())
    }

    /// The daemon's runner takes the host again after the one before ended under it (stage2.md,
    /// 執行者當掉後的重建): the roles that ran are replaced as the new runner opens its own, and
    /// what the old bridge said of the conversation's work no longer counts.
    pub(crate) fn adopt_again(self: &Arc<Self>, chat: ChatRef) -> Result<(), cm_proto::ApiError> {
        let mut state = self.lock();
        if !state.is_live() || state.ending.is_some() {
            return Err(super::lifecycle::gone(&self.id));
        }
        if !state.is_daemons() {
            return Err(cm_proto::ApiError::invalid_request(
                "the app runs this chat",
            ));
        }
        state.chat = Some(chat);
        state.turns = super::turns::Turns::default();
        state.refresh_idle();
        self.tap.follow();
        self.publish(&state);
        drop(state);
        self.keep();
        Ok(())
    }

    /// Keeps the host from ending while none of its roles runs, for as long as the hold is
    /// kept; none once it ended or is ending.
    pub(crate) fn hold(self: &Arc<Self>) -> Option<HostHold> {
        let mut state = self.lock();
        if !state.is_live() || state.ending.is_some() {
            return None;
        }
        state.holds += 1;
        state.refresh_idle();
        Some(HostHold(Arc::clone(self)))
    }

    /// Whether the host lives and nothing is ending it.
    pub(crate) fn is_steady(&self) -> bool {
        let state = self.lock();
        state.is_live() && state.ending.is_none() && !state.is_closed
    }

    /// A window ends the `claude` of the conversation the daemon runs here (`close`, as a tab
    /// closing with a worktree to remove): it is not started again, and the bridge goes on
    /// answering, for the removal waits for that `claude` to be gone, until the host ends.
    pub(crate) fn close_claude(&self) {
        let mut state = self.lock();
        if state.is_daemons() {
            state.is_closed = true;
        }
    }

    /// Whether a window ended this conversation's `claude` on purpose.
    pub(crate) fn is_closed(&self) -> bool {
        self.lock().is_closed
    }

    /// Stops every program the host runs.
    pub(crate) fn stop_programs(&self) {
        self.lock().roles().for_each(super::roles::Role::stop);
    }

    /// Whether a role starts or runs.
    pub(crate) fn has_programs(&self) -> bool {
        self.lock().roles().any(super::roles::Role::is_active)
    }

    /// Whether its `claude` starts or runs.
    pub(crate) fn has_claude(&self) -> bool {
        let state = self.lock();
        state
            .terminal
            .as_ref()
            .is_some_and(super::roles::Role::is_active)
    }

    /// How a rebuild of the daemon's conversation goes, for the host's view.
    pub(crate) fn set_recovery(&self, recovery: Option<cm_proto::ChatHostRecovery>) {
        let mut state = self.lock();
        if state.recovery != recovery {
            state.recovery = recovery;
            self.publish(&state);
        }
    }

    /// Whether the daemon's engine asks the person about a plan, which no line of the bridge says.
    pub(crate) fn set_plan_open(&self, is_open: bool) {
        let mut state = self.lock();
        if state.turns.set_plan_open(is_open) {
            state.refresh_idle();
            self.signals.send(HostSignal::Work);
            self.changed.notify_one();
        }
    }

    /// The conversation went on under another session id (`/clear`, or a fork's own).
    pub(crate) fn rename_chat(self: &Arc<Self>, chat: ChatRef) {
        let mut state = self.lock();
        if state.is_daemons() && state.chat.as_ref() != Some(&chat) {
            state.chat = Some(chat);
            self.publish(&state);
            drop(state);
            self.keep();
        }
    }

    /// Writes `record.json` as the host stands now, after anything written before.
    fn keep(self: &Arc<Self>) {
        let host = Arc::clone(self);
        tokio::spawn(async move {
            let _saving = host.saving.lock().await;
            let saved = {
                let state = host.lock();
                if state.is_removed {
                    return;
                }
                host.saved(&state)
            };
            let Some(root) = host.folder.parent().map(std::path::Path::to_path_buf) else {
                return;
            };
            let written =
                tokio::task::spawn_blocking(move || super::store::save(&root, &saved)).await;
            if !matches!(written, Ok(Ok(()))) {
                tracing::warn!(host = %host.id, "could not keep which conversation a chat runs");
            }
        });
    }

    /// Counts a viewer of the daemon's conversation for the idle rule while the seat is held.
    pub(crate) fn chat_viewer(self: &Arc<Self>) -> ChatViewerSeat {
        let mut state = self.lock();
        state.chat_viewers += 1;
        state.refresh_idle();
        self.publish(&state);
        ChatViewerSeat(Arc::clone(self))
    }
}

/// Keeps a host from ending while the daemon rebuilds its conversation; once let go, a host
/// none of whose roles runs ends.
pub(crate) struct HostHold(Arc<Host>);

impl Drop for HostHold {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        state.holds = state.holds.saturating_sub(1);
        self.0.settle(&mut state);
        state.refresh_idle();
        self.0.publish(&state);
    }
}

/// A viewer of the daemon's conversation, as long as it is held.
pub(crate) struct ChatViewerSeat(Arc<Host>);

impl Drop for ChatViewerSeat {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        state.chat_viewers = state.chat_viewers.saturating_sub(1);
        state.refresh_idle();
        self.0.publish(&state);
    }
}
