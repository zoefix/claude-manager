//! The engine after this one, as the daemon makes it once the relay broke: it takes the
//! conversation up with what the one before says is left.

use cm_chat::codex::{CodexConfig, CodexStart};

use super::{Harness, at};

impl Harness {
    /// One that takes the conversation up to end it, and knows nothing else of it.
    pub fn engine_that_ends(&self) -> Self {
        let chat = self.conversation.chat().clone();
        let thread = chat.session.clone();
        let config = CodexConfig {
            chat,
            start: CodexStart::Resume { thread },
            ..self.config.clone()
        };
        Self::starting_at(self.now, config)
    }

    pub fn next_engine(&self) -> Self {
        let before = &self.conversation;
        let chat = before.chat().clone();
        let thread = chat.session.clone();
        let start = if before.has_run() {
            CodexStart::Resume { thread }
        } else {
            CodexStart::Unheard { thread }
        };
        let config = CodexConfig {
            chat,
            start,
            ..self.config.clone()
        };
        let mut next = Self::starting_at(self.now, config);
        next.keys = self.keys;
        let effects = next.conversation.restore(
            at(self.now),
            before.waiting(),
            before.running_turn().map(str::to_owned),
            before.usage_limit().cloned(),
            before.has_unseen_end(),
        );
        next.take(effects);
        next
    }
}
