//! Cards: what Claude waits on the person for. The first answer is the one the bridge gets;
//! whoever answers after it hears so, with the card as it now stands (`protocol.md`, 指令).

use cm_chat_proto::limits::{MAX_ASSISTANT_BYTES, cut_bytes};
use cm_chat_proto::{
    CardAnswer, CardAsk, CardState, ChatCommandResult, ItemBody, PermissionDecision,
    PermissionModeId, PlanDecision, ViewerKind, ViewerRef,
};
use serde_json::Value;

use super::effects::{CommandOutcome, CommandRefused, Request};
use super::items::Entry;
use super::{Attention, Conversation, new_item};
use crate::translate::{
    SubSessionOutcome, answer_from_label, attention_of, bridge_answer, cancelled_state,
    card_item_id, is_starting, label_words, pending_card, settled_state,
};
use crate::wire::{CancelReason, Decision, PermissionRequest, RequestKind, SettledOutcome};

/// What the terminal asks, in a line, for a card that moved there: a question's first question.
fn waiting_words(ask: &CardAsk) -> String {
    match ask {
        CardAsk::Question { questions, .. } => questions
            .first()
            .map(|question| question.text.clone())
            .unwrap_or_default(),
        _ => String::new(),
    }
}

/// Whether an answer let the call go on, which the hooks beneath may still overrule.
fn is_allowing(answer: &CardAnswer) -> bool {
    match answer {
        CardAnswer::Permission { decision, .. } => matches!(
            decision,
            PermissionDecision::Allow | PermissionDecision::AllowSession
        ),
        CardAnswer::Question { is_skipped, .. } => !is_skipped,
        CardAnswer::Plan { decision } => matches!(decision, PlanDecision::Approve { .. }),
        _ => false,
    }
}

/// The answer the bridge says it took, as far as its decision tells: who gave it and what else
/// it held are not in its line.
fn answer_of(ask: &CardAsk, decision: Decision) -> CardAnswer {
    let is_deny = decision == Decision::Deny;
    match ask {
        CardAsk::Permission { .. } => CardAnswer::Permission {
            decision: match decision {
                Decision::AllowSession => PermissionDecision::AllowSession,
                Decision::Deny => PermissionDecision::Deny,
                Decision::Allow | Decision::Terminal => PermissionDecision::Allow,
            },
            option: None,
            note: None,
        },
        CardAsk::Question { .. } => CardAnswer::Question {
            answers: Vec::new(),
            is_skipped: is_deny,
        },
        CardAsk::SubSession { .. } => CardAnswer::SubSession {
            is_started: decision == Decision::Allow,
        },
        CardAsk::PlanReview { .. } => CardAnswer::Plan {
            decision: if is_deny {
                PlanDecision::KeepPlanning {
                    note: String::new(),
                }
            } else {
                PlanDecision::Approve {
                    then: PermissionModeId::Unknown,
                }
            },
        },
        _ => CardAnswer::Unknown,
    }
}

impl Conversation {
    pub(super) fn on_permission(&mut self, request: PermissionRequest) {
        let id = card_item_id(&request.id);
        if self.items.contains(&id) {
            return;
        }
        let Some(card) = pending_card(&request) else {
            return;
        };
        let full = (request.kind == RequestKind::Plan)
            .then(|| {
                request
                    .input
                    .as_ref()?
                    .get("plan")?
                    .as_str()
                    .map(str::to_owned)
            })
            .flatten()
            .map(|plan| cut_bytes(&plan, MAX_ASSISTANT_BYTES).to_owned());
        let is_cut = matches!(
            &card.ask,
            cm_chat_proto::CardAsk::PlanReview {
                plan_total: Some(_),
                ..
            }
        );
        let mut entry = Entry::new(new_item(id, ItemBody::Card(Box::new(card))));
        entry.full = full.filter(|_| is_cut);
        entry.request = Some(request);
        self.add_item(entry);
    }

    /// `permission_cancel`: withdrawn by a stop, or handed to the terminal. One that expired
    /// moved to the CLI's own dialog by itself, and the conversation waits there for it. The
    /// bridge withdraws only what it took no answer for, so an answer given here to one that
    /// expired never reached it: that card moves too.
    pub(super) fn on_permission_cancel(&mut self, id: &str, reason: CancelReason) {
        let id = card_item_id(id);
        let Some(ItemBody::Card(card)) = self.items.get(&id).map(|entry| &entry.item.body) else {
            return;
        };
        let is_open = match card.state {
            CardState::Pending => true,
            CardState::Answered { .. } => reason == CancelReason::Expired || is_starting(card),
            _ => false,
        };
        if !is_open {
            return;
        }
        let waits = (reason == CancelReason::Expired)
            .then(|| attention_of(&card.ask).map(|kind| (kind, waiting_words(&card.ask))))
            .flatten();
        self.change_item(&id, |entry| {
            if let ItemBody::Card(card) = &mut entry.item.body {
                card.state = cancelled_state(reason);
            }
        });
        if let Some((reason, message)) = waits {
            self.set_attention(Some(Attention {
                reason,
                message,
                is_expired: true,
            }));
        }
    }

    /// `answer_refused`: an answer reached the bridge after its request expired. The card moved
    /// with that request's `permission_cancel`, which came first; this one only makes sure.
    pub(super) fn on_answer_refused(&mut self, id: &str) {
        self.on_permission_cancel(id, CancelReason::Expired);
    }

    /// The hooks beneath the plugin overruled what the person allowed; the latest word stands.
    pub(super) fn on_permission_settled(
        &mut self,
        id: &str,
        outcome: SettledOutcome,
        reason: &str,
    ) {
        let id = card_item_id(id);
        let answer = self
            .items
            .get(&id)
            .and_then(|entry| match &entry.item.body {
                ItemBody::Card(card) => match &card.state {
                    CardState::Answered { answer, .. } if is_allowing(answer) => {
                        Some(answer.clone())
                    }
                    CardState::Settled { answer, .. } => Some(answer.clone()),
                    _ => None,
                },
                _ => None,
            });
        let Some(answer) = answer else {
            return;
        };
        self.change_item(&id, |entry| {
            if let ItemBody::Card(card) = &mut entry.item.body {
                card.state = settled_state(answer, outcome, reason);
            }
        });
        self.check_plan_follow();
    }

    /// The bridge's `answered`: it took an answer to the card. One still waiting here was answered
    /// where this conversation did not see it, as when its log is played again from the start:
    /// the label of an answer this daemon gave holds it whole, any other is kept as words. Of a
    /// sub-session that was being started it says what came of it.
    pub(super) fn on_answered(&mut self, id: &str, decision: Decision, label: Option<&str>) {
        let id = card_item_id(id);
        let is_open = |entry: &&Entry| entry.is_waiting_card() || entry.is_starting_card();
        let Some(entry) = self.items.get(&id).filter(is_open) else {
            return;
        };
        let ItemBody::Card(card) = &entry.item.body else {
            return;
        };
        let told = label.and_then(|label| answer_from_label(&card.ask, decision, label));
        let words = label
            .filter(|_| told.is_none())
            .and_then(label_words)
            .map(str::to_owned);
        // What came of a sub-session's start is in the label the daemon's rules gave.
        let outcome = label
            .filter(|_| matches!(card.ask, CardAsk::SubSession { .. }))
            .and_then(SubSessionOutcome::of_label);
        let state = match decision {
            Decision::Terminal => CardState::InTerminal { is_expired: false },
            decision => CardState::Answered {
                answer: told.unwrap_or_else(|| answer_of(&card.ask, decision)),
                by: ViewerKind::Unknown,
                at: self.now,
                viewer: None,
                label: words,
            },
        };
        self.change_item(&id, |entry| {
            if let ItemBody::Card(card) = &mut entry.item.body {
                if let Some(outcome) = &outcome {
                    outcome.apply(&mut card.ask);
                }
                card.state = state;
            }
        });
    }

    pub(super) fn answer_card(
        &mut self,
        viewer: &ViewerRef,
        kind: ViewerKind,
        card: &str,
        answer: CardAnswer,
    ) -> CommandOutcome {
        let entry = self.items.get(card).ok_or(CommandRefused::NoCard)?;
        let ItemBody::Card(current) = &entry.item.body else {
            return Err(CommandRefused::NoCard);
        };
        if current.state == (CardState::InTerminal { is_expired: true }) {
            return Err(CommandRefused::Expired);
        }
        if current.state != CardState::Pending {
            return Ok(ChatCommandResult::AlreadyAnswered {
                item: entry.item.clone(),
            });
        }
        if kind != ViewerKind::Desktop && !current.ask.is_answerable_away() {
            return Err(CommandRefused::DesktopOnly);
        }
        let request = entry.request.as_ref().ok_or(CommandRefused::NoCard)?;
        let command = bridge_answer(request, &answer).ok_or(CommandRefused::AnswerMismatch)?;
        self.request(Request::Bridge(command));
        let follow = match &answer {
            CardAnswer::Plan {
                decision: PlanDecision::Approve { then },
            } => Some(*then),
            _ => None,
        };
        let state = match answer {
            CardAnswer::Terminal => CardState::InTerminal { is_expired: false },
            answer => CardState::Answered {
                answer,
                by: kind,
                at: self.now,
                viewer: Some(viewer.clone()),
                label: None,
            },
        };
        self.change_item(card, |entry| {
            if let ItemBody::Card(card) = &mut entry.item.body {
                card.state = state;
            }
        });
        if let Some(then) = follow {
            self.begin_plan_follow(card, then);
        }
        Ok(ChatCommandResult::Done)
    }

    /// The tool a card's request is for, and its input.
    pub(super) fn card_tool(&self, card: &str) -> Option<(String, Option<Value>)> {
        let request = self.items.get(card)?.request.as_ref()?;
        Some((request.tool.clone(), request.input.clone()))
    }
}
