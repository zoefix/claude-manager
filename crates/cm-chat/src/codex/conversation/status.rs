//! Where the conversation stands, for its header and the list: working, needs you, idle or
//! ended, as [`crate::conversation::Conversation`] says it.

use cm_chat_proto::limits::MAX_QUEUE;
use cm_chat_proto::{CannotSend, ChatEndReason, ChatNeed, ChatStatus, ConversationState, ItemBody};

use super::{CodexConversation, Phase};
use crate::conversation::status::state_of_need;
use crate::translate::need_of;

pub(super) fn initial() -> ChatStatus {
    ChatStatus {
        state: ConversationState::Idle,
        need: None,
        is_live: true,
        turn_started_at: None,
        turn_tokens: 0,
        cannot_send: None,
        cannot_resume: None,
        is_unseen: false,
        engine_block: None,
        cannot_start: None,
        codex_block: None,
    }
}

impl CodexConversation {
    /// The oldest card the server stands still for.
    fn agent_need(&self) -> Option<ChatNeed> {
        let mut asked = self.items.iter().filter(|entry| !entry.is_own);
        asked.find_map(|entry| match &entry.item.body {
            ItemBody::Card(card) if card.is_waited_for() => need_of(&card.ask),
            _ => None,
        })
    }

    /// Why a `send` would not be taken now; none when it would be sent or queued.
    fn send_refusal(&self) -> Option<CannotSend> {
        let is_full = self.queue.len() >= MAX_QUEUE;
        (is_full && !self.is_ended()).then_some(CannotSend::QueueFull)
    }

    fn state_with(&self, need: Option<&ChatNeed>) -> ConversationState {
        match self.phase {
            Phase::Ended(ChatEndReason::Exited) => ConversationState::Finished,
            Phase::Ended(_) => ConversationState::Failed,
            _ => match need {
                Some(need) => state_of_need(need),
                None if self.is_busy() => ConversationState::Replying,
                None if self.turn.has_failed => ConversationState::Failed,
                None => ConversationState::Idle,
            },
        }
    }

    /// How it stands but for the card of the daemon's own that alone needs the person; none
    /// where no such card does.
    pub fn state_but_for_own_card(&self) -> Option<ConversationState> {
        let is_own = self.agent_need().is_none() && self.items.own_need().is_some();
        is_own.then(|| self.state_with(None))
    }

    pub(super) fn status(&self) -> ChatStatus {
        let need = self.agent_need().or_else(|| self.items.own_need());
        let state = self.state_with(need.as_ref());
        let is_live = !self.is_ended();
        let tokens = self.usage.turn_tokens().map_or(0, |tokens| tokens.output);
        ChatStatus {
            state,
            need: need.filter(|_| is_live),
            is_live,
            turn_started_at: self.turn.started_at.filter(|_| is_live),
            turn_tokens: u32::try_from(tokens).unwrap_or(u32::MAX),
            cannot_send: self.send_refusal(),
            cannot_resume: None,
            is_unseen: self.turn.is_end_unseen(),
            engine_block: None,
            cannot_start: None,
            codex_block: None,
        }
    }
}
