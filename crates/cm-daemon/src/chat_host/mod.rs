//! Chat tabs the daemon holds for the app, so that their `claude` and bridge keep running while
//! no window watches them, and a window attaching later is shown what it missed
//! (docs/daemon-chat/hosting.md).
//!
//! Each host in [`ChatHosts`] holds two roles, each a session kept by its own task whether or
//! not anyone watches: what the terminal printed stays in memory, the bridge's lines under
//! `run/chats/`, both only while the host lives. The app's record and images stay under
//! `<data>/chats/` until the tab is closed.
//!
//! A host the daemon's own runner took (`chat::runner`, stage 2) has its roles opened by the
//! daemon with nobody watching; the runner follows them through the host's tap.

pub(crate) mod attach;
mod batches;
mod codex_turns;
mod engine;
mod fit;
pub(crate) mod handlers;
mod handover;
mod host;
mod images;
mod keeper;
mod lifecycle;
mod limits;
mod line_log;
mod opening;
mod outbox;
mod output;
mod phones;
mod reader;
mod registry;
mod roles;
mod screen;
mod seat;
mod signals;
mod sizes;
mod store;
mod supervisor;
mod tap;
pub(crate) mod team_owned;
mod terminal_log;
mod turns;
mod viewers;
pub(crate) mod watch;
mod writer;

#[cfg(test)]
mod test_sessions;

pub(crate) use engine::{ChatViewerSeat, HostHold};
pub(crate) use fit::{DEFAULT_SIZE, SizeOwner};
pub(crate) use host::Host;
pub(crate) use images::{Kind as ImageKind, StoredImage};
pub(crate) use limits::clamp as clamp_size;
pub(crate) use opening::{HeldStart, MOUNT_WAIT, NOT_MOUNTED, Owned, start, start_owned};
pub(crate) use phones::PhoneSeat;
pub(crate) use registry::{ChatHosts, HostWork};
pub(crate) use roles::BridgeFile;
pub(crate) use seat::RunnerSeat;
pub(crate) use signals::HostSignal;
#[cfg(test)]
pub(crate) use tap::fixture;
pub(crate) use tap::{RESIZE_HOLD, TapRole, TapState, TerminalRead};
pub(crate) use terminal_log::ReplayItem;

/// What the daemon's runner of a conversation keeps in a host's folder beside its record.
pub(crate) mod files {
    pub(crate) use super::images::{fits, read, remove, write};
    pub(crate) use super::store::replace_file;
}
