//! The timers a conversation asked for, by what each is for. One that is no longer wanted is
//! forgotten here; when it goes off anyway it is ignored.

use std::collections::BTreeMap;

use crate::conversation::TimerId;

/// What a timer is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Purpose {
    /// Streamed text waits this long to be numbered with what follows it.
    Flush,
    /// The relay has this long to say `ready`, and the server to open the conversation.
    Open,
    /// The server is asked again for a conversation it said it has nothing of.
    AskAgain,
    /// The newest page of the history is read again after this.
    Reread,
    /// The thread says that it is idle: `turn/completed` has this long to say how its turn ended.
    TurnEnd(String),
    /// A stop, or the end of the conversation, has this long for its next step.
    Stop,
    /// Cards from before a new connection have this long to be asked again.
    Cards,
    /// A message of the person's in the turn that runs has this long to be read.
    Reach,
    /// A message the server would not take yet goes again after this.
    Again,
    /// A message the server was given, and nobody heard more of, has this long to begin its turn.
    Arrival,
    /// MCP servers have this long to be connected again, by the key of the command.
    Reconnect(String),
}

#[derive(Debug, Default)]
pub(super) struct Timers {
    next: u64,
    waiting: BTreeMap<TimerId, Purpose>,
}

impl Timers {
    pub(super) fn start(&mut self, purpose: Purpose) -> TimerId {
        self.next += 1;
        let id = TimerId(self.next);
        self.waiting.insert(id, purpose);
        id
    }

    /// Forgets every timer for `purpose`.
    pub(super) fn cancel(&mut self, purpose: &Purpose) {
        self.waiting.retain(|_, waiting| waiting != purpose);
    }

    /// The threads' ends are told by their history from now on.
    pub(super) fn cancel_turn_ends(&mut self) {
        self.waiting
            .retain(|_, waiting| !matches!(waiting, Purpose::TurnEnd(_)));
    }

    pub(super) fn cancel_all(&mut self) {
        self.waiting.clear();
    }

    pub(super) fn is_waiting(&self, purpose: &Purpose) -> bool {
        self.waiting.values().any(|waiting| waiting == purpose)
    }

    /// What a timer that went off was for, once.
    pub(super) fn fire(&mut self, id: TimerId) -> Option<Purpose> {
        self.waiting.remove(&id)
    }
}
