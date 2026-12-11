//! A phone's size for its terminal (`chatTerminal.open`'s `size`, `chatTerminal.size`): the
//! host applies it at its pace (`chat_host::fit`); an opening with a size waits for it, and for
//! the program to draw itself again for it, before the phone's first screen.

use std::time::Duration;

use cm_proto::TtySize;
use cm_remote::api::TerminalSize;
use cm_remote::api::limits::{TERMINAL_FIT_INTERVAL, TERMINAL_FIT_SETTLE};
use tokio::time::Instant;

use crate::chat_host::{Host, RESIZE_HOLD, clamp_size};

/// The program drew nothing for this long: it is done drawing for the new size.
const QUIET: Duration = Duration::from_millis(60);
const LOOK_EVERY: Duration = Duration::from_millis(20);

pub(super) fn tty(size: TerminalSize) -> TtySize {
    TtySize {
        cols: size.cols,
        rows: size.rows,
    }
}

/// Waits until the terminal has `size` (as long as the screen may hold a resize back), then
/// until the program stopped drawing for it, at most [`TERMINAL_FIT_SETTLE`]. Without a running
/// `claude`, at once: the next one starts at the size.
pub(super) async fn settle(host: &Host, size: TtySize) {
    let size = clamp_size(size);
    let mut tap = host.tap.subscribe();
    let applied_by = Instant::now() + RESIZE_HOLD + TERMINAL_FIT_INTERVAL;
    loop {
        if !host.has_running_terminal() {
            return;
        }
        if host.terminal_size() == Some(size) {
            break;
        }
        tokio::select! {
            changed = tap.changed() => if changed.is_err() { return },
            () = tokio::time::sleep_until(applied_by) => return,
        }
    }
    let next = |tap: &tokio::sync::watch::Receiver<crate::chat_host::TapState>| {
        tap.borrow().terminal.map(|terminal| terminal.next)
    };
    let applied = next(&tap);
    let until = Instant::now() + TERMINAL_FIT_SETTLE;
    let (mut last, mut moved_at) = (applied, Instant::now());
    while Instant::now() < until {
        tokio::time::sleep(LOOK_EVERY).await;
        let now = next(&tap);
        if now != last {
            (last, moved_at) = (now, Instant::now());
        } else if last != applied && moved_at.elapsed() >= QUIET {
            return;
        }
    }
}
