//! The engine after this one: the daemon makes it once the relay broke, or as the conversation is
//! continued, and gives it what the one before says is left.

use cm_chat::codex::CodexStart;
use cm_chat_proto::ChatEventBody;

use super::{Bed, MAIN, at, config, kind};

impl Bed {
    /// It takes the conversation up, and has no relay yet.
    pub fn next_engine(&self) -> Self {
        let thread = MAIN.to_owned();
        let start = if self.conversation.has_run() {
            CodexStart::Resume { thread }
        } else {
            CodexStart::Unheard { thread }
        };
        self.next_engine_as(start)
    }

    pub fn next_engine_as(&self, start: CodexStart) -> Self {
        let before = &self.conversation;
        let mut next = Self::with(config(start, self.person));
        next.now = self.now;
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

    /// The person sees the conversation.
    pub fn see(&mut self) {
        let effects = self.conversation.seen(at(self.now));
        self.take(effects);
    }

    /// What the viewers are told of the items, in order: one that is `new` makes a sound.
    pub fn told(&self) -> Vec<String> {
        let told = |body: &ChatEventBody| match body {
            ChatEventBody::ItemAdded { item } => Some(format!("new {}", kind(&item.body))),
            ChatEventBody::ItemChanged { item } => Some(kind(&item.body)),
            _ => None,
        };
        let events = self.events.iter();
        events.filter_map(|event| told(&event.body)).collect()
    }
}
