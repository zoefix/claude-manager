//! Where the conversation stands, for its header and the list: working, needs you, needs the
//! computer, idle or ended, and what it needs in short (`protocol.md`, 已決定 4).

use cm_chat_proto::limits::MAX_QUEUE;
use cm_chat_proto::{
    AttentionReason, CannotSend, CardAsk, ChatEndReason, ChatNeed, ChatStatus, ConversationState,
    ItemBody,
};

use super::{Conversation, Phase};
use crate::translate::need_of;
use crate::wire;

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
    }
}

pub(super) fn reason_of(reason: wire::AttentionReason) -> AttentionReason {
    match reason {
        wire::AttentionReason::Question => AttentionReason::Question,
        wire::AttentionReason::Plan => AttentionReason::Plan,
        wire::AttentionReason::Permission => AttentionReason::Permission,
        wire::AttentionReason::Elicitation => AttentionReason::Elicitation,
    }
}

fn state_of_need(need: &ChatNeed) -> ConversationState {
    match need {
        ChatNeed::Approval { .. } => ConversationState::NeedsApproval,
        ChatNeed::PlanReview => ConversationState::NeedsPlanReview,
        ChatNeed::Terminal {
            reason: AttentionReason::Permission,
            ..
        } => ConversationState::NeedsApproval,
        ChatNeed::Terminal {
            reason: AttentionReason::Plan,
            ..
        } => ConversationState::NeedsPlanReview,
        ChatNeed::Questions { .. } | ChatNeed::Terminal { .. } | ChatNeed::Unknown => {
            ConversationState::NeedsAnswer
        }
    }
}

impl Conversation {
    /// The oldest card still waiting, which the CLI asked first.
    pub(super) fn card_need(&self) -> Option<ChatNeed> {
        self.items.iter().find_map(|entry| match &entry.item.body {
            ItemBody::Card(card) if entry.is_waiting_card() => match &card.ask {
                CardAsk::SubSession { .. } | CardAsk::Unknown => None,
                ask => need_of(ask),
            },
            _ => None,
        })
    }

    /// What the CLI waits for in its terminal that the chat was not given, or no longer has.
    pub(super) fn terminal_need(&self) -> Option<ChatNeed> {
        match &self.attention {
            Some(attention) => Some(ChatNeed::Terminal {
                reason: reason_of(attention.reason),
                is_expired: attention.is_expired,
                prompt: None,
            }),
            None if self.is_dialog_waiting => Some(ChatNeed::Terminal {
                reason: AttentionReason::Dialog,
                is_expired: false,
                prompt: None,
            }),
            None => self.menu.as_ref().map(|menu| ChatNeed::Terminal {
                reason: AttentionReason::Menu,
                is_expired: false,
                prompt: menu.prompt().cloned(),
            }),
        }
    }

    /// Why a `send` would not be taken now; none when it would be sent or queued.
    pub(super) fn send_refusal(&self) -> Option<CannotSend> {
        if self.is_ended() {
            return None;
        }
        let would_wait = !self.is_active() || self.is_busy() || !self.queue.is_empty();
        if would_wait {
            return (self.queue.len() >= MAX_QUEUE).then_some(CannotSend::QueueFull);
        }
        self.terminal_need().map(|_| CannotSend::InTerminal)
    }

    pub(super) fn status(&self) -> ChatStatus {
        let need = self.card_need().or_else(|| self.terminal_need());
        let state = match self.phase {
            Phase::Ended(ChatEndReason::Exited) | Phase::Cleared => ConversationState::Finished,
            Phase::Ended(_) => ConversationState::Failed,
            _ => match &need {
                Some(need) => state_of_need(need),
                None if self.is_busy() => ConversationState::Replying,
                None if self.turn.has_failed => ConversationState::Failed,
                None => ConversationState::Idle,
            },
        };
        let is_live = !self.is_ended();
        ChatStatus {
            state,
            need: need.filter(|_| is_live),
            is_live,
            turn_started_at: self.turn.started_at.filter(|_| is_live),
            turn_tokens: u32::try_from(self.turn.tokens).unwrap_or(u32::MAX),
            cannot_send: self.send_refusal(),
            cannot_resume: None,
            is_unseen: self.turn.has_unseen_end,
            engine_block: None,
        }
    }
}
