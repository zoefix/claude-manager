//! The terminal of a conversation the daemon runs outlives each `claude` for the window watching
//! it: full access on or off, or a rebuild, starts a new one in the same host
//! (stage2.md, `Relaunch`). When a `claude` ends, its viewer is kept rather than told `exit`; once
//! the next one starts, the viewer is told `detached` (`relaunched`) and attaches to it. When none
//! follows, the host ends, and the viewer hears how the last one ended. While the runner starts
//! a new one, the viewer is told `relaunching`, as is one that attaches meanwhile.

use cm_proto::{ChatHostDetachReason, Notice, StreamEvent};

use super::host::{Host, HostState};
use super::outbox::Item;
use super::roles::Viewer;

/// A terminal viewer kept past its program.
pub(crate) struct Parked {
    pub(crate) viewer: Viewer,
    /// What it is told when no `claude` follows: the last one's exit or failure.
    last: Item,
}

impl HostState {
    /// Whether the terminal's viewer stays past its program: the daemon runs the conversation
    /// and nothing is ending the host.
    pub(crate) fn keeps_terminal_viewer(&self) -> bool {
        self.is_daemons() && self.is_live() && self.ending.is_none()
    }

    /// Keeps `viewer` for the terminal that follows; one kept before is let go.
    pub(crate) fn park(&mut self, viewer: Viewer, last: Item) {
        if let Some(previous) = self.parked.replace(Parked { viewer, last }) {
            previous
                .viewer
                .outbox
                .push(Item::Detached(ChatHostDetachReason::TakenOver));
        }
    }

    /// Lets the kept viewer go for another window's.
    pub(crate) fn take_over_parked(&mut self) {
        if let Some(parked) = self.parked.take() {
            parked
                .viewer
                .outbox
                .push(Item::Detached(ChatHostDetachReason::TakenOver));
        }
    }

    /// A new terminal took the role: the kept viewer goes to watch it.
    pub(crate) fn hand_over(&mut self) {
        self.is_relaunching = false;
        if let Some(parked) = self.parked.take() {
            self.window_will_return();
            parked
                .viewer
                .outbox
                .push(Item::Detached(ChatHostDetachReason::Relaunched));
        }
    }

    /// The account stops, so that no `claude` follows: the kept viewer is told, as the one of a
    /// `claude` that runs is.
    pub(crate) fn tell_parked(&self, notice: &Notice) {
        if let Some(parked) = &self.parked {
            let told = Item::Event(StreamEvent::Notice(notice.clone()));
            parked.viewer.outbox.push(told);
        }
    }

    /// The host ends: the kept viewer hears how the last `claude` ended.
    pub(crate) fn let_go_parked(&mut self) {
        self.is_relaunching = false;
        if let Some(parked) = self.parked.take() {
            parked.viewer.outbox.push(parked.last);
        }
    }

    /// The kept viewer's window went.
    pub(crate) fn forget_parked(&mut self, viewer_id: u64) -> bool {
        if self
            .parked
            .as_ref()
            .is_none_or(|parked| parked.viewer.id != viewer_id)
        {
            return false;
        }
        if let Some(parked) = self.parked.take() {
            parked.viewer.outbox.queued().close();
        }
        true
    }
}

impl Host {
    /// The daemon starts the conversation's `claude` again: the window watching its terminal is
    /// told now, and one that attaches before the new `claude` starts is told as it does.
    pub(crate) fn relaunching(&self) {
        let mut state = self.lock();
        if !state.keeps_terminal_viewer() {
            return;
        }
        state.is_relaunching = true;
        let parked = state.parked.as_ref().map(|parked| &parked.viewer);
        let watching = state
            .terminal
            .as_ref()
            .and_then(|role| role.viewer.as_ref());
        if let Some(viewer) = parked.or(watching) {
            viewer.outbox.push(Item::Event(StreamEvent::Relaunching {}));
        }
    }
}

#[cfg(test)]
#[path = "handover_tests.rs"]
mod tests;
