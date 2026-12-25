//! A `claude` that goes on with a conversation is not started before its account's are in place
//! (`chat_host::opening`), which may take minutes while they are still moved to this computer,
//! and none before its tools are ready (`mcp::session`). The engine gives one it starts again
//! only so long to say `hello`: told of that wait, it does not take the new `claude` for one
//! that does not start.

use cm_chat::conversation::{Fact, Input};

use super::Runner;
use crate::chat_host::TapRole;

impl Runner {
    /// Tells the engine once the `claude` it starts again waits, and once it no longer does.
    pub(super) async fn tell_records(&mut self) {
        let Some(was_waiting) = self.conversation.relaunch_awaits_records() else {
            return;
        };
        let terminal = self.tap.borrow().terminal;
        let is_waiting = terminal.is_some_and(|role| role.state == TapRole::Starting);
        if is_waiting != was_waiting {
            self.feed(Input::Fact(Fact::AwaitsRecords { is_waiting }))
                .await;
        }
    }
}
