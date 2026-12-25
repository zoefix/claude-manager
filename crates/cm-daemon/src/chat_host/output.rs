//! What a running session printed, recorded for later viewers and handed to the current one.

use std::sync::Arc;

use bytes::Bytes;
use cm_instance::ClipboardWrite;
use cm_proto::{ChatHostRole, Notice, StreamEvent, TtySize};

use super::host::Host;
use super::limits;
use super::line_log::Lines;
use super::outbox::{BRIDGE_LAG_BYTES, Item, Queued, TERMINAL_QUEUE_BYTES};
use super::roles::RoleLog;
use super::screen::TerminalSize;
use super::signals::HostSignal;
use super::turns::Effect;
use crate::streams::attach::clipboard::Decision;

/// A terminal viewer's full queue: the keeper waits for it before reading on.
pub(crate) struct Full {
    pub(crate) viewer_id: u64,
    pub(crate) queued: Arc<Queued>,
}

impl Host {
    /// Records what the terminal printed; says when its viewer's queue is full.
    pub(crate) fn terminal_output(&self, generation: u64, bytes: &Bytes) -> Option<Full> {
        let mut state = self.lock();
        let filled = state.session(ChatHostRole::Terminal, generation)?;
        let RoleLog::Terminal(log) = &mut filled.log else {
            return None;
        };
        let recorded = log.record_output(bytes);
        debug_assert_eq!(recorded.from + recorded.bytes.len() as u64, log.next());
        let ready = match recorded.bytes {
            std::borrow::Cow::Borrowed(part) => bytes.slice_ref(part),
            std::borrow::Cow::Owned(joined) => Bytes::from(joined),
        };
        if !ready.is_empty() {
            self.tap.terminal_moved(generation, log.next(), false);
        }
        let viewer = filled.viewer.as_ref()?;
        if ready.is_empty() {
            return None;
        }
        let waiting = viewer.outbox.push(Item::Data(ready));
        (waiting >= TERMINAL_QUEUE_BYTES).then(|| Full {
            viewer_id: viewer.id,
            queued: viewer.outbox.queued(),
        })
    }

    /// Lines the bridge finished, now in its log: what they say about the conversation's
    /// work counts, and the viewer gets them, unless it is too far behind.
    pub(crate) fn bridge_lines(
        &self,
        generation: u64,
        lines: Lines,
        kept: (u64, u64),
        effects: Vec<Effect>,
    ) {
        let mut state = self.lock();
        let was_busy = state.turns.is_busy();
        let was_waiting = state.turns.is_waiting();
        let Some(filled) = state.session(ChatHostRole::Bridge, generation) else {
            return;
        };
        if let RoleLog::Bridge {
            first: kept_first,
            next,
            ..
        } = &mut filled.log
        {
            (*kept_first, *next) = kept;
        }
        let bytes = Bytes::from(lines.bytes);
        if lines.count > 0 {
            self.tap
                .bridge_lines(generation, lines.from, &bytes, kept.1);
        }
        let lagged = filled.viewer.as_ref().is_some_and(|viewer| {
            lines.count > 0 && viewer.outbox.push(Item::Data(bytes)) > BRIDGE_LAG_BYTES
        });
        if lagged {
            filled.release_viewer(Item::Detached(cm_proto::ChatHostDetachReason::Lagged));
        }
        for effect in effects {
            match effect {
                Effect::Usage(_) if self.is_second_sign_in() || !self.provider.is_claude() => {}
                Effect::Usage(limits) => self.signals.send(HostSignal::Usage {
                    instance: self.instance,
                    limits,
                }),
                effect => state.turns.apply(effect),
            }
        }
        if was_busy != state.turns.is_busy() || was_waiting != state.turns.is_waiting() {
            self.signals.send(HostSignal::Work);
        }
        if lagged || was_busy != state.turns.is_busy() {
            state.refresh_idle();
            if lagged {
                self.publish(&state);
            } else {
                self.changed.notify_one();
            }
        }
    }

    /// The bridge's standard error: only a live viewer sees it.
    pub(crate) fn stderr(&self, role: ChatHostRole, generation: u64, bytes: Bytes) {
        let mut state = self.lock();
        let Some(filled) = state.session(role, generation) else {
            return;
        };
        let lagged = filled
            .viewer
            .as_ref()
            .is_some_and(|viewer| viewer.outbox.push(Item::Stderr(bytes)) > BRIDGE_LAG_BYTES);
        if lagged {
            filled.release_viewer(Item::Detached(cm_proto::ChatHostDetachReason::Lagged));
            state.refresh_idle();
            self.publish(&state);
        }
    }

    /// A copy from Linux reaches the viewer's clipboard by its rules; without a viewer, or
    /// one that takes no copies, it is dropped: the bytes stay out of what the role keeps.
    pub(crate) fn clipboard(&self, role: ChatHostRole, generation: u64, write: ClipboardWrite) {
        let mut state = self.lock();
        let Some(viewer) = state
            .session(role, generation)
            .and_then(|filled| filled.viewer.as_mut())
        else {
            return;
        };
        if let Decision::Copy(text) = viewer.gate.decide(write) {
            viewer
                .outbox
                .push(Item::Event(StreamEvent::Clipboard { text }));
        }
    }

    /// A viewer resized the terminal: within the held bound, recorded in order with the
    /// output. Gives the size for the terminal when it changed.
    pub(crate) fn resize(&self, generation: u64, size: TtySize) -> Option<TtySize> {
        let mut state = self.lock();
        let filled = state.session(ChatHostRole::Terminal, generation)?;
        let RoleLog::Terminal(log) = &mut filled.log else {
            return None;
        };
        let clamped = limits::clamp(size);
        let terminal = TerminalSize::try_from(clamped).ok()?;
        if !log.record_resize(terminal) {
            return None;
        }
        tracing::debug!(host = %self.id, cols = terminal.cols(), rows = terminal.rows(), "a held terminal changed size");
        self.tap.terminal_moved(generation, log.next(), true);
        if let Some(viewer) = &filled.viewer {
            viewer.outbox.push(Item::Resize(clamped));
        }
        self.size_applied(&state);
        Some(clamped)
    }

    /// The account is stopping: the viewer is told before the program ends, and so is the one
    /// waiting for the next `claude`.
    pub(crate) fn notice(&self, role: ChatHostRole, generation: u64, notice: Notice) {
        self.tap.change(|tap| tap.is_account_stopping = true);
        let mut state = self.lock();
        state.tell_parked(&notice);
        if let Some(viewer) = state
            .session(role, generation)
            .and_then(|filled| filled.viewer.as_ref())
        {
            viewer.outbox.push(Item::Event(StreamEvent::Notice(notice)));
        }
    }
}
