//! What the model asked in passing, and what became of it: whatever the person said next tells.

#[cfg(test)]
mod tests;

use cm_chat_proto::Timestamp;

use super::whole::WholeTurn;
use crate::codex::in_passing::{Asked, Questions};
use crate::codex::wire::text;

/// Says of each of `turns`, oldest first, what it asked, as that stands by now.
pub(super) fn follow(turns: &mut [WholeTurn<'_>]) {
    if !turns.iter().any(WholeTurn::asks) {
        return;
    }
    let mut questions = Questions::default();
    // Of each message that asks, its turn.
    let mut places = Vec::new();
    for (place, turn) in turns.iter().enumerate() {
        for placed in turn.items() {
            if text(placed.item, "type") == Some("userMessage") {
                let at = placed.at.or(turn.started_at());
                questions.hear(placed.item, at.unwrap_or(Timestamp::UNIX_EPOCH), None);
            } else if let Some(asked) = Asked::of(placed.item, turn.id)
                && !questions.ask(asked).is_empty()
            {
                places.push(place);
            }
        }
    }
    for (place, asked) in places.into_iter().zip(questions.into_asked()) {
        if let Some(turn) = turns.get_mut(place) {
            turn.asked.push(asked);
        }
    }
}
