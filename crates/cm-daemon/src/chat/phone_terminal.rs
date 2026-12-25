//! Where a phone may follow a conversation's terminal (`chatTerminal.open`): only in the host of
//! a conversation the daemon runs now, whose `claude` it keeps. A tab on the app's own engine and
//! a Claude Code someone runs in the account's Linux have no terminal the daemon holds, and a
//! conversation with Codex has none at all.

use std::sync::Arc;

use cm_model::Provider;
use cm_proto::chat::ChatRef;

use super::service::{ChatService, Found};
use crate::chat_host::Host;

/// What a phone that asks for a conversation's terminal finds.
pub(crate) enum TerminalHost {
    /// The daemon runs it here: the host its terminal is in.
    Hosted(Arc<Host>),
    /// It runs where the daemon keeps no terminal.
    NotHosted,
    /// Nothing runs it: it ended, or it is not known here.
    NotLive,
}

impl ChatService {
    /// The host of `chat`'s terminal, as the service names `chat` (`resolve`).
    pub(crate) async fn terminal_host(&self, chat: &ChatRef) -> TerminalHost {
        let chat = self.resolve(chat);
        if let Found::Live(live) = self.find(&chat) {
            return match live.host.provider {
                Provider::Claude => TerminalHost::Hosted(Arc::clone(&live.host)),
                Provider::Codex => TerminalHost::NotHosted,
            };
        }
        if self.runs_on_app(&chat) || self.held_elsewhere(&chat).await.is_some() {
            return TerminalHost::NotHosted;
        }
        TerminalHost::NotLive
    }
}
