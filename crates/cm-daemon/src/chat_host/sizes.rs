//! A held terminal's size as its window and the phones ask for it ([`super::fit`]): each change
//! goes to the keeper, which applies it at its pace (`tap::SizePace`), to the phones following
//! the terminal, which say whose it is, and to the app, which shows its pane at a phone's size
//! (`ChatHost.terminalFit`).

use cm_proto::{ChatHostFit, ChatHostRole, TtySize};
use tokio::sync::watch;
use tokio::time::Instant;

use super::fit::{SizeAsk, SizeOwner};
use super::host::{Host, HostState};
use super::roles::Role;
use super::tap::SizePace;

/// What the keepers and the phones follow of a host's size.
pub(crate) struct Sizes {
    asks: watch::Sender<Option<SizeAsk>>,
    owners: watch::Sender<SizeOwner>,
}

impl Default for Sizes {
    fn default() -> Self {
        Self {
            asks: watch::Sender::new(None),
            owners: watch::Sender::new(SizeOwner::Nobody),
        }
    }
}

impl HostState {
    /// The size the terminal has now.
    pub(crate) fn applied_size(&self) -> Option<TtySize> {
        self.terminal.as_ref().and_then(|role| role.status().size)
    }

    /// The daemon let the window go, for it to attach again at once.
    pub(crate) fn window_will_return(&mut self) {
        self.fit.window_will_return(Instant::now());
    }

    /// What the app is told of a phone having the terminal's size.
    pub(crate) fn terminal_fit(&self) -> Option<ChatHostFit> {
        let SizeOwner::Phone { seat, .. } = self.fit.owner() else {
            return None;
        };
        let phone = self
            .phone_terminals
            .iter()
            .find(|opening| opening.id == seat)?;
        let size = self.applied_size()?;
        Some(ChatHostFit {
            phone: phone.terminal.phone.clone(),
            cols: size.cols,
            rows: size.rows,
        })
    }
}

impl Host {
    /// Who has the terminal's size, as it changes.
    pub(crate) fn size_owners(&self) -> watch::Receiver<SizeOwner> {
        self.sizes.owners.subscribe()
    }

    /// What the keeper of the terminal of `generation` applies: what is asked for from now on.
    pub(crate) fn size_pace(&self, generation: u64) -> SizePace {
        let applied = {
            let mut state = self.lock();
            state
                .session(ChatHostRole::Terminal, generation)
                .and_then(|role| role.status().size)
        };
        SizePace::new(self.tap.screen_hold(), self.sizes.asks.subscribe(), applied)
    }

    /// Whether a `claude` starts or runs in the terminal now.
    pub(crate) fn has_running_terminal(&self) -> bool {
        self.lock().terminal.as_ref().is_some_and(Role::is_active)
    }

    /// The size of the phone that has the terminal, for a new `claude` to start at.
    pub(crate) fn phone_size(&self) -> Option<TtySize> {
        self.lock().fit.phone_size()
    }

    /// Hands `ask` on, and tells whoever follows that the owner changed from `before`.
    fn tell_sizes(&self, state: &HostState, before: SizeOwner, ask: Option<SizeAsk>) {
        if let Some(ask) = ask {
            self.sizes.asks.send_replace(Some(ask));
        }
        let owner = state.fit.owner();
        if owner != before {
            self.sizes.owners.send_replace(owner);
            self.publish(state);
        }
    }

    /// The window resized its pane.
    pub(crate) fn window_resized(&self, size: TtySize) {
        let mut state = self.lock();
        let before = state.fit.owner();
        let ask = state.fit.window_resized(size);
        self.tell_sizes(&state, before, ask);
    }

    /// The window takes the size back: its banner, or someone typing in it.
    pub(crate) fn window_takes_size(&self) {
        let mut state = self.lock();
        let before = state.fit.owner();
        let ask = state.fit.window_took();
        self.tell_sizes(&state, before, ask);
    }

    /// A window attached to the terminal.
    pub(crate) fn window_attached(&self, state: &mut HostState) {
        let before = state.fit.owner();
        let ask = state.fit.window_attached(Instant::now());
        self.tell_sizes(state, before, ask);
    }

    /// The window watching the terminal went.
    pub(crate) fn window_left(&self, state: &mut HostState) {
        let before = state.fit.owner();
        state.fit.window_left();
        self.tell_sizes(state, before, None);
    }

    /// The phone of `seat` asks for `size`.
    pub(crate) fn phone_claims(&self, seat: u64, size: TtySize) {
        let mut state = self.lock();
        let before = state.fit.owner();
        let applied = state.applied_size();
        let ask = state.fit.claim(seat, size, applied);
        self.tell_sizes(&state, before, Some(ask));
    }

    /// The phone of `seat` lets go of the size, if it had it.
    pub(crate) fn phone_releases(&self, seat: u64) {
        let mut state = self.lock();
        let before = state.fit.owner();
        let has_window = state.has_window();
        let ask = state.fit.release(seat, has_window);
        self.tell_sizes(&state, before, ask);
    }

    /// The terminal took a new size: the app's pane follows it while a phone has it.
    pub(crate) fn size_applied(&self, state: &HostState) {
        if matches!(state.fit.owner(), SizeOwner::Phone { .. }) {
            self.publish(state);
        }
    }
}

#[cfg(test)]
#[path = "sizes_tests.rs"]
mod tests;
